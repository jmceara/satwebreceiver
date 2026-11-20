// SPDX-License-Identifier: GPL-3.0-or-later

import { Plus, Trash2 } from 'lucide-react';
import { useCallback, useState, type SyntheticEvent } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import { useRequest } from '../../api/useRequest';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { Textarea } from '../../components/Textarea';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { issueMessage } from '../configuration/issueMessage';
import {
  ANTENNA_LIMITS,
  ANTENNA_TYPES,
  BEAMWIDTH_FACTOR,
  DEFAULT_BEAMWIDTH_MHZ,
  FRONT_END_KINDS,
  MOUNTS,
  POLARIZATIONS,
  antennaFromForm,
  estimateBeamwidthDeg,
  fieldOfPath,
  formFromAntenna,
  isRegistered,
  type AntennaField,
  type AntennaForm,
  type AntennaProblem,
  type FrontEndForm,
} from './antennaModel';

export type AntennaApi = Pick<ApiClient, 'getConfig' | 'saveConfigSection'>;

const PROBLEM_KEYS: Record<AntennaProblem, TranslationKey> = {
  invalid: 'antennaAlignment.antenna.problemInvalid',
  tooLong: 'antennaAlignment.antenna.problemTooLong',
  tooMany: 'antennaAlignment.antenna.problemTooMany',
};

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

type Notice = { readonly tone: 'success' | 'error'; readonly text: string };

/** The antenna registration: loads the configuration and shows the editor of its current revision. */
export function AntennaPage({ api }: { readonly api: AntennaApi }) {
  const load = useCallback((signal: AbortSignal) => api.getConfig({ signal }), [api]);
  const config = useRequest(load);
  if (config.data === null) {
    return config.status === 'error' ? <ErrorBlock error={config.error} onRetry={config.reload} /> : <LoadingIndicator />;
  }
  const antenna = isRecord(config.data.settings.antenna) ? config.data.settings.antenna : {};
  return (
    <AntennaEditor
      key={config.data.revision}
      api={api}
      revision={config.data.revision}
      section={antenna}
      onReload={config.reload}
    />
  );
}

interface AntennaEditorProps {
  readonly api: AntennaApi;
  readonly revision: string;
  /** The `antenna` section as stored. */
  readonly section: Record<string, unknown>;
  readonly onReload: () => void;
}

