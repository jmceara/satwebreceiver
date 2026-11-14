// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, type ReactNode } from 'react';

import type { ApiClient } from '../../api/client';
import type {
  ConfigChoiceSource,
  ConfigField,
  ConfigItem,
  PlatformParameter,
  PlatformReport,
  SatelliteList,
} from '../../api/types';
import { useRequest, type RequestResult } from '../../api/useRequest';
import { Button } from '../../components/Button';
import { ErrorBlock } from '../../components/ErrorBlock';
import { FrequencyInput, formatFrequency } from '../../components/FrequencyInput';
import { Input } from '../../components/Input';
import {
  KeyValueTable,
  type CellControlProps,
  type KeyChoice,
  type KeyControl,
  type KeyValueRow,
} from '../../components/KeyValueTable';
import { ListEditor } from '../../components/ListEditor';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import type { MapRow, MapValue } from './fieldModel';

export type ChoiceApi = Pick<ApiClient, 'getPlatform' | 'getSatellites'>;

/** The lists the choices of a section are read from; `null` data when the section needs none. */
export interface ChoiceData {
  readonly platform: RequestResult<PlatformReport | null>;
  readonly satellites: RequestResult<SatelliteList | null>;
}

/** Every choice source the item metadata of the fields names. */
export function sourcesOf(fields: readonly ConfigField[]): Set<ConfigChoiceSource> {
  const sources = new Set<ConfigChoiceSource>();
  for (const field of fields) {
    for (const item of [field.items?.key, field.items?.value]) {
      if (item?.choices !== null && item?.choices !== undefined) sources.add(item.choices);
    }
  }
  return sources;
}

const nothing = () => Promise.resolve(null);

/** Reads the lists the fields need — the platform, the satellites — once per section. */
export function useChoiceData(api: ChoiceApi, fields: readonly ConfigField[]): ChoiceData {
  const sources = sourcesOf(fields);
  const needsPlatform = sources.has('profileParameters');
  const needsSatellites =
    sources.has('satellitePipelines') || sources.has('satelliteProfiles') || sources.has('satelliteTransmissions');
  const loadPlatform = useCallback(
    (signal: AbortSignal) => (needsPlatform ? api.getPlatform({ signal }) : nothing()),
    [api, needsPlatform],
  );
  const loadSatellites = useCallback(
    (signal: AbortSignal) => (needsSatellites ? api.getSatellites({ signal }) : nothing()),
    [api, needsSatellites],
  );
  return { platform: useRequest(loadPlatform), satellites: useRequest(loadSatellites) };
}

/** The request a choice source is read from. */
function requestOf(source: ConfigChoiceSource, data: ChoiceData): RequestResult<unknown> {
  return source === 'profileParameters' ? data.platform : data.satellites;
}

/** Text of each list item kind: accessible name of a row. */
const ROW_LABELS: Partial<Record<ConfigItem['kind'], TranslationKey>> = {
  cidr: 'configuration.structured.networkRow',
  hostName: 'configuration.structured.hostRow',
};

/** Column titles by choice source, then by item kind. */
const SOURCE_HEADERS: Readonly<Record<ConfigChoiceSource, TranslationKey>> = {
  profileParameters: 'configuration.structured.parameter',
  satellitePipelines: 'configuration.structured.pipeline',
  satelliteProfiles: 'configuration.structured.satelliteProfile',
  satelliteTransmissions: 'configuration.structured.transmission',
};

function header(item: ConfigItem): TranslationKey {
  if (item.kind === 'parameterValue') return 'configuration.structured.value';
  if (item.kind === 'frequency') return 'configuration.structured.frequency';
  return item.choices === null ? 'configuration.structured.name' : SOURCE_HEADERS[item.choices];
}

interface ListFieldProps {
  readonly field: ConfigField;
  readonly control: { readonly id: string; readonly 'aria-describedby': string | undefined };
  readonly rows: readonly string[];
  readonly onChange: (rows: string[]) => void;
  readonly errors: Readonly<Record<number, string>>;
}

