// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import type { SatelliteList } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Modal } from '../../components/Modal';
import { Select } from '../../components/Select';
import { Textarea } from '../../components/Textarea';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { issueMessage } from '../configuration/issueMessage';
import {
  EMPTY_POINTING_FORM,
  POINTING_LIMITS,
  POINTING_ORBITS,
  candidates,
  fieldOfPath,
  formFromCandidate,
  otherPointingKeys,
  pointingObject,
  readPointing,
  satelliteFromForm,
  stationPosition,
  storedSatellite,
  visibilityOf,
  type PointingCandidate,
  type PointingField,
  type PointingForm,
  type PointingProblem,
  type StationPosition,
} from './satelliteModel';

export type SatelliteApi = Pick<ApiClient, 'getConfig' | 'saveConfigSection' | 'getSatellites'>;

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

type Notice = { readonly tone: 'success' | 'error'; readonly text: string };

/** The satellite selection: loads the configuration and the satellite profiles and shows the editor. */
export function SatellitePage({ api }: { readonly api: SatelliteApi }) {
  const loadConfig = useCallback((signal: AbortSignal) => api.getConfig({ signal }), [api]);
  const loadSatellites = useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]);
  const config = useRequest(loadConfig);
  const satellites = useRequest(loadSatellites);
  if (config.data === null) {
    return config.status === 'error' ? <ErrorBlock error={config.error} onRetry={config.reload} /> : <LoadingIndicator />;
  }
  if (satellites.data === null) {
    return satellites.status === 'error' ? (
      <ErrorBlock error={satellites.error} onRetry={satellites.reload} />
    ) : (
      <LoadingIndicator />
    );
  }
  const antenna = isRecord(config.data.settings.antenna) ? config.data.settings.antenna : {};
  return (
    <SatelliteEditor
      key={config.data.revision}
      api={api}
      revision={config.data.revision}
      section={antenna}
      profiles={satellites.data}
      onReload={config.reload}
    />
  );
}

interface SatelliteEditorProps {
  readonly api: SatelliteApi;
  readonly revision: string;
  /** The `antenna` section as stored. */
  readonly section: Record<string, unknown>;
  readonly profiles: SatelliteList;
  readonly onReload: () => void;
}

