// SPDX-License-Identifier: GPL-3.0-or-later

import { ClipboardList, Trash2 } from 'lucide-react';
import { useCallback, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import type { AlignmentEntry, AlignmentEntryRequest } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Icon } from '../../components/Icon';
import { IconButton } from '../../components/IconButton';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Modal } from '../../components/Modal';
import { Textarea } from '../../components/Textarea';
import { MISSING_VALUE } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';
import { parseNumber } from '../spectrum/quality';
import { useCommand } from '../spectrum/useCommand';

/** What the log needs from the application. */
export interface AlignmentLogServices {
  readonly api: Pick<ApiClient, 'getAlignmentLog' | 'recordAlignment' | 'deleteAlignmentEntry'>;
}

/** The most entries the table compares. */
const COMPARE_LIMIT = 2;

interface Draft {
  readonly satellite: string;
  readonly azimuth: string;
  readonly elevation: string;
  readonly skew: string;
  readonly notes: string;
}

const EMPTY_DRAFT: Draft = { satellite: '', azimuth: '', elevation: '', skew: '', notes: '' };

/** The ranges the server accepts, in degrees. */
const RANGES = { azimuth: [0, 360], elevation: [-90, 90], skew: [-180, 180] } as const;

/** Whether a text is empty or a number inside the range. */
function acceptable(text: string, [low, high]: readonly [number, number]): boolean {
  if (text.trim() === '') return true;
  const value = parseNumber(text);
  return value !== null && value >= low && value <= high;
}

/** The request of a draft: only the fields the operator filled in. */
export function requestOf(draft: Draft, device: string | null): AlignmentEntryRequest {
  const request: { -readonly [K in keyof AlignmentEntryRequest]: AlignmentEntryRequest[K] } = {};
  if (device !== null) request.device = device;
  if (draft.satellite.trim() !== '') request.satellite = draft.satellite.trim();
  const azimuth = parseNumber(draft.azimuth);
  const elevation = parseNumber(draft.elevation);
  const skew = parseNumber(draft.skew);
  if (azimuth !== null) request.azimuthDeg = azimuth;
  if (elevation !== null) request.elevationDeg = elevation;
  if (skew !== null) request.skewDeg = skew;
  if (draft.notes.trim() !== '') request.notes = draft.notes.trim();
  return request;
}

/** The difference `b - a` of two optional values; `null` when either is missing (never against zero). */
export function difference(a: number | null | undefined, b: number | null | undefined): number | null {
  return a === null || a === undefined || b === null || b === undefined ? null : b - a;
}

interface AlignmentLogProps {
  readonly services: AlignmentLogServices;
  /** The device the readings are taken with. */
  readonly device: string | null;
  /** The satellite a new entry starts with (the alignment assistant's choice); empty when absent. */
  readonly defaultSatellite?: string;
}

/**
 * The alignment log: the positions the operator enters with the readings the station takes at that
 * moment (the spectrum estimate and the decoder metrics, each labelled), a list that can be deleted
 * from, and a comparison of two entries.
 */