/** A list option (networks, host names): one row per item. */
export function ListField({ field, control, rows, onChange, errors }: ListFieldProps) {
  const { t } = useI18n();
  const item = field.items?.value ?? null;
  const rowKey = (item === null ? undefined : ROW_LABELS[item.kind]) ?? 'configuration.structured.entryRow';
  return (
    <ListEditor
      {...control}
      items={rows}
      onChange={onChange}
      itemLabel={(index) => t(rowKey, { number: index + 1 })}
      removeLabel={(index) => t('configuration.structured.remove', { number: index + 1 })}
      addLabel={t('configuration.structured.add')}
      emptyText={t('configuration.structured.empty')}
      errors={errors}
      maxItems={field.maxItems}
      maxLength={item?.maxLength ?? field.maxLength}
    />
  );
}

interface MapFieldProps {
  readonly field: ConfigField;
  readonly control: { readonly id: string; readonly 'aria-describedby': string | undefined };
  readonly rows: readonly MapRow[];
  readonly onChange: (rows: MapRow[]) => void;
  readonly errors: Readonly<Record<number, string>>;
  readonly choices: ChoiceData;
}

/** A map option: a table of keys and typed values, driven by the item metadata. */
export function MapField({ field, control, rows, onChange, errors, choices }: MapFieldProps) {
  const { t, language } = useI18n();
  const items = field.items as NonNullable<ConfigField['items']>;
  const keyItem = items.key as ConfigItem;
  const valueItem = items.value;

  // While a list of choices loads or fails, its standard state is shown instead of the table.
  const requests = [keyItem.choices, valueItem.choices]
    .filter((source): source is ConfigChoiceSource => source !== null)
    .map((source) => requestOf(source, choices));
  const failed = requests.find((request) => request.status === 'error');
  if (failed !== undefined) {
    return <ErrorBlock error={failed.error} onRetry={failed.reload} />;
  }
  if (requests.some((request) => request.status !== 'success')) return <LoadingIndicator />;

  const parameters = choices.platform.data?.profile.parameters ?? [];
  const satellites = choices.satellites.data;
  const model = new ChoiceModel(t, language === 'pt-BR' ? ',' : '.', rows, parameters, satellites);

  return (
    <KeyValueTable<MapValue>
      {...control}
      rows={rows}
      onChange={onChange}
      keyControl={model.keyControl(keyItem)}
      keyHeader={t(header(keyItem))}
      valueHeader={t(header(valueItem))}
      keyLabel={(index) => t('configuration.structured.cell', { column: t(header(keyItem)), number: index + 1 })}
      valueLabel={(index) => t('configuration.structured.cell', { column: t(header(valueItem)), number: index + 1 })}
      removeLabel={(index) => t('configuration.structured.remove', { number: index + 1 })}
      renderValue={(row, index, cell) => model.valueControl(valueItem, row, index, cell)}
      newValue={() => (valueItem.kind === 'frequency' ? null : '')}
      valueForKey={(key, previous) => model.valueForKey(valueItem, key, previous)}
      detail={(row, index) => model.detail(valueItem, row, index, onChange)}
      errors={errors}
      duplicateText={t('configuration.parse.duplicateKey')}
      addLabel={t('configuration.structured.add')}
      emptyText={t('configuration.structured.empty')}
      maxItems={field.maxItems}
    />
  );
}

type Translate = ReturnType<typeof useI18n>['t'];

/** The choices of the sources, with the values stored in the file that no source lists. */
class ChoiceModel {
  constructor(
    private readonly t: Translate,
    private readonly separator: '.' | ',',
    private readonly rows: readonly MapRow[],
    private readonly parameters: readonly PlatformParameter[],
    private readonly satellites: SatelliteList | null,
  ) {}

  private parameter(key: string): PlatformParameter | undefined {
    return this.parameters.find((parameter) => parameter.key === key);
  }

  /** The choices of a source, then each stored value it does not list, marked as unknown. */
  private withStored(choices: KeyChoice[], stored: readonly string[]): KeyChoice[] {
    const known = new Set(choices.map((choice) => choice.value));
    const unknown = [...new Set(stored)]
      .filter((value) => value !== '' && !known.has(value))
      .map((value) => ({ value, label: this.t('configuration.structured.unknownChoice', { value }) }));
    return [...choices, ...unknown];
  }