function SatelliteEditor({ api, revision: initialRevision, section: initialSection, profiles, onReload }: SatelliteEditorProps) {
  const { t, formatNumber } = useI18n();
  const [revision, setRevision] = useState(initialRevision);
  const [section, setSection] = useState(initialSection);
  const [form, setForm] = useState<PointingForm>(EMPTY_POINTING_FORM);
  const [editing, setEditing] = useState<string | null>(null);
  // The satellite form is a dialog (task 297, ADR-035): open to add one or to edit `editing`.
  const [open, setOpen] = useState(false);
  const [problems, setProblems] = useState<Partial<Record<PointingField, string>>>({});
  const [message, setMessage] = useState<Notice | null>(null);
  const [conflict, setConflict] = useState(false);
  const [saving, setSaving] = useState(false);

  const stored = readPointing(section.pointing);
  const { list, shadowed } = candidates(profiles.profiles, section.pointing);
  const station: StationPosition | null = stationPosition(section.station);
  const target = list.find((candidate) => candidate.id === stored.target) ?? null;
  const operatorCount = stored.satellites.length;

  /** Saves the whole `antenna` section with a new `pointing`, keeping the station and the antenna as stored. */
  const persist = async (pointing: Record<string, unknown>): Promise<boolean> => {
    setSaving(true);
    setMessage(null);
    try {
      const values = { ...section, pointing: { ...otherPointingKeys(section.pointing), ...pointing } };
      const saved = await api.saveConfigSection('antenna', values, revision);
      setRevision(saved.revision);
      setSection(values);
      setProblems({});
      setMessage({ tone: 'success', text: t('antennaAlignment.satellite.saved') });
      return true;
    } catch (error) {
      if (isApiClientError(error) && error.errorClass === 'conflict') {
        setConflict(true);
      } else if (isApiClientError(error) && error.fields.length > 0) {
        const next: Partial<Record<PointingField, string>> = {};
        for (const issue of error.fields) {
          const field = fieldOfPath(issue.field);
          if (field !== null) next[field] ??= issueMessage({ code: issue.code }, t, issue.message);
        }
        setProblems(next);
        setMessage({ tone: 'error', text: t('antennaAlignment.satellite.saveFailed') });
      } else {
        setMessage({
          tone: 'error',
          text: isApiClientError(error) ? error.message : t('antennaAlignment.satellite.saveFailed'),
        });
      }
      return false;
    } finally {
      setSaving(false);
    }
  };

  const own = stored.satellites.map(storedSatellite);

  const select = (candidate: PointingCandidate) => {
    void persist(pointingObject(candidate.id, own));
  };

  const remove = async (candidate: PointingCandidate) => {
    const remaining = stored.satellites.filter((item) => item.id !== candidate.id).map(storedSatellite);
    // A removed satellite cannot stay selected.
    const keep = stored.target === candidate.id ? null : stored.target;
    if (await persist(pointingObject(keep, remaining))) {
      if (editing === candidate.id) cancelEdit();
    }
  };

  const edit = (candidate: PointingCandidate) => {
    setOpen(true);
    setEditing(candidate.id);
    setForm(formFromCandidate(candidate));
    setProblems({});
    setMessage(null);
  };

  const add = () => {
    setOpen(true);
    setEditing(null);
    setForm(EMPTY_POINTING_FORM);
    setProblems({});
    setMessage(null);
  };

  function cancelEdit() {
    setOpen(false);
    setEditing(null);
    setForm(EMPTY_POINTING_FORM);
    setProblems({});
  }

  const change = (patch: Partial<PointingForm>, field?: PointingField) => {
    setForm((previous) => ({ ...previous, ...patch }));
    if (field !== undefined) setProblems((previous) => ({ ...previous, [field]: undefined }));
    setMessage(null);
  };

  const submit = async () => {
    if (editing === null && operatorCount >= POINTING_LIMITS.satellites) {
      setProblems({ list: t('antennaAlignment.satellite.problems.tooMany') });
      setMessage({ tone: 'error', text: t('antennaAlignment.satellite.saveFailed') });
      return;
    }
    // The identifier is unique among the built-in satellites and the other operator satellites.
    const taken = list.filter((candidate) => candidate.id !== editing).map((candidate) => candidate.id);
    const result = satelliteFromForm(form, taken);
    if (!result.ok) {
      const next: Partial<Record<PointingField, string>> = {};
      for (const [field, problem] of Object.entries(result.problems) as [PointingField, PointingProblem][]) {
        next[field] = t(`antennaAlignment.satellite.problems.${problem}` as TranslationKey);
      }
      setProblems(next);
      setMessage({ tone: 'error', text: t('antennaAlignment.satellite.saveFailed') });
      return;
    }
    const satellites =
      editing === null
        ? [...own, result.satellite]
        : own.map((item) => (item.id === editing ? result.satellite : item));
    if (await persist(pointingObject(stored.target, satellites))) cancelEdit();
  };

  const visibilityText = (candidate: PointingCandidate): { text: string; below: boolean } => {
    const visibility = visibilityOf(candidate, station);
    switch (visibility.state) {
      case 'visible':
        return {
          text: t('antennaAlignment.satellite.visible', { value: formatNumber(visibility.elevationDeg, { maximumFractionDigits: 0 }) }),
          below: false,
        };
      case 'belowHorizon':
        return {
          text: t('antennaAlignment.satellite.belowHorizon', {
            value: formatNumber(visibility.elevationDeg, { maximumFractionDigits: 0 }),
          }),
          below: true,
        };
      case 'unknown':
        return {
          text: t(visibility.reason === 'noStation' ? 'antennaAlignment.satellite.unknownNoStation' : 'antennaAlignment.satellite.unknownOrbit'),
          below: false,
        };
    }
  };

  const targetVisibility = target === null ? null : visibilityText(target);
  const silentStatus = target?.status !== undefined && target.status !== 'transmitting' ? target.status : null;

  return (
    <Card>
      <CardHeader title={t('antennaAlignment.satellite.title')} />
      <CardBody>
        <p>{t('antennaAlignment.satellite.intro')}</p>
        {station === null && <p className="field-note">{t('antennaAlignment.satellite.stationHint')}</p>}
        <p role="status" data-testid="satellite-status">
          <strong>
            {target !== null
              ? t('antennaAlignment.satellite.selectedStatus', { name: target.name })
              : stored.target !== null
                ? t('antennaAlignment.satellite.staleTarget', { id: stored.target })
                : t('antennaAlignment.satellite.noTarget')}
          </strong>
        </p>
        {conflict && (
          <Alert tone="attention" title={t('antennaAlignment.satellite.conflictTitle')}>
            {t('antennaAlignment.satellite.conflictText')}{' '}
            <Button variant="secondary" onClick={onReload}>
              {t('antennaAlignment.satellite.reload')}
            </Button>
          </Alert>
        )}
        {target !== null && targetVisibility?.below === true && (
          <Alert tone="attention" title={t('antennaAlignment.satellite.belowAlertTitle')}>
            {t('antennaAlignment.satellite.belowAlertText')}
          </Alert>
        )}
        {silentStatus !== null && (
          <Alert tone="attention" title={t('antennaAlignment.satellite.notTransmittingTitle')}>
            {t('antennaAlignment.satellite.notTransmittingText', {
              status: t(`antennaAlignment.satellite.statuses.${silentStatus}` as TranslationKey),
            })}
          </Alert>
        )}
        {shadowed.map((id) => (
          <Alert key={id} tone="attention">
            {t('antennaAlignment.satellite.shadowed', { id })}
          </Alert>
        ))}
        {message !== null && !open && <Alert tone={message.tone}>{message.text}</Alert>}
        {problems.list !== undefined && <Alert tone="error">{problems.list}</Alert>}

        {list.length === 0 ? (
          <p className="field-note">{t('antennaAlignment.satellite.empty')}</p>
        ) : (
          <ul aria-label={t('antennaAlignment.satellite.listLabel')} className="satellite-list">
            {list.map((candidate) => {
              const isTarget = candidate.id === stored.target;
              const visibility = visibilityText(candidate);
              return (
                <li key={candidate.id} data-testid={`satellite-${candidate.id}`}>
                  <h3>
                    {candidate.name}{' '}
                    <Badge tone={candidate.source === 'builtin' ? 'info' : 'attention'}>
                      {t(candidate.source === 'builtin' ? 'antennaAlignment.satellite.builtin' : 'antennaAlignment.satellite.operator')}
                    </Badge>
                  </h3>
                  <dl>
                    <dt>{t('antennaAlignment.satellite.orbit')}</dt>
                    <dd>{t(`antennaAlignment.satellite.orbits.${candidate.orbit}` as TranslationKey)}</dd>
                    {candidate.longitudeDegrees !== null && (
                      <>
                        <dt>{t('antennaAlignment.satellite.longitude')}</dt>
                        <dd>
                          {t('antennaAlignment.satellite.longitudeValue', {
                            value: formatNumber(candidate.longitudeDegrees, { maximumFractionDigits: 2 }),
                          })}
                          {candidate.longitudeSource !== null && (
                            <span className="field-note">
                              {' '}
                              {t('antennaAlignment.satellite.sourceOf', {
                                source: candidate.longitudeSource.source,
                                date: candidate.longitudeSource.verifiedOn,
                              })}
                            </span>
                          )}
                        </dd>
                      </>
                    )}
                    <dt>{t('antennaAlignment.satellite.noradId')}</dt>
                    <dd>
                      {candidate.noradId === null ? t('antennaAlignment.satellite.noradNone') : candidate.noradId}
                      {candidate.noradSource !== null && (
                        <span className="field-note">
                          {' '}
                          {t('antennaAlignment.satellite.sourceOf', {
                            source: candidate.noradSource.source,
                            date: candidate.noradSource.verifiedOn,
                          })}
                        </span>
                      )}
                    </dd>
                    {candidate.status !== null && (
                      <>
                        <dt>{t('antennaAlignment.satellite.status')}</dt>
                        <dd>{t(`antennaAlignment.satellite.statuses.${candidate.status}` as TranslationKey)}</dd>
                      </>
                    )}
                    <dt>{t('antennaAlignment.satellite.visibility')}</dt>
                    <dd data-testid={`visibility-${candidate.id}`}>{visibility.text}</dd>
                    {candidate.notes !== '' && (
                      <>
                        <dt>{t('antennaAlignment.satellite.notes')}</dt>
                        <dd>{candidate.notes}</dd>
                      </>
                    )}
                  </dl>
                  <Can permission="config.change">
                  <div className="form-actions">
                    <Button
                      variant={isTarget ? 'secondary' : 'primary'}
                      disabled={saving || isTarget}
                      aria-label={isTarget ? undefined : t('antennaAlignment.satellite.selectLabel', { name: candidate.name })}
                      onClick={() => { select(candidate); }}
                    >
                      {isTarget ? t('antennaAlignment.satellite.selected') : t('antennaAlignment.satellite.select')}
                    </Button>
                    {candidate.source === 'operator' && (
                      <>
                        <Button
                          variant="secondary"
                          disabled={saving}
                          aria-label={t('antennaAlignment.satellite.editLabel', { name: candidate.name })}
                          onClick={() => { edit(candidate); }}
                        >
                          {t('antennaAlignment.satellite.edit')}
                        </Button>
                        <Button
                          variant="secondary"
                          disabled={saving}
                          aria-label={t('antennaAlignment.satellite.removeLabel', { name: candidate.name })}
                          onClick={() => void remove(candidate)}
                        >
                          {t('antennaAlignment.satellite.remove')}
                        </Button>
                      </>
                    )}
                  </div>
                  </Can>
                </li>
              );
            })}
          </ul>
        )}
        <p className="field-note">{t('antennaAlignment.satellite.visibilityNote')}</p>

        <Can permission="config.change">
          <div className="form-actions">
            <Button onClick={add}>{t('antennaAlignment.satellite.formTitleNew')}</Button>
          </div>
        </Can>
        <Modal
          open={open}
          title={
            editing === null
              ? t('antennaAlignment.satellite.formTitleNew')
              : t('antennaAlignment.satellite.formTitleEdit', { name: form.name || editing })
          }
          closeLabel={t('common.close')}
          onClose={cancelEdit}
          size="large"
          footer={
            <>
              <Button type="button" disabled={saving} onClick={cancelEdit}>
                {t('antennaAlignment.satellite.cancelEdit')}
              </Button>
              <Button variant="primary" disabled={saving} onClick={() => void submit()}>
                {saving
                  ? t('antennaAlignment.satellite.saving')
                  : editing === null
                    ? t('antennaAlignment.satellite.add')
                    : t('antennaAlignment.satellite.update')}
              </Button>
            </>
          }
        >
          <p className="field-note">{t('antennaAlignment.satellite.formHelp')}</p>
          {message !== null && message.tone === 'error' && <Alert tone="error">{message.text}</Alert>}
            <FormGrid>
              <Field label={t('antennaAlignment.satellite.id')} help={t('antennaAlignment.satellite.idHelp')} error={problems.id}>
                {(control) => (
                  <Input {...control} type="text" value={form.id} disabled={editing !== null} onChange={(e) => { change({ id: e.target.value }, 'id'); }} />
                )}
              </Field>
              <Field label={t('antennaAlignment.satellite.name')} error={problems.name}>
                {(control) => (
                  <Input {...control} type="text" value={form.name} onChange={(e) => { change({ name: e.target.value }, 'name'); }} />
                )}
              </Field>
              <Field label={t('antennaAlignment.satellite.orbit')}>
                {(control) => (
                  <Select {...control} value={form.orbit} onChange={(e) => { change({ orbit: e.target.value as PointingForm['orbit'] }); }}>
                    {POINTING_ORBITS.map((orbit) => (
                      <option key={orbit} value={orbit}>
                        {t(`antennaAlignment.satellite.orbits.${orbit}` as TranslationKey)}
                      </option>
                    ))}
                  </Select>
                )}
              </Field>
              {form.orbit === 'geostationary' ? (
                <Field label={t('antennaAlignment.satellite.formLongitude')} error={problems.longitude}>
                  {(control) => (
                    <Input {...control} type="text" inputMode="decimal" value={form.longitude} onChange={(e) => { change({ longitude: e.target.value }, 'longitude'); }} />
                  )}
                </Field>
              ) : (
                <Field label={t('antennaAlignment.satellite.formNorad')} error={problems.norad}>
                  {(control) => (
                    <Input {...control} type="text" inputMode="numeric" value={form.norad} onChange={(e) => { change({ norad: e.target.value }, 'norad'); }} />
                  )}
                </Field>
              )}
              <Field wide label={t('antennaAlignment.satellite.formNotes')} error={problems.notes}>
                {(control) => (
                  <Textarea {...control} rows={3} value={form.notes} onChange={(e) => { change({ notes: e.target.value }, 'notes'); }} />
                )}
              </Field>
            </FormGrid>
        </Modal>
      </CardBody>
    </Card>
  );
}
