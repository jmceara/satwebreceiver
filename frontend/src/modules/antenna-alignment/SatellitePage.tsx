// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';
import { Link, useNavigate } from 'react-router';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import type { OrbitalElements, OrbitalOverview, OrbitalPosition, SatelliteList } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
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
import {
  CollectionScreen,
  collectionPath,
  type CollectionItem,
  type FactRow,
  type ItemAction,
  type ItemAlertDescription,
  type ItemSection,
  type ItemState,
  type ScreenDescription,
  type SettingField,
} from '../../shared/collection';
import { refused, SAVED, type ItemSaveResult } from '../configuration/itemSave';
import { issueMessage } from '../configuration/issueMessage';
import { PositionTimeField, PositionView, useElementsRows } from './OrbitSatellites';
import { utcTimeOf } from './orbitModel';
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

export type SatelliteApi = Pick<
  ApiClient,
  'getConfig' | 'saveConfigSection' | 'getSatellites' | 'getOrbital' | 'getOrbitalPosition' | 'deleteOrbital'
>;

/** The base of the addresses of the satellites: the Satellite tab of Antenna Alignment (ADR-038 Amendment 2). */
export const SATELLITE_BASE = 'antenna-alignment/satellite';

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

type Notice = { readonly tone: 'success' | 'error'; readonly text: string };

/** The options of the Settings section of an operator satellite, and the field of the form each one is. */
const FORM_FIELD_OF: Readonly<Record<string, PointingField>> = {
  id: 'id',
  name: 'name',
  longitude: 'longitude',
  norad: 'norad',
  notes: 'notes',
};

/**
 * The satellites that can be pointed at (task 109) as a collection screen inside the Satellite tab (task 341,
 * ADR-038 Amendment 2): each satellite with *Overview*, *Orbital elements* (the elements stored for its NORAD
 * number, task 110) and, for one the operator defined, *Settings*. Loads the configuration, the satellite
 * profiles and the orbital overview; the satellites are drawn once the first two are read.
 */
export function SatellitePage({ api }: { readonly api: SatelliteApi }) {
  const loadConfig = useCallback((signal: AbortSignal) => api.getConfig({ signal }), [api]);
  const loadSatellites = useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]);
  const loadOrbital = useCallback((signal: AbortSignal) => api.getOrbital({ signal }), [api]);
  const config = useRequest(loadConfig);
  const satellites = useRequest(loadSatellites);
  const orbital = useRequest(loadOrbital);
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
    <SatelliteScreen
      key={config.data.revision}
      api={api}
      revision={config.data.revision}
      section={antenna}
      profiles={satellites.data}
      orbital={{ data: orbital.data, error: orbital.status === 'error' ? orbital.error : null, reload: orbital.reload }}
      onReload={config.reload}
    />
  );
}

/** The orbital overview as read: absent while it is read, with its error when it could not be. */
interface OrbitalState {
  readonly data: OrbitalOverview | null;
  readonly error: unknown;
  readonly reload: () => void;
}

interface SatelliteScreenProps {
  readonly api: SatelliteApi;
  readonly revision: string;
  /** The `antenna` section as stored. */
  readonly section: Record<string, unknown>;
  readonly profiles: SatelliteList;
  readonly orbital: OrbitalState;
  readonly onReload: () => void;
}

/** What a save of the `antenna` section came to. */
type Persisted =
  | { readonly ok: true }
  | {
      readonly ok: false;
      readonly conflict: boolean;
      readonly problems: Partial<Record<PointingField, string>>;
      readonly message: string;
    };