  private sourceChoices(source: ConfigChoiceSource): KeyChoice[] {
    switch (source) {
      case 'profileParameters':
        return this.parameters.map((parameter) => ({ value: parameter.key, label: parameter.key }));
      case 'satellitePipelines':
        return (this.satellites?.selections ?? []).map((selection) => ({
          value: selection.pipelineId,
          label: selection.pipelineId,
        }));
      case 'satelliteProfiles':
      case 'satelliteTransmissions':
        return (this.satellites?.profiles ?? []).map(({ profile }) => ({
          value: profile.id,
          label: this.t('configuration.structured.namedChoice', { name: profile.name, id: profile.id }),
        }));
    }
  }

  private transmissions(profileId: string): KeyChoice[] {
    const profile = this.satellites?.profiles.find((view) => view.profile.id === profileId)?.profile;
    return (profile?.transmissions ?? []).map((transmission) => ({ value: transmission.id, label: transmission.id }));
  }

  /** The verified frequency of `<profile>/<transmission>`, when the profile is loaded. */
  nominal(key: string): number | null {
    const [profileId, transmissionId] = key.split('/');
    const profile = this.satellites?.profiles.find((view) => view.profile.id === profileId)?.profile;
    return profile?.transmissions.find((item) => item.id === transmissionId)?.frequencyHz.value ?? null;
  }

  keyControl(item: ConfigItem): KeyControl<MapValue> {
    const placeholder = this.t('configuration.structured.choose');
    if (item.kind === 'transmissionReference') {
      return {
        kind: 'custom',
        render: (row, index, control) => this.transmissionKey(row, index, control),
        exhausted: (taken) =>
          (this.satellites?.profiles ?? []).every(({ profile }) =>
            profile.transmissions.every((transmission) => taken.has(`${profile.id}/${transmission.id}`)),
          ),
      };
    }
    if (item.choices !== null) {
      const stored = this.rows.map((row) => row.key);
      return { kind: 'select', choices: this.withStored(this.sourceChoices(item.choices), stored), placeholder };
    }
    return { kind: 'text', maxLength: item.maxLength };
  }

  /** Two dependent selects: the satellite profile, then one of its transmissions. */
  private transmissionKey(
    row: KeyValueRow<MapValue>,
    index: number,
    control: CellControlProps & { readonly onChange: (key: string) => void; readonly taken: ReadonlySet<string> },
  ): ReactNode {
    const { onChange: setKey, taken, ...cell } = control;
    const at = row.key.indexOf('/');
    const profileId = at === -1 ? row.key : row.key.slice(0, at);
    const transmissionId = at === -1 ? '' : row.key.slice(at + 1);
    const storedProfiles = this.rows.map((entry) => entry.key.split('/')[0] ?? '');
    const profiles = this.withStored(this.sourceChoices('satelliteProfiles'), storedProfiles);
    const transmissions = this.withStored(this.transmissions(profileId), [transmissionId]);
    const placeholder = this.t('configuration.structured.choose');
    return (
      <>
        <Select
          {...cell}
          aria-label={this.t('configuration.structured.cell', {
            column: this.t('configuration.structured.satelliteProfile'),
            number: index + 1,
          })}
          value={profileId}
          onChange={(event) => {
            setKey(`${event.target.value}/`);
          }}
        >
          {profileId === '' && <option value="">{placeholder}</option>}
          {profiles.map((choice) => (
            <option key={choice.value} value={choice.value}>
              {choice.label}
            </option>
          ))}
        </Select>
        <Select
          id={`${cell.id}-transmission`}
          aria-label={this.t('configuration.structured.cell', {
            column: this.t('configuration.structured.transmission'),
            number: index + 1,
          })}
          aria-invalid={cell['aria-invalid']}
          aria-describedby={cell['aria-describedby']}
          disabled={profileId === ''}
          value={transmissionId}
          onChange={(event) => {
            setKey(`${profileId}/${event.target.value}`);
          }}
        >
          {transmissionId === '' && <option value="">{placeholder}</option>}
          {transmissions.map((choice) => (
            <option
              key={choice.value}
              value={choice.value}
              disabled={taken.has(`${profileId}/${choice.value}`)}
            >
              {choice.label}
            </option>
          ))}
        </Select>
      </>
    );
  }