function AntennaEditor({ api, revision: initialRevision, section: initialSection, onReload }: AntennaEditorProps) {
  const { t, formatNumber } = useI18n();
  const [revision, setRevision] = useState(initialRevision);
  const [section, setSection] = useState(initialSection);
  const [stored, setStored] = useState<unknown>(initialSection.antenna);
  const [form, setForm] = useState<AntennaForm>(() => formFromAntenna(initialSection.antenna));
  const [frequency, setFrequency] = useState(String(DEFAULT_BEAMWIDTH_MHZ));
  const [problems, setProblems] = useState<Partial<Record<AntennaField, string>>>({});
  const [message, setMessage] = useState<Notice | null>(null);
  const [conflict, setConflict] = useState(false);
  const [saving, setSaving] = useState(false);

  const edit = (patch: Partial<AntennaForm>, field?: AntennaField) => {
    setForm((previous) => ({ ...previous, ...patch }));
    if (field !== undefined) setProblems((previous) => ({ ...previous, [field]: undefined }));
    setMessage(null);
  };

  const setItem = (index: number, patch: Partial<FrontEndForm>) => {
    edit({ frontEnd: form.frontEnd.map((item, at) => (at === index ? { ...item, ...patch } : item)) }, 'frontEnd');
  };

  const submit = async (event: SyntheticEvent) => {
    event.preventDefault();
    const result = antennaFromForm(form);
    if (!result.ok) {
      const next: Partial<Record<AntennaField, string>> = {};
      for (const [field, problem] of Object.entries(result.problems) as [AntennaField, AntennaProblem][]) {
        next[field] = t(PROBLEM_KEYS[problem]);
      }
      setProblems(next);
      setMessage({ tone: 'error', text: t('antennaAlignment.antenna.saveFailed') });
      return;
    }
    setSaving(true);
    setMessage(null);
    try {
      // The other keys of the section (the station) are kept as stored.
      const values = { ...section, antenna: result.antenna };
      const saved = await api.saveConfigSection('antenna', values, revision);
      setRevision(saved.revision);
      setSection(values);
      setStored(result.antenna);
      setForm(formFromAntenna(result.antenna));
      setProblems({});
      setMessage({ tone: 'success', text: t('antennaAlignment.antenna.saved') });
    } catch (error) {
      if (isApiClientError(error) && error.errorClass === 'conflict') {
        setConflict(true);
      } else if (isApiClientError(error) && error.fields.length > 0) {
        const next: Partial<Record<AntennaField, string>> = {};
        for (const issue of error.fields) {
          const field = fieldOfPath(issue.field);
          if (field !== null) next[field] ??= issueMessage({ code: issue.code }, t, issue.message);
        }
        setProblems(next);
        setMessage({ tone: 'error', text: t('antennaAlignment.antenna.saveFailed') });
      } else {
        setMessage({
          tone: 'error',
          text: isApiClientError(error) ? error.message : t('antennaAlignment.antenna.saveFailed'),
        });
      }
    } finally {
      setSaving(false);
    }
  };

  const diameter = Number(form.diameter.trim().replace(',', '.'));
  const beamwidth =
    form.type === 'dish' && form.diameter.trim() !== ''
      ? estimateBeamwidthDeg(diameter, Number(frequency.trim().replace(',', '.')))
      : null;
  const registered = isRegistered(stored);

  const choices = (values: readonly string[], group: string) =>
    values.map((value) => (
      <option key={value} value={value}>
        {t(`antennaAlignment.antenna.${group}.${value}` as TranslationKey)}
      </option>
    ));

  return (
    <Card>
      <CardHeader title={t('antennaAlignment.antenna.title')} />
      <CardBody>
        <p>{t('antennaAlignment.antenna.intro')}</p>
        <p role="status" data-testid="antenna-status">
          <strong>
            {registered ? t('antennaAlignment.antenna.statusRegistered') : t('antennaAlignment.antenna.statusNone')}
          </strong>
          {!registered && <> — {t('antennaAlignment.antenna.noneText')}</>}
        </p>
        {conflict && (
          <Alert tone="attention" title={t('antennaAlignment.antenna.conflictTitle')}>
            {t('antennaAlignment.antenna.conflictText')}{' '}
            <Button variant="secondary" onClick={onReload}>
              {t('antennaAlignment.antenna.reload')}
            </Button>
          </Alert>
        )}
        {message !== null && <Alert tone={message.tone}>{message.text}</Alert>}
        <form onSubmit={(event) => void submit(event)} noValidate>
          <FormGrid>
            <Field label={t('antennaAlignment.antenna.type')}>
              {(control) => (
                <Select {...control} value={form.type} onChange={(e) => { edit({ type: e.target.value as AntennaForm['type'] }); }}>
                  <option value="">{t('antennaAlignment.antenna.unset')}</option>
                  {choices(ANTENNA_TYPES, 'types')}
                </Select>
              )}
            </Field>
            <Field label={t('antennaAlignment.antenna.mount')}>
              {(control) => (
                <Select {...control} value={form.mount} onChange={(e) => { edit({ mount: e.target.value as AntennaForm['mount'] }); }}>
                  <option value="">{t('antennaAlignment.antenna.unset')}</option>
                  {choices(MOUNTS, 'mounts')}
                </Select>
              )}
            </Field>
            <Field
              label={t('antennaAlignment.antenna.diameter')}
              help={t('antennaAlignment.antenna.dimensionHelp')}
              error={problems.diameter}
            >
              {(control) => (
                <Input {...control} type="text" inputMode="decimal" value={form.diameter} onChange={(e) => { edit({ diameter: e.target.value }, 'diameter'); }} />
              )}
            </Field>
            <Field label={t('antennaAlignment.antenna.width')} error={problems.width}>
              {(control) => (
                <Input {...control} type="text" inputMode="decimal" value={form.width} onChange={(e) => { edit({ width: e.target.value }, 'width'); }} />
              )}
            </Field>
            <Field label={t('antennaAlignment.antenna.height')} error={problems.height}>
              {(control) => (
                <Input {...control} type="text" inputMode="decimal" value={form.height} onChange={(e) => { edit({ height: e.target.value }, 'height'); }} />
              )}
            </Field>
            <Field label={t('antennaAlignment.antenna.feed')} help={t('antennaAlignment.antenna.feedHelp')} error={problems.feed}>
              {(control) => (
                <Input {...control} type="text" value={form.feed} onChange={(e) => { edit({ feed: e.target.value }, 'feed'); }} />
              )}
            </Field>
            <Field label={t('antennaAlignment.antenna.polarization')} help={t('antennaAlignment.antenna.polarizationHelp')}>
              {(control) => (
                <Select
                  {...control}
                  value={form.polarization}
                  onChange={(e) => { edit({ polarization: e.target.value as AntennaForm['polarization'] }); }}
                >
                  <option value="">{t('antennaAlignment.antenna.unset')}</option>
                  {choices(POLARIZATIONS, 'polarizations')}
                </Select>
              )}
            </Field>
            <Field wide label={t('antennaAlignment.antenna.notes')} error={problems.notes}>
              {(control) => (
                <Textarea {...control} rows={3} value={form.notes} onChange={(e) => { edit({ notes: e.target.value }, 'notes'); }} />
              )}
            </Field>
          </FormGrid>

          <fieldset>
            <legend>{t('antennaAlignment.antenna.frontEnd')}</legend>
            <p className="field-note">{t('antennaAlignment.antenna.frontEndHelp')}</p>
            {problems.frontEnd !== undefined && <Alert tone="error">{problems.frontEnd}</Alert>}
            {form.frontEnd.map((item, index) => (
              <FormGrid key={index}>
                <Field label={t('antennaAlignment.antenna.frontEndKind', { n: index + 1 })}>
                  {(control) => (
                    <Select {...control} value={item.kind} onChange={(e) => { setItem(index, { kind: e.target.value as FrontEndForm['kind'] }); }}>
                      {choices(FRONT_END_KINDS, 'kinds')}
                    </Select>
                  )}
                </Field>
                <Field label={t('antennaAlignment.antenna.frontEndDescription', { n: index + 1 })}>
                  {(control) => (
                    <Input {...control} type="text" value={item.description} onChange={(e) => { setItem(index, { description: e.target.value }); }} />
                  )}
                </Field>
                <div className="form-actions">
                  <Button
                    variant="secondary"
                    type="button"
                    onClick={() => { edit({ frontEnd: form.frontEnd.filter((_, at) => at !== index) }, 'frontEnd'); }}
                  >
                    <Icon icon={Trash2} /> {t('antennaAlignment.antenna.frontEndRemove', { n: index + 1 })}
                  </Button>
                </div>
              </FormGrid>
            ))}
            <div className="form-actions">
              <Button
                variant="secondary"
                type="button"
                disabled={form.frontEnd.length >= ANTENNA_LIMITS.frontEndItems}
                onClick={() => { edit({ frontEnd: [...form.frontEnd, { kind: 'lna', description: '' }] }, 'frontEnd'); }}
              >
                <Icon icon={Plus} /> {t('antennaAlignment.antenna.frontEndAdd')}
              </Button>
            </div>
          </fieldset>

          <Can permission="config.change">
          <div className="form-actions">
            <Button variant="primary" type="submit" disabled={saving}>
              {saving ? t('antennaAlignment.antenna.saving') : t('antennaAlignment.antenna.save')}
            </Button>
            <Button
              variant="secondary"
              type="button"
              disabled={saving}
              onClick={() => {
                setForm(formFromAntenna(stored));
                setProblems({});
                setMessage(null);
              }}
            >
              {t('antennaAlignment.antenna.revert')}
            </Button>
          </div>
          </Can>
        </form>

        <section aria-labelledby="beamwidth-title" data-testid="beamwidth">
          <h3 id="beamwidth-title">{t('antennaAlignment.antenna.beamwidthTitle')}</h3>
          <Field label={t('antennaAlignment.antenna.beamwidthFrequency')} help={t('antennaAlignment.antenna.beamwidthFrequencyHelp')}>
            {(control) => (
              <Input {...control} type="text" inputMode="decimal" value={frequency} onChange={(e) => { setFrequency(e.target.value); }} />
            )}
          </Field>
          {form.type !== 'dish' || form.diameter.trim() === '' ? (
            <p className="field-note">{t('antennaAlignment.antenna.beamwidthNeedsDish')}</p>
          ) : beamwidth === null ? (
            <p className="field-note">{t('antennaAlignment.antenna.beamwidthInvalid')}</p>
          ) : (
            <p data-testid="beamwidth-value">
              <strong>
                {t('antennaAlignment.antenna.beamwidthValue', {
                  value: formatNumber(beamwidth, { maximumFractionDigits: 1 }),
                })}
              </strong>{' '}
              ({t('antennaAlignment.antenna.estimate')})
            </p>
          )}
          <p className="field-note">{t('antennaAlignment.antenna.beamwidthFormula', { factor: BEAMWIDTH_FACTOR })}</p>
        </section>
      </CardBody>
    </Card>
  );
}