function SatelliteScreen({ api, revision: initialRevision, section: initialSection, profiles, orbital, onReload }: SatelliteScreenProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const navigate = useNavigate();
  const canChange = useCan('config.change');
  const canManage = useCan('satellites.manage');
  const elementsRows = useElementsRows();
  const [revision, setRevision] = useState(initialRevision);
  const [section, setSection] = useState(initialSection);
  // The dialog of a new satellite (task 297, ADR-035); an existing one is edited in its Settings section.
  const [form, setForm] = useState<PointingForm | null>(null);
  const [problems, setProblems] = useState<Partial<Record<PointingField, string>>>({});
  const [message, setMessage] = useState<Notice | null>(null);
  const [conflict, setConflict] = useState(false);
  const [saving, setSaving] = useState(false);
  const [removing, setRemoving] = useState<PointingCandidate | null>(null);
  // The orbital elements: the time of a position, the positions calculated, and the delete asked.
  const [timeText, setTimeText] = useState('');
  const [positions, setPositions] = useState<Readonly<Record<number, OrbitalPosition>>>({});
  const [calculating, setCalculating] = useState<number | null>(null);
  const [failures, setFailures] = useState<Readonly<Record<number, { readonly title: string; readonly text: string }>>>({});
  const [deleting, setDeleting] = useState<{ readonly name: string; readonly elements: OrbitalElements } | null>(null);
  const [deletePending, setDeletePending] = useState(false);

  const stored = readPointing(section.pointing);
  const { list, shadowed } = candidates(profiles.profiles, section.pointing);
  const station: StationPosition | null = stationPosition(section.station);
  const target = list.find((candidate) => candidate.id === stored.target) ?? null;
  const operatorCount = stored.satellites.length;
  const own = stored.satellites.map(storedSatellite);
  const time = utcTimeOf(timeText);

  /** Saves the whole `antenna` section with a new `pointing`, keeping the station, the antenna and the other pointing keys as stored. */
  const persist = async (pointing: Record<string, unknown>): Promise<Persisted> => {
    setSaving(true);
    setMessage(null);
    try {
      const values = { ...section, pointing: { ...otherPointingKeys(section.pointing), ...pointing } };
      const saved = await api.saveConfigSection('antenna', values, revision);
      setRevision(saved.revision);
      setSection(values);
      setProblems({});
      setMessage({ tone: 'success', text: t('antennaAlignment.satellite.saved') });
      // The satellites the orbital data track follow the list.
      orbital.reload();
      return { ok: true };
    } catch (error) {
      if (isApiClientError(error) && error.errorClass === 'conflict') {
        setConflict(true);
        return { ok: false, conflict: true, problems: {}, message: t('antennaAlignment.satellite.conflictText') };
      }
      if (isApiClientError(error) && error.fields.length > 0) {
        const next: Partial<Record<PointingField, string>> = {};
        for (const issue of error.fields) {
          const field = fieldOfPath(issue.field);
          if (field !== null) next[field] ??= issueMessage({ code: issue.code }, t, issue.message);
        }
        setMessage({ tone: 'error', text: t('antennaAlignment.satellite.saveFailed') });
        return { ok: false, conflict: false, problems: next, message: t('antennaAlignment.satellite.saveFailed') };
      }
      const text = isApiClientError(error) ? error.message : t('antennaAlignment.satellite.saveFailed');
      setMessage({ tone: 'error', text });
      return { ok: false, conflict: false, problems: {}, message: text };
    } finally {
      setSaving(false);
    }
  };

  const select = (candidate: PointingCandidate) => {
    void persist(pointingObject(candidate.id, own));
  };

  const remove = async (candidate: PointingCandidate) => {
    const remaining = stored.satellites.filter((item) => item.id !== candidate.id).map(storedSatellite);
    // A removed satellite cannot stay selected.
    const keep = stored.target === candidate.id ? null : stored.target;
    const outcome = await persist(pointingObject(keep, remaining));
    if (!outcome.ok) setProblems(outcome.problems);
    else void navigate(collectionPath(SATELLITE_BASE));
  };

  const add = () => {
    setForm(EMPTY_POINTING_FORM);
    setProblems({});
    setMessage(null);
  };

  const closeForm = () => {
    setForm(null);
    setProblems({});
  };

  const change = (patch: Partial<PointingForm>, field?: PointingField) => {
    setForm((previous) => (previous === null ? null : { ...previous, ...patch }));
    if (field !== undefined) setProblems((previous) => ({ ...previous, [field]: undefined }));
    setMessage(null);
  };

  const problemTexts = (found: Partial<Record<PointingField, PointingProblem>>): Partial<Record<PointingField, string>> => {
    const next: Partial<Record<PointingField, string>> = {};
    for (const [field, problem] of Object.entries(found) as [PointingField, PointingProblem][]) {
      next[field] = t(`antennaAlignment.satellite.problems.${problem}` as TranslationKey);
    }
    return next;
  };

  const submit = async () => {
    if (form === null) return;
    if (operatorCount >= POINTING_LIMITS.satellites) {
      setProblems({ list: t('antennaAlignment.satellite.problems.tooMany') });
      setMessage({ tone: 'error', text: t('antennaAlignment.satellite.saveFailed') });
      return;
    }
    // The identifier is unique among the built-in satellites and the other operator satellites.
    const result = satelliteFromForm(form, list.map((candidate) => candidate.id));
    if (!result.ok) {
      setProblems(problemTexts(result.problems));
      setMessage({ tone: 'error', text: t('antennaAlignment.satellite.saveFailed') });
      return;
    }
    const outcome = await persist(pointingObject(stored.target, [...own, result.satellite]));
    if (outcome.ok) {
      const id = String(result.satellite.id);
      closeForm();
      void navigate(collectionPath(SATELLITE_BASE, id));
    } else {
      setProblems(outcome.problems);
    }
  };

  /** Saves the Settings section of an operator satellite: that satellite alone, the others as stored. */
  const saveSettings = async (candidate: PointingCandidate, changes: Readonly<Record<string, unknown>>): Promise<ItemSaveResult> => {
    const text = (option: keyof PointingForm, fallback: string) => {
      const value = changes[option];
      return typeof value === 'string' ? value : fallback;
    };
    const before = formFromCandidate(candidate);
    const edited: PointingForm = {
      id: before.id,
      name: text('name', before.name),
      orbit: changes.orbit === 'other' || changes.orbit === 'geostationary' ? changes.orbit : before.orbit,
      longitude: text('longitude', before.longitude),
      norad: text('norad', before.norad),
      notes: text('notes', before.notes),
    };
    const taken = list.filter((item) => item.id !== candidate.id).map((item) => item.id);
    const result = satelliteFromForm(edited, taken);
    const details = (found: Partial<Record<PointingField, string>>) => {
      const byOption: Record<string, Record<string, string>> = {};
      let rest: string | null = null;
      for (const [field, problem] of Object.entries(found) as [PointingField, string | undefined][]) {
        if (problem === undefined) continue;
        const option = Object.keys(FORM_FIELD_OF).find((key) => FORM_FIELD_OF[key] === field);
        if (option === undefined) rest = problem;
        else byOption[option] = { '': problem };
      }
      return { byOption, rest };
    };
    if (!result.ok) {
      const { byOption, rest } = details(problemTexts(result.problems));
      return { ok: false, cancelled: false, details: byOption, message: rest };
    }
    const outcome = await persist(pointingObject(stored.target, own.map((item) => (item.id === candidate.id ? result.satellite : item))));
    if (outcome.ok) return SAVED;
    const { byOption, rest } = details(outcome.problems);
    if (Object.keys(byOption).length === 0) return refused(rest ?? outcome.message);
    return { ok: false, cancelled: false, details: byOption, message: rest };
  };

  const calculate = async (elements: OrbitalElements) => {
    const norad = elements.noradId;
    setCalculating(norad);
    setPositions((current) => Object.fromEntries(Object.entries(current).filter(([key]) => key !== String(norad))));
    setFailures((current) => Object.fromEntries(Object.entries(current).filter(([key]) => key !== String(norad))));
    try {
      const answer = await api.getOrbitalPosition(norad, time ?? undefined);
      setPositions((current) => ({ ...current, [norad]: answer }));
    } catch (error) {
      if (!(isApiClientError(error) && error.kind === 'aborted')) {
        setFailures((current) => ({
          ...current,
          [norad]: { title: t('antennaAlignment.orbit.position.failedTitle'), text: presentApiError(error, i18n).message },
        }));
      }
    } finally {
      setCalculating(null);
    }
  };

  const deleteElements = async (elements: OrbitalElements) => {
    const norad = elements.noradId;
    setDeletePending(true);
    try {
      await api.deleteOrbital(norad);
      setPositions((current) => Object.fromEntries(Object.entries(current).filter(([key]) => key !== String(norad))));
      orbital.reload();
    } catch (error) {
      setFailures((current) => ({
        ...current,
        [norad]: { title: t('antennaAlignment.orbit.delete.failedTitle'), text: presentApiError(error, i18n).message },
      }));
    } finally {
      setDeletePending(false);
    }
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

  const orbitText = (candidate: PointingCandidate) => t(`antennaAlignment.satellite.orbits.${candidate.orbit}` as TranslationKey);
  const longitudeText = (candidate: PointingCandidate) =>
    candidate.longitudeDegrees === null
      ? null
      : t('antennaAlignment.satellite.longitudeValue', { value: formatNumber(candidate.longitudeDegrees, { maximumFractionDigits: 2 }) });
  const noradText = (candidate: PointingCandidate) =>
    candidate.noradId === null ? t('antennaAlignment.satellite.noradNone') : String(candidate.noradId);
  const statusText = (candidate: PointingCandidate) =>
    candidate.status === null ? null : t(`antennaAlignment.satellite.statuses.${candidate.status}` as TranslationKey);
  const sourceOf = (verified: { readonly source: string; readonly verifiedOn: string } | null) =>
    verified === null ? undefined : t('antennaAlignment.satellite.sourceOf', { source: verified.source, date: verified.verifiedOn });

  /** The elements stored for a satellite: `undefined` while the orbital data are not read. */
  const elementsOf = (candidate: PointingCandidate): OrbitalElements | null | undefined => {
    if (orbital.data === null) return undefined;
    const tracked = orbital.data.satellites.find((satellite) => satellite.id === candidate.id);
    return tracked?.elements ?? null;
  };

  /** The state of a satellite: unusable elements, then a verified status other than transmitting, then old elements. */
  const stateOf = (candidate: PointingCandidate, elements: OrbitalElements | null | undefined): ItemState => {
    if (elements != null && !elements.valid) {
      return { name: 'Error', reason: t('antennaAlignment.satellite.elementsInvalid') };
    }
    if (candidate.status !== null && candidate.status !== 'transmitting') {
      return { name: 'Stopped', reason: statusText(candidate) ?? undefined };
    }
    if (elements?.ageState === 'warning') {
      return { name: 'Warning', reason: t('antennaAlignment.orbit.elements.oldReason', { days: elements.warnAfterDays }) };
    }
    return { name: 'Available' };
  };

  /** The notices of the target: below the horizon, or a verified status other than transmitting. */
  const alertOf = (candidate: PointingCandidate): ItemAlertDescription | undefined => {
    if (candidate.id !== stored.target) return undefined;
    if (visibilityText(candidate).below) {
      return { tone: 'attention', title: t('antennaAlignment.satellite.belowAlertTitle'), text: t('antennaAlignment.satellite.belowAlertText') };
    }
    const status = statusText(candidate);
    if (candidate.status !== null && candidate.status !== 'transmitting' && status !== null) {
      return {
        tone: 'attention',
        title: t('antennaAlignment.satellite.notTransmittingTitle'),
        text: t('antennaAlignment.satellite.notTransmittingText', { status }),
      };
    }
    return undefined;
  };

  const actionsOf = (candidate: PointingCandidate, elements: OrbitalElements | null | undefined): ItemAction[] => {
    const actions: ItemAction[] = [];
    const isTarget = candidate.id === stored.target;
    if (canChange) {
      actions.push({
        id: 'select',
        label: isTarget ? t('antennaAlignment.satellite.selected') : t('antennaAlignment.satellite.select'),
        primary: !isTarget,
        quick: true,
        disabled: saving || isTarget,
        onAct: () => {
          select(candidate);
        },
      });
      if (candidate.source === 'operator') {
        actions.push(
          {
            id: 'edit',
            label: t('antennaAlignment.satellite.edit'),
            disabled: saving,
            onAct: () => {
              void navigate(collectionPath(SATELLITE_BASE, candidate.id, 'settings'));
            },
          },
          {
            id: 'remove',
            label: t('antennaAlignment.satellite.remove'),
            danger: true,
            disabled: saving,
            onAct: () => {
              setRemoving(candidate);
            },
          },
        );
      }
    }
    if (elements != null && elements.valid) {
      actions.push({
        id: 'position',
        label: t('antennaAlignment.orbit.position.button'),
        disabled: calculating !== null || time === null,
        onAct: () => {
          void navigate(collectionPath(SATELLITE_BASE, candidate.id, 'elements'));
          void calculate(elements);
        },
      });
    }
    if (elements != null && canManage) {
      actions.push({
        id: 'delete-elements',
        label: t('antennaAlignment.satellite.deleteElements'),
        danger: true,
        disabled: deletePending,
        onAct: () => {
          setDeleting({ name: candidate.name, elements });
        },
      });
    }
    return actions;
  };

  const overviewOf = (candidate: PointingCandidate): ItemSection => {
    const longitude = longitudeText(candidate);
    const status = statusText(candidate);
    const rows: FactRow[] = [
      {
        id: 'source',
        label: t('antennaAlignment.satellite.source'),
        value: t(candidate.source === 'builtin' ? 'antennaAlignment.satellite.builtin' : 'antennaAlignment.satellite.operator'),
      },
      { id: 'orbit', label: t('antennaAlignment.satellite.orbit'), value: orbitText(candidate) },
      ...(longitude === null
        ? []
        : [{ id: 'longitude', label: t('antennaAlignment.satellite.longitude'), value: longitude, mono: true, note: sourceOf(candidate.longitudeSource) }]),
      { id: 'norad', label: t('antennaAlignment.satellite.noradId'), value: noradText(candidate), mono: candidate.noradId !== null, note: sourceOf(candidate.noradSource) },
      ...(status === null ? [] : [{ id: 'status', label: t('antennaAlignment.satellite.status'), value: status }]),
      {
        id: 'visibility',
        label: t('antennaAlignment.satellite.visibility'),
        value: <span data-testid={`visibility-${candidate.id}`}>{visibilityText(candidate).text}</span>,
      },
      ...(candidate.notes === '' ? [] : [{ id: 'notes', label: t('antennaAlignment.satellite.notes'), value: candidate.notes }]),
    ];
    return { id: 'overview', label: t('antennaAlignment.satellite.section.overview'), blocks: [{ kind: 'facts', rows }] };
  };

  const elementsSectionOf = (candidate: PointingCandidate, elements: OrbitalElements | null | undefined): ItemSection => {
    const label = t('antennaAlignment.satellite.section.elements');
    if (elements === undefined) {
      return {
        id: 'elements',
        label,
        blocks: [
          {
            kind: 'live',
            summary: t('antennaAlignment.satellite.elementsReading'),
            content:
              orbital.error === null ? <LoadingIndicator /> : <ErrorBlock error={orbital.error} onRetry={orbital.reload} />,
          },
        ],
      };
    }
    if (elements === null) {
      return {
        id: 'elements',
        label,
        blocks: [
          {
            kind: 'text',
            text:
              candidate.noradId === null
                ? t('antennaAlignment.satellite.elementsNoNorad')
                : `${t('antennaAlignment.orbit.satellites.noElements')}. ${t('antennaAlignment.orbit.satellites.noElementsHelp')}`,
          },
        ],
      };
    }
    const norad = elements.noradId;
    const position = positions[norad];
    const failure = failures[norad];
    return {
      id: 'elements',
      label,
      blocks: [
        { kind: 'text', text: t('antennaAlignment.satellite.elementsIntro', { norad: String(norad) }) },
        { kind: 'facts', rows: elementsRows(elements) },
        {
          kind: 'live',
          heading: t('antennaAlignment.satellite.positionHeading'),
          summary: t('antennaAlignment.orbit.position.button'),
          content: (
            <div className="orbit-elements" data-testid={`orbit-elements-${String(norad)}`}>
              {elements.valid && (
                <>
                  <div className="orbit-time">
                    <PositionTimeField
                      text={timeText}
                      problem={time === null ? t('antennaAlignment.orbit.satellites.timeInvalid') : undefined}
                      onChange={setTimeText}
                    />
                  </div>
                  <div className="form-actions">
                    <Button
                      variant="secondary"
                      disabled={calculating !== null || time === null}
                      aria-label={t('antennaAlignment.orbit.position.buttonLabel', { name: candidate.name })}
                      onClick={() => void calculate(elements)}
                    >
                      {calculating === norad ? t('antennaAlignment.orbit.position.calculating') : t('antennaAlignment.orbit.position.button')}
                    </Button>
                  </div>
                </>
              )}
              {failure !== undefined && (
                <Alert tone="error" title={failure.title}>
                  {failure.text}
                </Alert>
              )}
              {position !== undefined && <PositionView position={position} />}
            </div>
          ),
        },
      ],
    };
  };

  const settingsOf = (candidate: PointingCandidate): ItemSection => {
    const form = formFromCandidate(candidate);
    const field = (option: keyof PointingForm, rest: Omit<SettingField, 'key' | 'option' | 'mode'>): SettingField => ({
      key: `antenna.pointing.satellites.${candidate.id}.${option}`,
      option,
      // The editor of an operator satellite was simple (task 109): every field is in both modes.
      mode: 'simple',
      ...rest,
    });
    return {
      id: 'settings',
      label: t('antennaAlignment.satellite.section.settings'),
      blocks: [
        { kind: 'text', text: t('antennaAlignment.satellite.formHelp') },
        {
          kind: 'settings',
          groups: [
            {
              id: 'satellite',
              label: t('antennaAlignment.satellite.settingsGroup'),
              fields: [
                // The identifier names the satellite in the target and in the address: it is not changed.
                field('id', {
                  label: t('antennaAlignment.satellite.id'),
                  control: { type: 'choice', choices: [{ value: form.id, label: form.id }] },
                  value: form.id,
                }),
                field('name', {
                  label: t('antennaAlignment.satellite.name'),
                  control: { type: 'text', maxLength: POINTING_LIMITS.nameChars },
                  value: form.name,
                }),
                field('orbit', {
                  label: t('antennaAlignment.satellite.orbit'),
                  control: {
                    type: 'choice',
                    choices: POINTING_ORBITS.map((orbit) => ({ value: orbit, label: t(`antennaAlignment.satellite.orbits.${orbit}` as TranslationKey) })),
                  },
                  value: form.orbit,
                }),
                field('longitude', {
                  label: t('antennaAlignment.satellite.formLongitude'),
                  control: { type: 'text' },
                  value: form.longitude,
                  shownWhen: { option: 'orbit', values: ['geostationary'] },
                }),
                field('norad', {
                  label: t('antennaAlignment.satellite.formNorad'),
                  control: { type: 'text' },
                  value: form.norad,
                  shownWhen: { option: 'orbit', values: ['other'] },
                }),
                field('notes', {
                  label: t('antennaAlignment.satellite.formNotes'),
                  control: { type: 'text', maxLength: POINTING_LIMITS.notesChars, lines: 3 },
                  value: form.notes,
                }),
              ],
            },
          ],
          save: (changes) => saveSettings(candidate, changes),
        },
      ],
    };
  };

  const itemOf = (candidate: PointingCandidate): CollectionItem => {
    const elements = elementsOf(candidate);
    const isTarget = candidate.id === stored.target;
    const source = t(`antennaAlignment.orbit.satellites.kinds.${candidate.source}` as TranslationKey);
    const longitude = longitudeText(candidate);
    const where =
      longitude !== null
        ? `${orbitText(candidate)}, ${longitude}`
        : candidate.noradId !== null
          ? `${orbitText(candidate)}, ${t('antennaAlignment.satellite.descriptionNorad', { id: String(candidate.noradId) })}`
          : orbitText(candidate);
    const sections = [overviewOf(candidate), elementsSectionOf(candidate, elements)];
    if (candidate.source === 'operator' && canChange) sections.push(settingsOf(candidate));
    return {
      id: candidate.id,
      name: candidate.name,
      description: where,
      state: stateOf(candidate, elements),
      tag: isTarget ? t('antennaAlignment.satellite.targetTag', { source }) : source,
      summary: { orbit: where, norad: noradText(candidate), visibility: visibilityText(candidate).text },
      actions: actionsOf(candidate, elements),
      alert: alertOf(candidate),
      sections,
    };
  };

  const toolbar = (
    <div className="satellite-toolbar">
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
      {shadowed.map((id) => (
        <Alert key={id} tone="attention">
          {t('antennaAlignment.satellite.shadowed', { id })}
        </Alert>
      ))}
      {message !== null && form === null && <Alert tone={message.tone}>{message.text}</Alert>}
      {problems.list !== undefined && form === null && <Alert tone="error">{problems.list}</Alert>}
      <p className="field-note">
        {t('antennaAlignment.satellite.visibilityNote')}{' '}
        <Link to="/antenna-alignment/orbit">{t('antennaAlignment.satellite.orbitLink')}</Link>
      </p>
    </div>
  );

  const description: ScreenDescription = {
    module: SATELLITE_BASE,
    title: t('antennaAlignment.satellite.screenTitle'),
    purpose: t('antennaAlignment.satellite.intro'),
    noun: { one: t('antennaAlignment.satellite.noun.one'), many: t('antennaAlignment.satellite.noun.many') },
    add: canChange ? { label: t('antennaAlignment.satellite.formTitleNew'), onAdd: add } : undefined,
    summaryColumns: [
      { id: 'orbit', label: t('antennaAlignment.satellite.orbit') },
      { id: 'norad', label: t('antennaAlignment.satellite.noradId') },
      { id: 'visibility', label: t('antennaAlignment.satellite.visibility') },
    ],
    items: list.map(itemOf),
    empty: { title: t('antennaAlignment.satellite.emptyTitle'), text: t('antennaAlignment.satellite.empty') },
    toolbar,
  };

  return (
    <>
      <CollectionScreen description={description} embedded />
      <ConfirmDialog
        open={removing !== null}
        tone="danger"
        title={t('antennaAlignment.satellite.removeTitle', { name: removing?.name ?? '' })}
        message={
          <p>
            {t('antennaAlignment.satellite.removeText')}
            {removing !== null && removing.id === stored.target ? ` ${t('antennaAlignment.satellite.removeTarget')}` : ''}
          </p>
        }
        confirmLabel={t('antennaAlignment.satellite.remove')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setRemoving(null);
        }}
        onConfirm={() => {
          const candidate = removing;
          setRemoving(null);
          if (candidate !== null) void remove(candidate);
        }}
      />
      <ConfirmDialog
        open={deleting !== null}
        tone="danger"
        title={t('antennaAlignment.orbit.delete.title')}
        message={
          <p>
            {deleting === null
              ? ''
              : t('antennaAlignment.orbit.delete.text', { name: deleting.name, norad: String(deleting.elements.noradId) })}
          </p>
        }
        confirmLabel={t('antennaAlignment.orbit.delete.button')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setDeleting(null);
        }}
        onConfirm={() => {
          const asked = deleting;
          setDeleting(null);
          if (asked !== null) void deleteElements(asked.elements);
        }}
      />
      <Modal
        open={form !== null}
        title={t('antennaAlignment.satellite.formTitleNew')}
        closeLabel={t('common.close')}
        onClose={closeForm}
        size="large"
        footer={
          <>
            <Button type="button" disabled={saving} onClick={closeForm}>
              {t('antennaAlignment.satellite.cancelEdit')}
            </Button>
            <Button variant="primary" disabled={saving} onClick={() => void submit()}>
              {saving ? t('antennaAlignment.satellite.saving') : t('antennaAlignment.satellite.add')}
            </Button>
          </>
        }
      >
        {form !== null && (
          <>
            <p className="field-note">{t('antennaAlignment.satellite.formHelp')}</p>
            {message !== null && message.tone === 'error' && <Alert tone="error">{message.text}</Alert>}
            {problems.list !== undefined && <Alert tone="error">{problems.list}</Alert>}
            <FormGrid>
              <Field label={t('antennaAlignment.satellite.id')} help={t('antennaAlignment.satellite.idHelp')} error={problems.id}>
                {(control) => (
                  <Input {...control} type="text" value={form.id} onChange={(e) => { change({ id: e.target.value }, 'id'); }} />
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
          </>
        )}
      </Modal>
    </>
  );
}