  /** The value a row takes when its key changes: of the kind of the new parameter, or the nominal frequency. */
  valueForKey(item: ConfigItem, key: string, previous: MapValue): MapValue {
    if (item.kind === 'parameterValue') {
      const parameter = this.parameter(key);
      if (parameter === undefined) return previous;
      if (parameter.kind === 'flag') return typeof previous === 'boolean' ? previous : parameter.profileValue === true;
      return typeof previous === 'string' && previous !== '' ? previous : String(parameter.profileValue);
    }
    if (item.kind === 'frequency' && previous === null) return this.nominal(key);
    return previous;
  }

  valueControl(
    item: ConfigItem,
    row: KeyValueRow<MapValue>,
    index: number,
    cell: CellControlProps & { readonly onChange: (value: MapValue) => void },
  ): ReactNode {
    const { onChange, ...control } = cell;
    const t = this.t;
    if (item.kind === 'frequency') {
      return (
        <FrequencyInput
          {...control}
          value={typeof row.value === 'number' ? row.value : null}
          onChange={onChange}
          decimalSeparator={this.separator}
          unitLabel={t('configuration.structured.cell', { column: t('configuration.structured.unit'), number: index + 1 })}
        />
      );
    }
    if (item.kind === 'parameterValue' && (typeof row.value === 'boolean' || this.parameter(row.key)?.kind === 'flag')) {
      return (
        <Select
          {...control}
          value={row.value === true ? 'true' : 'false'}
          onChange={(event) => {
            onChange(event.target.value === 'true');
          }}
        >
          <option value="true">{t('configuration.structured.on')}</option>
          <option value="false">{t('configuration.structured.off')}</option>
        </Select>
      );
    }
    if (item.choices !== null && item.kind !== 'parameterValue') {
      const text = typeof row.value === 'string' ? row.value : '';
      const choices = this.withStored(
        this.sourceChoices(item.choices),
        this.rows.map((entry) => (typeof entry.value === 'string' ? entry.value : '')),
      );
      return (
        <Select
          {...control}
          value={text}
          onChange={(event) => {
            onChange(event.target.value);
          }}
        >
          {text === '' && <option value="">{t('configuration.structured.choose')}</option>}
          {choices.map((choice) => (
            <option key={choice.value} value={choice.value}>
              {choice.label}
            </option>
          ))}
        </Select>
      );
    }
    return (
      <Input
        {...control}
        type="text"
        inputMode={item.kind === 'parameterValue' ? 'numeric' : undefined}
        maxLength={item.maxLength ?? undefined}
        value={typeof row.value === 'string' ? row.value : ''}
        onChange={(event) => {
          onChange(event.target.value);
        }}
      />
    );
  }

  /** Below a row: the unit, range and profile value of a parameter, or the verified frequency with a reset. */
  detail(
    item: ConfigItem,
    row: KeyValueRow<MapValue>,
    index: number,
    onChange: (rows: MapRow[]) => void,
  ): ReactNode {
    const t = this.t;
    if (item.kind === 'parameterValue') {
      const parameter = this.parameter(row.key);
      if (parameter === undefined) return null;
      const parts = [
        parameter.kind === 'number' ? t('configuration.unit', { unit: parameter.unit }) : null,
        parameter.minimum !== null && parameter.maximum !== null
          ? t('configuration.range', { minimum: parameter.minimum, maximum: parameter.maximum })
          : null,
        parameter.powerOfTwo ? t('configuration.structured.powerOfTwo') : null,
        t('configuration.structured.profileValue', {
          value:
            typeof parameter.profileValue === 'boolean'
              ? t(parameter.profileValue ? 'configuration.structured.on' : 'configuration.structured.off')
              : parameter.profileValue,
        }),
      ].filter((part): part is string => part !== null);
      return <span>{parts.join(' ')}</span>;
    }
    if (item.kind === 'frequency') {
      const nominal = this.nominal(row.key);
      if (nominal === null) return null;
      return (
        <>
          <span>{t('configuration.structured.nominal', { frequency: formatFrequency(nominal, 'MHz', this.separator) })}</span>
          <Button
            variant="ghost"
            size="small"
            disabled={row.value === nominal}
            aria-label={t('configuration.structured.resetNominalRow', { number: index + 1 })}
            onClick={() => {
              onChange(this.rows.map((entry, at) => (at === index ? { key: entry.key, value: nominal } : entry)));
            }}
          >
            {t('configuration.structured.resetNominal')}
          </Button>
        </>
      );
    }
    return null;
  }
}