export function AlignmentLog({ services, device, defaultSatellite = '' }: AlignmentLogProps) {
  const i18n = useI18n();
  const { t, formatNumber, formatDateTime } = i18n;
  const { api } = services;
  const load = useCallback((signal: AbortSignal) => api.getAlignmentLog({ signal }), [api]);
  const log = useRequest(load);
  const emptyDraft: Draft = { ...EMPTY_DRAFT, satellite: defaultSatellite };
  const [draft, setDraft] = useState<Draft>(emptyDraft);
  // The new reading is entered in a dialog (task 297, ADR-035).
  const [open, setOpen] = useState(false);
  const [chosen, setChosen] = useState<readonly number[]>([]);
  const [removing, setRemoving] = useState<AlignmentEntry | null>(null);
  const canManage = useCan('antenna.manage');
  const record = useCommand((request: AlignmentEntryRequest) => api.recordAlignment(request));
  const remove = useCommand((id: number) => api.deleteAlignmentEntry(id));

  const valid =
    acceptable(draft.azimuth, RANGES.azimuth) &&
    acceptable(draft.elevation, RANGES.elevation) &&
    acceptable(draft.skew, RANGES.skew);
  const hasPosition = [draft.azimuth, draft.elevation, draft.skew].some((text) => text.trim() !== '');
  const set = (patch: Partial<Draft>) => {
    setDraft({ ...draft, ...patch });
  };
  const failure = record.error ?? remove.error;
  const entries = log.data?.entries ?? [];
  const limit = log.data?.limit ?? null;
  const compared = chosen.map((id) => entries.find((entry) => entry.id === id)).filter((entry): entry is AlignmentEntry => entry !== undefined);

  const degrees = (value: number | null) =>
    value === null ? MISSING_VALUE : t('antennaAlignment.log.degrees', { value: formatNumber(value) });
  const time = (entry: AlignmentEntry) => {
    const date = new Date(entry.recordedAt);
    return Number.isNaN(date.getTime()) ? entry.recordedAt : formatDateTime(date, 'utc');
  };

  return (
    <Card>
      <CardHeader title={t('antennaAlignment.log.title')} />
      <CardBody>
        <div className="alignment-log">
          <p className="alignment-note">{t('antennaAlignment.log.help')}</p>
          {canManage && (
          <div className="alignment-actions">
            <Button
              variant="primary"
              onClick={() => {
                setOpen(true);
              }}
            >
              {t('antennaAlignment.log.open')}
            </Button>
          </div>
          )}
          {canManage && (
          <Modal
            open={open}
            title={t('antennaAlignment.log.open')}
            closeLabel={t('common.close')}
            onClose={() => {
              setOpen(false);
            }}
            size="large"
            footer={
              <>
                <Button
                  onClick={() => {
                    setOpen(false);
                  }}
                >
                  {t('common.cancel')}
                </Button>
                <Button type="submit" form="alignment-log-form" variant="primary" disabled={!valid || record.pending || !hasPosition}>
                  {record.pending ? t('antennaAlignment.log.recording') : t('antennaAlignment.log.record')}
                </Button>
              </>
            }
          >
          {failure !== null && (
            <Alert tone="error" title={t('antennaAlignment.log.refused')}>
              {presentApiError(failure, i18n).message}
            </Alert>
          )}
          <form
            id="alignment-log-form"
            onSubmit={(event) => {
              event.preventDefault();
              if (!valid) return;
              void record.run(requestOf(draft, device)).then((answer) => {
                if (answer !== null) {
                  setDraft(emptyDraft);
                  setOpen(false);
                  log.reload();
                }
              });
            }}
          >
            <FormGrid>
              <Field label={t('antennaAlignment.log.satellite')}>
                {(control) => (
                  <Input
                    {...control}
                    value={draft.satellite}
                    maxLength={256}
                    onChange={(event) => {
                      set({ satellite: event.target.value });
                    }}
                  />
                )}
              </Field>
              {(['azimuth', 'elevation', 'skew'] as const).map((name) => (
                <Field
                  key={name}
                  label={t(`antennaAlignment.log.${name}`)}
                  help={t('antennaAlignment.log.range', { low: RANGES[name][0], high: RANGES[name][1] })}
                  error={acceptable(draft[name], RANGES[name]) ? undefined : t('antennaAlignment.log.outOfRange')}
                >
                  {(control) => (
                    <Input
                      {...control}
                      inputMode="decimal"
                      value={draft[name]}
                      onChange={(event) => {
                        set({ [name]: event.target.value });
                      }}
                    />
                  )}
                </Field>
              ))}
              <Field label={t('antennaAlignment.log.notes')} wide>
                {(control) => (
                  <Textarea
                    {...control}
                    rows={2}
                    maxLength={2000}
                    value={draft.notes}
                    onChange={(event) => {
                      set({ notes: event.target.value });
                    }}
                  />
                )}
              </Field>
            </FormGrid>
          </form>
          </Modal>
          )}
          {failure !== null && !open && (
            <Alert tone="error" title={t('antennaAlignment.log.refused')}>
              {presentApiError(failure, i18n).message}
            </Alert>
          )}

          {log.status === 'loading' && log.data === null && <LoadingIndicator />}
          {log.status === 'error' && <ErrorBlock error={log.error} onRetry={log.reload} />}
          {log.data !== null && entries.length === 0 && (
            <EmptyState icon={ClipboardList} title={t('antennaAlignment.log.emptyTitle')}>{t('antennaAlignment.log.emptyText')}</EmptyState>
          )}
          {entries.length > 0 && (
            <div className="alignment-scroll">
              <table className="alignment-table">
                <caption className="visually-hidden">{t('antennaAlignment.log.title')}</caption>
                <thead>
                  <tr>
                    <th scope="col">{t('antennaAlignment.log.compare')}</th>
                    <th scope="col">{t('antennaAlignment.log.time')}</th>
                    <th scope="col">{t('antennaAlignment.log.satellite')}</th>
                    <th scope="col">{t('antennaAlignment.log.azimuth')}</th>
                    <th scope="col">{t('antennaAlignment.log.elevation')}</th>
                    <th scope="col">{t('antennaAlignment.log.skew')}</th>
                    <th scope="col">{t('antennaAlignment.log.snr')}</th>
                    <th scope="col">{t('antennaAlignment.log.errorRate')}</th>
                    <th scope="col">{t('antennaAlignment.log.notes')}</th>
                    <th scope="col">
                      <span className="visually-hidden">{t('antennaAlignment.log.delete')}</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {entries.map((entry) => {
                    const picked = chosen.includes(entry.id);
                    return (
                      <tr key={entry.id}>
                        <td>
                          <input
                            type="checkbox"
                            checked={picked}
                            disabled={!picked && chosen.length >= COMPARE_LIMIT}
                            aria-label={t('antennaAlignment.log.compareEntry', { time: time(entry) })}
                            onChange={() => {
                              setChosen(picked ? chosen.filter((id) => id !== entry.id) : [...chosen, entry.id]);
                            }}
                          />
                        </td>
                        <td>{time(entry)}</td>
                        <td>{entry.satellite ?? MISSING_VALUE}</td>
                        <td>{degrees(entry.azimuthDeg)}</td>
                        <td>{degrees(entry.elevationDeg)}</td>
                        <td>{degrees(entry.skewDeg)}</td>
                        <td>
                          {entry.spectrum === null
                            ? MISSING_VALUE
                            : t('antennaAlignment.log.db', { value: formatNumber(entry.spectrum.snrDb, { maximumFractionDigits: 1 }) })}
                        </td>
                        <td>
                          {entry.decoder?.channelErrorRatePercent == null
                            ? MISSING_VALUE
                            : t('antennaAlignment.log.percent', {
                                value: formatNumber(entry.decoder.channelErrorRatePercent, { maximumFractionDigits: 1 }),
                              })}
                        </td>
                        <td className="alignment-notes">{entry.notes === '' ? MISSING_VALUE : entry.notes}</td>
                        <td>
                          {canManage && (
                          <IconButton
                            tone="danger"
                            label={t('antennaAlignment.log.deleteEntry', { time: time(entry) })}
                            onClick={() => {
                              setRemoving(entry);
                            }}
                          >
                            <Icon icon={Trash2} />
                          </IconButton>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
          {limit !== null && entries.length > 0 && (
            <p className="alignment-note">{t('antennaAlignment.log.count', { count: entries.length, limit })}</p>
          )}

          {compared.length === COMPARE_LIMIT && <Comparison first={compared[0]} second={compared[1]} />}
        </div>
        <ConfirmDialog
          open={removing !== null}
          tone="danger"
          title={t('antennaAlignment.log.deleteTitle')}
          message={<p>{t('antennaAlignment.log.deleteText')}</p>}
          confirmLabel={t('antennaAlignment.log.delete')}
          cancelLabel={t('common.cancel')}
          closeLabel={t('common.close')}
          onCancel={() => {
            setRemoving(null);
          }}
          onConfirm={() => {
            const entry = removing;
            setRemoving(null);
            if (entry === null) return;
            void remove.run(entry.id).then((answer) => {
              if (answer !== null) {
                setChosen((current) => current.filter((id) => id !== entry.id));
                log.reload();
              }
            });
          }}
        />
      </CardBody>
    </Card>
  );
}

/** Two entries side by side with the difference of each value (the second minus the first). */
function Comparison({ first, second }: { readonly first: AlignmentEntry | undefined; readonly second: AlignmentEntry | undefined }) {
  const { t, formatNumber, formatDateTime } = useI18n();
  if (first === undefined || second === undefined) return null;
  const when = (entry: AlignmentEntry) => formatDateTime(new Date(entry.recordedAt), 'utc');
  const rows: { readonly key: string; readonly label: string; readonly a: number | null; readonly b: number | null; readonly unit: string }[] = [
    { key: 'azimuth', label: t('antennaAlignment.log.azimuth'), a: first.azimuthDeg, b: second.azimuthDeg, unit: '°' },
    { key: 'elevation', label: t('antennaAlignment.log.elevation'), a: first.elevationDeg, b: second.elevationDeg, unit: '°' },
    { key: 'skew', label: t('antennaAlignment.log.skew'), a: first.skewDeg, b: second.skewDeg, unit: '°' },
    { key: 'snr', label: t('antennaAlignment.log.snr'), a: first.spectrum?.snrDb ?? null, b: second.spectrum?.snrDb ?? null, unit: 'dB' },
    {
      key: 'power',
      label: t('antennaAlignment.log.power'),
      a: first.spectrum?.channelPowerDbfs ?? null,
      b: second.spectrum?.channelPowerDbfs ?? null,
      unit: 'dBFS',
    },
    {
      key: 'errorRate',
      label: t('antennaAlignment.log.errorRate'),
      a: first.decoder?.channelErrorRatePercent ?? null,
      b: second.decoder?.channelErrorRatePercent ?? null,
      unit: '%',
    },
  ];
  const show = (value: number | null, unit: string) =>
    value === null ? MISSING_VALUE : `${formatNumber(value, { maximumFractionDigits: 2 })} ${unit}`;
  return (
    <section className="alignment-compare" aria-labelledby="alignment-compare-title">
      <h3 id="alignment-compare-title" className="alignment-heading">
        {t('antennaAlignment.log.comparison')}
      </h3>
      <table className="alignment-table">
        <thead>
          <tr>
            <th scope="col">{t('antennaAlignment.log.value')}</th>
            <th scope="col">{when(first)}</th>
            <th scope="col">{when(second)}</th>
            <th scope="col">{t('antennaAlignment.log.difference')}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => {
            const delta = difference(row.a, row.b);
            return (
              <tr key={row.key}>
                <th scope="row">{row.label}</th>
                <td>{show(row.a, row.unit)}</td>
                <td>{show(row.b, row.unit)}</td>
                <td>{delta === null ? MISSING_VALUE : `${delta > 0 ? '+' : ''}${formatNumber(delta, { maximumFractionDigits: 2 })} ${row.unit}`}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <p className="alignment-note">{t('antennaAlignment.log.sourceNote')}</p>
    </section>
  );
}
