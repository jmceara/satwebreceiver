// SPDX-License-Identifier: GPL-3.0-or-later

import { LocateFixed } from 'lucide-react';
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
import { ConfirmDialog } from '../../components/ConfirmDialog';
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
import { formatDms, parseCoordinate } from './dms';
import {
  fieldOfPath,
  formFromStation,
  isRegistered,
  stationFromForm,
  type StationField,
  type StationForm,
  type StationProblem,
} from './stationModel';

export type StationApi = Pick<ApiClient, 'getConfig' | 'saveConfigSection'>;

/** What the browser gives for a position (the part of `Geolocation` the page uses). */
export interface LocationService {
  getCurrentPosition: (
    success: (position: {
      readonly coords: { readonly latitude: number; readonly longitude: number; readonly altitude: number | null };
    }) => void,
    failure: () => void,
    options?: { readonly enableHighAccuracy?: boolean; readonly timeout?: number },
  ) => void;
}

const PROBLEM_KEYS: Record<StationProblem, TranslationKey> = {
  invalid: 'antennaAlignment.station.problemInvalid',
  required: 'antennaAlignment.station.problemRequired',
  tooLong: 'antennaAlignment.station.problemTooLong',
};

/** An IANA name as an example in the field; a name, not text to translate. */
const TIME_ZONE_EXAMPLE = ['America', 'Sao_Paulo'].join('/');

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

type Notice = { readonly tone: 'success' | 'error' | 'info' | 'attention'; readonly text: string };

function browserLocation(): LocationService | null {
  return typeof navigator !== 'undefined' && 'geolocation' in navigator ? navigator.geolocation : null;
}

/** The station registration: loads the configuration and shows the editor of its current revision. */
export function StationPage({
  api,
  location = browserLocation(),
}: {
  readonly api: StationApi;
  readonly location?: LocationService | null;
}) {
  const load = useCallback((signal: AbortSignal) => api.getConfig({ signal }), [api]);
  const config = useRequest(load);
  if (config.data === null) {
    return config.status === 'error' ? <ErrorBlock error={config.error} onRetry={config.reload} /> : <LoadingIndicator />;
  }
  const antenna = isRecord(config.data.settings.antenna) ? config.data.settings.antenna : {};
  // A new revision of the document remounts the editor: its form starts from what the server stores.
  return (
    <StationEditor
      key={config.data.revision}
      api={api}
      location={location}
      revision={config.data.revision}
      section={antenna}
      onReload={config.reload}
    />
  );
}

interface StationEditorProps {
  readonly api: StationApi;
  readonly location: LocationService | null;
  readonly revision: string;
  /** The `antenna` section as stored. */
  readonly section: Record<string, unknown>;
  readonly onReload: () => void;
}

function StationEditor({ api, location, revision: initialRevision, section: initialSection, onReload }: StationEditorProps) {
  const { t } = useI18n();
  const [revision, setRevision] = useState(initialRevision);
  const [section, setSection] = useState(initialSection);
  const [stored, setStored] = useState<unknown>(initialSection.station);
  const [form, setForm] = useState<StationForm>(() => formFromStation(initialSection.station));
  const [problems, setProblems] = useState<Partial<Record<StationField, string>>>({});
  const [message, setMessage] = useState<Notice | null>(null);
  const [conflict, setConflict] = useState(false);
  const [saving, setSaving] = useState(false);
  const [locating, setLocating] = useState(false);
  const [removing, setRemoving] = useState(false);

  const set = (field: StationField, value: string) => {
    setForm((previous) => ({ ...previous, [field]: value }));
    setProblems((previous) => ({ ...previous, [field]: undefined }));
    setMessage(null);
  };

  const write = async (station: Record<string, unknown>, done: string) => {
    setSaving(true);
    setMessage(null);
    try {
      const values = { ...section, station };
      const saved = await api.saveConfigSection('antenna', values, revision);
      setRevision(saved.revision);
      setSection(values);
      setStored(station);
      setForm(formFromStation(station));
      setProblems({});
      setMessage({ tone: 'success', text: done });
    } catch (error) {
      if (isApiClientError(error) && error.errorClass === 'conflict') {
        setConflict(true);
      } else if (isApiClientError(error) && error.fields.length > 0) {
        const next: Partial<Record<StationField, string>> = {};
        for (const issue of error.fields) {
          const field = fieldOfPath(issue.field);
          if (field !== null) next[field] ??= issueMessage({ code: issue.code }, t, issue.message);
        }
        setProblems(next);
        setMessage({ tone: 'error', text: t('antennaAlignment.station.saveFailed') });
      } else {
        setMessage({
          tone: 'error',
          text: isApiClientError(error) ? error.message : t('antennaAlignment.station.saveFailed'),
        });
      }
    } finally {
      setSaving(false);
    }
  };

  const submit = (event: SyntheticEvent) => {
    event.preventDefault();
    const result = stationFromForm(form);
    if (!result.ok) {
      const next: Partial<Record<StationField, string>> = {};
      for (const [field, problem] of Object.entries(result.problems) as [StationField, StationProblem][]) {
        next[field] = t(PROBLEM_KEYS[problem]);
      }
      setProblems(next);
      setMessage({ tone: 'error', text: t('antennaAlignment.station.saveFailed') });
      return;
    }
    void write(result.station, t('antennaAlignment.station.saved'));
  };

  const locate = () => {
    if (location === null) {
      setMessage({ tone: 'attention', text: t('antennaAlignment.station.locateUnsupported') });
      return;
    }
    setLocating(true);
    setMessage(null);
    location.getCurrentPosition(
      (position) => {
        const { latitude, longitude, altitude } = position.coords;
        setForm((previous) => ({
          ...previous,
          latitude: String(Math.round(latitude * 1e6) / 1e6),
          longitude: String(Math.round(longitude * 1e6) / 1e6),
          // Only filled when the browser knows it; the height a browser reports is above the ellipsoid.
          ...(altitude === null ? {} : { altitude: String(Math.round(altitude)), altitudeReference: 'ellipsoid' }),
        }));
        setProblems({});
        setLocating(false);
        setMessage({ tone: 'info', text: t('antennaAlignment.station.locateFilled') });
      },
      () => {
        setLocating(false);
        setMessage({ tone: 'attention', text: t('antennaAlignment.station.locateDenied') });
      },
      { enableHighAccuracy: true, timeout: 20_000 },
    );
  };

  const latitude = parseCoordinate(form.latitude, 'latitude');
  const longitude = parseCoordinate(form.longitude, 'longitude');
  const registered = isRegistered(stored);

  return (
    <Card>
      <CardHeader title={t('antennaAlignment.station.title')} />
      <CardBody>
        <p>{t('antennaAlignment.intro')}</p>
        <p role="status" data-testid="station-status">
          <strong>
            {registered ? t('antennaAlignment.station.statusRegistered') : t('antennaAlignment.station.statusNone')}
          </strong>
          {!registered && <> — {t('antennaAlignment.station.noneText')}</>}
        </p>
        {conflict && (
          <Alert tone="attention" title={t('antennaAlignment.station.conflictTitle')}>
            {t('antennaAlignment.station.conflictText')}{' '}
            <Button variant="secondary" onClick={onReload}>
              {t('antennaAlignment.station.reload')}
            </Button>
          </Alert>
        )}
        {message !== null && <Alert tone={message.tone}>{message.text}</Alert>}
        <form onSubmit={submit} noValidate>
          <FormGrid>
            <Field label={t('antennaAlignment.station.name')} help={t('antennaAlignment.station.nameHelp')} error={problems.name}>
              {(control) => (
                <Input {...control} type="text" value={form.name} onChange={(e) => { set('name', e.target.value); }} />
              )}
            </Field>
            <Field
              label={t('antennaAlignment.station.timeZone')}
              help={t('antennaAlignment.station.timeZoneHelp')}
              error={problems.timeZone}
            >
              {(control) => (
                <Input
                  {...control}
                  type="text"
                  value={form.timeZone}
                  placeholder={TIME_ZONE_EXAMPLE}
                  onChange={(e) => { set('timeZone', e.target.value); }}
                />
              )}
            </Field>
            <Field
              label={t('antennaAlignment.station.latitude')}
              help={t('antennaAlignment.station.latitudeHelp')}
              error={problems.latitude}
            >
              {(control) => (
                <Input {...control} type="text" value={form.latitude} onChange={(e) => { set('latitude', e.target.value); }} />
              )}
            </Field>
            <Field
              label={t('antennaAlignment.station.longitude')}
              help={t('antennaAlignment.station.longitudeHelp')}
              error={problems.longitude}
            >
              {(control) => (
                <Input {...control} type="text" value={form.longitude} onChange={(e) => { set('longitude', e.target.value); }} />
              )}
            </Field>
            {latitude !== null && longitude !== null && (
              <p className="field-note" data-testid="station-dms">
                {t('antennaAlignment.station.dms', {
                  latitude: formatDms(latitude, 'latitude'),
                  longitude: formatDms(longitude, 'longitude'),
                })}
              </p>
            )}
            <Field
              label={t('antennaAlignment.station.altitude')}
              help={t('antennaAlignment.station.altitudeHelp')}
              error={problems.altitude}
            >
              {(control) => (
                <Input
                  {...control}
                  type="text"
                  inputMode="decimal"
                  value={form.altitude}
                  onChange={(e) => { set('altitude', e.target.value); }}
                />
              )}
            </Field>
            <Field label={t('antennaAlignment.station.altitudeReference')}>
              {(control) => (
                <Select
                  {...control}
                  value={form.altitudeReference}
                  onChange={(e) => { set('altitudeReference', e.target.value); }}
                >
                  <option value="msl">{t('antennaAlignment.station.referenceMsl')}</option>
                  <option value="ellipsoid">{t('antennaAlignment.station.referenceEllipsoid')}</option>
                </Select>
              )}
            </Field>
            <Field wide label={t('antennaAlignment.station.notes')} help={t('antennaAlignment.station.notesHelp')} error={problems.notes}>
              {(control) => (
                <Textarea {...control} rows={3} value={form.notes} onChange={(e) => { set('notes', e.target.value); }} />
              )}
            </Field>
          </FormGrid>
          <p className="field-note">{t('antennaAlignment.station.locateHelp')}</p>
          <Can permission="config.change">
          <div className="form-actions">
            <Button variant="secondary" type="button" disabled={locating} onClick={locate}>
              <Icon icon={LocateFixed} />{' '}
              {locating ? t('antennaAlignment.station.locating') : t('antennaAlignment.station.locate')}
            </Button>
            <Button variant="primary" type="submit" disabled={saving}>
              {saving ? t('antennaAlignment.station.saving') : t('antennaAlignment.station.save')}
            </Button>
            <Button
              variant="secondary"
              type="button"
              disabled={saving}
              onClick={() => {
                setForm(formFromStation(stored));
                setProblems({});
                setMessage(null);
              }}
            >
              {t('antennaAlignment.station.revert')}
            </Button>
            {registered && (
              <Button
                variant="danger"
                type="button"
                disabled={saving}
                onClick={() => { setRemoving(true); }}
              >
                {t('antennaAlignment.station.clear')}
              </Button>
            )}
          </div>
          </Can>
        </form>
        <p className="field-note">{t('antennaAlignment.station.privacy')}</p>
        <ConfirmDialog
          open={removing}
          title={t('antennaAlignment.station.removeTitle')}
          message={t('antennaAlignment.station.removeText')}
          confirmLabel={t('antennaAlignment.station.clear')}
          cancelLabel={t('common.cancel')}
          closeLabel={t('common.close')}
          onCancel={() => { setRemoving(false); }}
          onConfirm={() => {
            setRemoving(false);
            void write({}, t('antennaAlignment.station.removed'));
          }}
        />
      </CardBody>
    </Card>
  );
}
