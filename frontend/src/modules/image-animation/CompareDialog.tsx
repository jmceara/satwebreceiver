// SPDX-License-Identifier: GPL-3.0-or-later

import { Film, ImageIcon } from 'lucide-react';
import { type ReactNode, useCallback, useEffect, useId, useRef } from 'react';

import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import type { CatalogSatellite, LatestProduct, SeriesFrame } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Modal } from '../../components/Modal';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { ComparePreview } from './ComparePreview';
import { layoutColumns, type LineRef, lineKey, lineOfProduct, sheetColumns } from './compositionRequest';
import { JobActions, JobPanel, serverFieldsOf, StartFailed } from './JobPanel';
import { channelLabel, kindNameOf } from './lineNames';
import { mp4Help } from './mp4Help';
import { type AnimationCompositionServices, useAnimationComposition } from './useAnimationExport';
import {
  type Blocker,
  type CompareDerived,
  type CompareForm,
  type CompareKind,
  COMPARE_KINDS,
  type LineMatching,
  type PinnedProducts,
  type Rendition,
  useCompareForm,
} from './useCompareForm';

/** What the dialog needs from the application. */
export interface CompareServices extends AnimationCompositionServices {
  readonly api: AnimationCompositionServices['api'] &
    Pick<ApiClient, 'getProductSeries'> &
    Partial<Pick<ApiClient, 'getLatestProducts' | 'getCatalog'>>;
}

export interface CompareDialogProps {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly services: CompareServices;
  readonly satellite: string;
  /** The line that is animated, and always the first one of the comparison. */
  readonly first: LineRef;
  /** The range shown; `to` is excluded. */
  readonly from: Date;
  readonly to: Date;
  /** The frames of the first line in the range, oldest first, when the screen has them; absent: the dialog reads them. */
  readonly firstFrames?: readonly SeriesFrame[] | undefined;
  /** The product lines of the satellite, when the screen has them (the latest images); absent: the dialog reads them. */
  readonly items?: readonly LatestProduct[] | undefined;
  /** The catalog of the satellite, for the names of the lines; absent: the dialog reads the catalog when it can. */
  readonly catalog?: CatalogSatellite | null | undefined;
  /** The speed of the player, the default of an animation. */
  readonly fps: number;
  /** The pause of the player on the last frame, the default of the panels. */
  readonly dwellMs: number;
  /** The player leaves incomplete frames out; a composition does not, and says so. */
  readonly skipsIncomplete?: boolean | undefined;
  /** The line the person most likely wants beside the first. */
  readonly second?: LineRef | undefined;
  /** Products the caller chose, for the contact sheet. */
  readonly pinned?: PinnedProducts | undefined;
}

/** The members of an `image.invalid_export` answer that the form shows next to their control. */
const FORM_FIELDS = ['layout', 'format', 'maxSide', 'fps', 'dwellLastMs', 'holdMs', 'transitionMs', 'transition.style'] as const;
const GROUP_FIELDS = ['lines', 'productIds', 'labels'] as const;

function problemOf(fields: Readonly<Record<string, string>>, ...names: readonly string[]): string | undefined {
  const found = Object.entries(fields).find(([field]) => names.some((name) => field === name || field.startsWith(`${name}[`) || field.startsWith(`${name}.`)));
  return found?.[1];
}

/**
 * Comparison animations and contact sheets of the Image Animation module (task 250): the line being
 * animated beside other product lines of the same satellite, as panels in a layout, as a transition from
 * one line to the other, or as a still contact sheet of the renditions of one scan. The server makes the
 * picture and keeps it with the station's images; this dialog sends the choice, follows the job (the same
 * job as an export) and, at the end, links the download and the viewer. Before it starts it shows how the
 * frames of the other lines match the scans of the first one, and a still preview built from the previews.
 */
export function CompareDialog(props: CompareDialogProps) {
  const { open, onClose, services, satellite, first, from, to, firstFrames, fps, dwellMs } = props;
  const i18n = useI18n();
  const { t } = i18n;
  const formId = useId();
  const { getAnimationCapabilities, getProductSeries } = services.api;
  const { getLatestProducts, getCatalog } = services.api;

  // The capabilities are read each time the dialog opens: the program of the MP4 may have been set since.
  const loadCapabilities = useCallback(
    (signal: AbortSignal) => (open ? getAnimationCapabilities({ signal }) : Promise.resolve(null)),
    [open, getAnimationCapabilities],
  );
  const capabilities = useRequest(loadCapabilities);
  const loadItems = useCallback(
    (signal: AbortSignal) =>
      open && props.items === undefined && getLatestProducts !== undefined
        ? getLatestProducts(satellite, { signal })
        : Promise.resolve(null),
    [open, props.items, getLatestProducts, satellite],
  );
  const itemsRequest = useRequest(loadItems);
  const loadCatalog = useCallback(
    (signal: AbortSignal) =>
      open && props.catalog === undefined && getCatalog !== undefined
        ? getCatalog({ signal }).catch(() => null)
        : Promise.resolve(null),
    [open, props.catalog, getCatalog],
  );
  const catalogRequest = useRequest(loadCatalog).data;
  const items = props.items ?? itemsRequest.data?.items ?? null;
  const catalog =
    props.catalog !== undefined
      ? props.catalog
      : (catalogRequest?.satellites.find((entry) => entry.id.toLowerCase() === satellite.toLowerCase()) ?? null);

  const run = useAnimationComposition(services);
  const { job, starting, startError, cancelling, problem } = run;
  const form = useCompareForm({
    api: { getProductSeries },
    enabled: open,
    satellite,
    first,
    from,
    to,
    firstFrames: firstFrames ?? null,
    fps,
    dwellMs,
    items,
    second: props.second ?? null,
    pinned: props.pinned ?? null,
    caps: capabilities.data,
  });
  const { derived } = form;

  // Focus follows the content: the form is replaced by the job and the job by the form again.
  const bodyRef = useRef<HTMLDivElement>(null);
  const jobId = job?.id ?? null;
  useEffect(() => {
    bodyRef.current?.focus({ preventScroll: true });
  }, [jobId, startError, run.problem]);

  let content: ReactNode;
  let footer: ReactNode;
  if (open && job !== null) {
    content = <JobPanel job={job} cancelling={cancelling} scope="compare" />;
    footer = <JobActions job={job} cancelling={cancelling} onClose={onClose} onCancel={run.cancel} onReset={run.reset} />;
  } else if (derived === null || items === null) {
    if (capabilities.status === 'error') {
      content = <ErrorBlock error={capabilities.error} onRetry={capabilities.reload} />;
    } else if (itemsRequest.status === 'error') {
      content = <ErrorBlock error={itemsRequest.error} onRetry={itemsRequest.reload} />;
    } else {
      content = <LoadingIndicator />;
    }
    footer = <Button onClick={onClose}>{t('imageAnimation.export.close')}</Button>;
  } else {
    const serverFields = serverFieldsOf(startError);
    content = (
      <>
        <p>{t('imageAnimation.compare.intro')}</p>
        <StartFailed
          error={startError}
          shown={(field) =>
            FORM_FIELDS.some((known) => known === field) ||
            GROUP_FIELDS.some((group) => field === group || field.startsWith(`${group}[`) || field.startsWith(`${group}.`))
          }
          title={t('imageAnimation.compare.startFailed')}
        />
        {problem !== null && <ProblemNotice problem={problem} />}
        <CompareFields
          id={formId}
          form={form}
          derived={derived}
          catalog={catalog}
          first={first}
          from={from}
          to={to}
          busy={starting}
          serverFields={serverFields}
          skipsIncomplete={props.skipsIncomplete === true}
          items={items}
          onStart={() => {
            if (derived.request !== null) run.start(derived.request);
          }}
        />
      </>
    );
    footer = (
      <>
        <Button onClick={onClose}>{t('imageAnimation.export.close')}</Button>
        <Button
          variant="primary"
          type="submit"
          form={formId}
          disabled={starting || derived.request === null}
        >
          <Icon icon={derived.kind === 'contactSheet' ? ImageIcon : Film} />
          {starting
            ? t('imageAnimation.export.starting')
            : derived.kind === 'contactSheet'
              ? t('imageAnimation.compare.startSheet')
              : t('imageAnimation.compare.startAnimation')}
        </Button>
      </>
    );
  }

  return (
    <Modal open={open} title={t('imageAnimation.compare.title')} closeLabel={t('imageAnimation.export.close')} onClose={onClose} footer={footer} size="large">
      <div className="export-body compare-body" tabIndex={-1} ref={bodyRef}>
        {content}
      </div>
    </Modal>
  );
}

/** A problem with following or stopping the job. */
function ProblemNotice({ problem }: { readonly problem: unknown }) {
  const i18n = useI18n();
  return (
    <Alert tone="attention">
      <p>{presentApiError(problem, i18n).message}</p>
    </Alert>
  );
}

interface FieldsProps {
  readonly id: string;
  readonly form: CompareForm;
  readonly derived: CompareDerived;
  readonly catalog: CatalogSatellite | null;
  readonly first: LineRef;
  readonly from: Date;
  readonly to: Date;
  readonly busy: boolean;
  readonly serverFields: Readonly<Record<string, string>>;
  readonly skipsIncomplete: boolean;
  readonly items: readonly LatestProduct[];
  readonly onStart: () => void;
}

/** The name of a product line: its kind, channel and region, with the names the catalog gives them. */
function useLineName(catalog: CatalogSatellite | null): (line: LineRef) => string {
  const { t, language } = useI18n();
  return useCallback(
    (line: LineRef) => {
      const parts = [kindNameOf(line.kind, catalog, language, t)];
      if (line.channel !== null && line.channel !== '') {
        parts.push(channelLabel(line.channel, catalog, language, '', (value) => t('imageAnimation.channelName', { channel: value })));
      }
      if (line.region !== null && line.region !== '') parts.push(line.region);
      return parts.join(' · ');
    },
    [catalog, language, t],
  );
}

/** The ratio of the pictures of the line, when the latest images say it. */
function ratioOf(items: readonly LatestProduct[], line: LineRef): number | null {
  const key = lineKey(line);
  for (const item of items) {
    if (item.width === null || item.height === null || item.height <= 0 || lineKey(lineOfProduct(item)) !== key) continue;
    return item.width / item.height;
  }
  return null;
}

function CompareFields({ id, form, derived, catalog, first, from, to, busy, serverFields, skipsIncomplete, items, onStart }: FieldsProps) {
  const { t, formatNumber, formatDateTime } = useI18n();
  const name = useLineName(catalog);
  const kindName = useId();
  const { caps, kind } = derived;
  const tolerance = caps.composition.toleranceSeconds;
  const utc = (value: string | Date) => formatDateTime(typeof value === 'string' ? new Date(value) : value, 'utc');
  const mp4Available = caps.mp4.state === 'available';
  const limits = caps.limits;
  const composition = caps.composition;
  const seconds = (ms: number) => formatNumber(ms / 1000);
  const loading = derived.blockers.some((blocker) => blocker.code === 'loading');
  const labelsProblem = problemOf(serverFields, ...GROUP_FIELDS);

  const submit = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    if (!busy) onStart();
  };

  const kindText: Record<CompareKind, { title: string; help: string }> = {
    panels: { title: t('imageAnimation.compare.kinds.panels'), help: t('imageAnimation.compare.kinds.panelsHelp') },
    transition: { title: t('imageAnimation.compare.kinds.transition'), help: t('imageAnimation.compare.kinds.transitionHelp') },
    contactSheet: { title: t('imageAnimation.compare.kinds.contactSheet'), help: t('imageAnimation.compare.kinds.contactSheetHelp') },
  };

  return (
    <form id={id} className="export-form compare-form" onSubmit={submit} noValidate>
      <fieldset className="export-settings" disabled={busy}>
        <div className="compare-first">
          <p className="compare-first-title">{t('imageAnimation.compare.firstLine', { name: name(first) })}</p>
          <p className="compare-note">
            {t('imageAnimation.compare.range', { from: utc(from), to: utc(to) })}{' '}
            {loading ? t('imageAnimation.compare.readingFrames') : t('imageAnimation.compare.firstFrames', { count: derived.frames.length })}
          </p>
          {skipsIncomplete && <p className="compare-note">{t('imageAnimation.compare.incompleteUsed')}</p>}
        </div>

        <fieldset className="kind-list compare-kinds">
          <legend>{t('imageAnimation.compare.kind')}</legend>
          {COMPARE_KINDS.map((option) => {
            const tooFar = option === 'contactSheet' && derived.sheetTooFar;
            return (
              <label key={option} className="kind-option">
                <input
                  type="radio"
                  name={kindName}
                  value={option}
                  checked={kind === option}
                  disabled={tooFar}
                  aria-describedby={tooFar ? `${id}-too-far` : undefined}
                  onChange={() => {
                    form.setKind(option);
                  }}
                />
                <span>
                  <strong>{kindText[option].title}</strong>
                  <span className="kind-help">{tooFar ? t('imageAnimation.compare.sheetTooFar', { seconds: tolerance }) : kindText[option].help}</span>
                </span>
              </label>
            );
          })}
          {derived.sheetTooFar && (
            <p id={`${id}-too-far`} className="compare-note" role="note">
              {t('imageAnimation.compare.sheetTooFar', { seconds: tolerance })}
            </p>
          )}
        </fieldset>

        {derived.others.length === 0 && (
          <Alert tone="attention">
            <p>{t('imageAnimation.compare.noOtherLine')}</p>
          </Alert>
        )}

        {kind === 'panels' && (
          <Field label={t('imageAnimation.compare.layout')} help={t('imageAnimation.compare.layoutHelp', { count: derived.capacity })} error={serverFields['layout']}>
            {(control) => (
              <Select
                {...control}
                value={derived.layout}
                onChange={(event) => {
                  form.setLayout(event.target.value);
                }}
              >
                {composition.layouts.map((layout) => (
                  <option key={layout.id} value={layout.id}>
                    {t(`imageAnimation.compare.layouts.${layout.id === 'grid2x2' || layout.id === 'grid3x3' ? layout.id : 'side'}`, { count: layout.panels })}
                  </option>
                ))}
              </Select>
            )}
          </Field>
        )}

        {kind === 'panels' && (
          <LinesField
            title={t('imageAnimation.compare.lines')}
            help={t('imageAnimation.compare.linesHelp', { count: derived.capacity - 1 })}
            error={labelsProblem}
            form={form}
            derived={derived}
            first={first}
            name={name}
            limit={derived.capacity - 1}
            mode="panels"
          />
        )}

        {kind === 'transition' && (
          <>
            <Field label={t('imageAnimation.compare.second')} help={t('imageAnimation.compare.secondHelp')} error={labelsProblem}>
              {(control) => (
                <Select
                  {...control}
                  value={derived.second === null ? '' : lineKey(derived.second)}
                  disabled={derived.others.length === 0}
                  onChange={(event) => {
                    const chosen = derived.others.find((line) => lineKey(line) === event.target.value);
                    if (chosen !== undefined) form.setSecond(chosen);
                  }}
                >
                  {derived.others.map((line) => (
                    <option key={lineKey(line)} value={lineKey(line)}>
                      {name(line)}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            <div className="compare-labels">
              <LabelField line={first} form={form} derived={derived} name={name} />
              {derived.second !== null && (
                <>
                  <LabelField line={derived.second} form={form} derived={derived} name={name} />
                  <Matching entry={derived.matchingOf(derived.second)} tolerance={tolerance} onRetry={form.reload} />
                </>
              )}
            </div>
          </>
        )}

        {kind === 'contactSheet' && (
          <>
            <ScanField form={form} derived={derived} label={t('imageAnimation.compare.scan')} help={t('imageAnimation.compare.scanSheetHelp')} utc={utc} />
            <LinesField
              title={t('imageAnimation.compare.pictures')}
              help={t('imageAnimation.compare.picturesHelp', { max: composition.maxPanels })}
              error={labelsProblem}
              form={form}
              derived={derived}
              first={first}
              name={name}
              limit={composition.maxPanels - 1}
              mode="sheet"
              utc={utc}
              tolerance={tolerance}
            />
          </>
        )}

        <div className="form-grid">
          {kind !== 'contactSheet' ? (
            <Field label={t('imageAnimation.export.format')} help={mp4Help(t, caps.mp4)} error={serverFields['format']} wide>
              {(control) => (
                <Select
                  {...control}
                  value={derived.format}
                  onChange={(event) => {
                    form.setFormat(event.target.value === 'mp4' ? 'mp4' : 'gif');
                  }}
                >
                  <option value="gif" disabled={!caps.gif}>
                    {t('imageAnimation.export.formats.gif')}
                  </option>
                  <option value="mp4" disabled={!mp4Available}>
                    {t('imageAnimation.export.formats.mp4')}
                  </option>
                </Select>
              )}
            </Field>
          ) : (
            <Field label={t('imageAnimation.export.format')} help={t('imageAnimation.compare.sheetFormatHelp')} error={serverFields['format']} wide>
              {(control) => (
                <Select
                  {...control}
                  value={derived.sheetFormat}
                  onChange={(event) => {
                    form.setSheetFormat(event.target.value === 'jpeg' ? 'jpeg' : 'png');
                  }}
                >
                  {composition.sheetFormats.map((format) => (
                    <option key={format} value={format}>
                      {format === 'jpeg' ? t('imageAnimation.export.formats.jpeg') : t('imageAnimation.export.formats.png')}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
          )}
          <Field
            label={t('imageAnimation.export.size')}
            help={t('imageAnimation.export.sizeHelp', { min: formatNumber(composition.maxSide.min), max: formatNumber(composition.maxSide.max) })}
            error={
              derived.parsed.maxSide === null
                ? t('imageAnimation.export.sizeInvalid', { min: formatNumber(composition.maxSide.min), max: formatNumber(composition.maxSide.max) })
                : serverFields['maxSide']
            }
          >
            {(control) => (
              <Input
                {...control}
                type="number"
                inputMode="numeric"
                min={composition.maxSide.min}
                max={composition.maxSide.max}
                step={1}
                value={derived.side}
                onChange={(event) => {
                  form.setSide(event.target.value);
                }}
              />
            )}
          </Field>
          {kind !== 'contactSheet' && (
            <Field
              label={t('imageAnimation.export.speed')}
              help={t('imageAnimation.export.speedHelp', { min: formatNumber(limits.fps.min), max: formatNumber(limits.fps.max) })}
              error={
                derived.parsed.fps === null
                  ? t('imageAnimation.export.speedInvalid', { min: formatNumber(limits.fps.min), max: formatNumber(limits.fps.max) })
                  : serverFields['fps']
              }
            >
              {(control) => (
                <Input
                  {...control}
                  type="number"
                  inputMode="numeric"
                  min={limits.fps.min}
                  max={limits.fps.max}
                  step={1}
                  value={derived.speed}
                  onChange={(event) => {
                    form.setSpeed(event.target.value);
                  }}
                />
              )}
            </Field>
          )}
          {kind === 'panels' && (
            <Field
              label={t('imageAnimation.export.pause')}
              help={t('imageAnimation.export.pauseHelp', { min: seconds(limits.dwellLastMs.min), max: seconds(limits.dwellLastMs.max) })}
              error={
                derived.parsed.dwellLastMs === null
                  ? t('imageAnimation.export.pauseInvalid', { min: seconds(limits.dwellLastMs.min), max: seconds(limits.dwellLastMs.max) })
                  : serverFields['dwellLastMs']
              }
            >
              {(control) => (
                <Input
                  {...control}
                  type="number"
                  inputMode="decimal"
                  min={limits.dwellLastMs.min / 1000}
                  max={limits.dwellLastMs.max / 1000}
                  step={0.1}
                  value={derived.pause}
                  onChange={(event) => {
                    form.setPause(event.target.value);
                  }}
                />
              )}
            </Field>
          )}
          {kind === 'transition' && (
            <>
              <Field label={t('imageAnimation.compare.style')} error={serverFields['transition.style']}>
                {(control) => (
                  <Select
                    {...control}
                    value={derived.style}
                    onChange={(event) => {
                      form.setStyle(event.target.value);
                    }}
                  >
                    {composition.transitionStyles.map((style) => (
                      <option key={style} value={style}>
                        {style === 'wipe' ? t('imageAnimation.compare.styles.wipe') : t('imageAnimation.compare.styles.crossfade')}
                      </option>
                    ))}
                  </Select>
                )}
              </Field>
              <Field
                label={t('imageAnimation.compare.hold')}
                help={t('imageAnimation.compare.holdHelp', { min: seconds(composition.holdMs.min), max: seconds(composition.holdMs.max) })}
                error={
                  derived.parsed.holdMs === null
                    ? t('imageAnimation.export.pauseInvalid', { min: seconds(composition.holdMs.min), max: seconds(composition.holdMs.max) })
                    : serverFields['holdMs']
                }
              >
                {(control) => (
                  <Input
                    {...control}
                    type="number"
                    inputMode="decimal"
                    min={composition.holdMs.min / 1000}
                    max={composition.holdMs.max / 1000}
                    step={0.1}
                    value={derived.hold}
                    onChange={(event) => {
                      form.setHold(event.target.value);
                    }}
                  />
                )}
              </Field>
              <Field
                label={t('imageAnimation.compare.change')}
                help={t('imageAnimation.compare.changeHelp', { min: seconds(composition.transitionMs.min), max: seconds(composition.transitionMs.max) })}
                error={
                  derived.parsed.transitionMs === null
                    ? t('imageAnimation.export.pauseInvalid', { min: seconds(composition.transitionMs.min), max: seconds(composition.transitionMs.max) })
                    : serverFields['transitionMs']
                }
              >
                {(control) => (
                  <Input
                    {...control}
                    type="number"
                    inputMode="decimal"
                    min={composition.transitionMs.min / 1000}
                    max={composition.transitionMs.max / 1000}
                    step={0.1}
                    value={derived.change}
                    onChange={(event) => {
                      form.setChange(event.target.value);
                    }}
                  />
                )}
              </Field>
            </>
          )}
        </div>
        {kind === 'transition' && derived.transitionFrames !== null && (
          <p className="compare-note" data-frames={derived.transitionFrames}>
            {t('imageAnimation.compare.transitionFrames', { frames: derived.transitionFrames, max: composition.maxOutputFrames })}
          </p>
        )}
        {serverFields['frames'] !== undefined && <p className="compare-note">{serverFields['frames']}</p>}
      </fieldset>

      <Blockers blockers={derived.blockers} />

      {kind !== 'contactSheet' && derived.frames.length > 0 && (
        <ScanField form={form} derived={derived} label={t('imageAnimation.compare.previewScan')} help={undefined} utc={utc} />
      )}
      <ComparePreview
        kind={kind}
        pictures={derived.pictures}
        columns={kind === 'panels' ? layoutColumns(derived.layout) : kind === 'contactSheet' ? sheetColumns(derived.pictures.length) : 1}
        style={derived.style}
        name={name}
        scanTime={derived.scan === null ? null : utc(derived.scan.time)}
        toleranceSeconds={tolerance}
        ratio={ratioOf(items, first)}
      />
    </form>
  );
}

function Blockers({ blockers }: { readonly blockers: readonly Blocker[] }) {
  const { t, formatNumber } = useI18n();
  const waiting = blockers.filter((blocker) => blocker.code === 'loading' || blocker.code === 'sheetLoading');
  const refusals = blockers.filter((blocker) => blocker.code !== 'loading' && blocker.code !== 'sheetLoading' && blocker.code !== 'invalid' && blocker.code !== 'noOtherLine');
  if (waiting.length === 0 && refusals.length === 0) return null;
  const text = (blocker: Blocker): string => {
    const count = formatNumber(blocker.count ?? 0);
    const max = formatNumber(blocker.max ?? 0);
    switch (blocker.code) {
      case 'tooFewFrames':
        return t('imageAnimation.export.tooFew', { count: blocker.count ?? 0 });
      case 'layoutCount':
        return t('imageAnimation.compare.blockers.layoutCount', { count: blocker.count ?? 0, max });
      case 'noMatch':
        return t('imageAnimation.compare.blockers.noMatch');
      case 'tooManyFrames':
        return t('imageAnimation.compare.blockers.tooManyFrames', { count, max });
      case 'sheetCount':
        return t('imageAnimation.compare.blockers.sheetCount');
      case 'noScan':
        return t('imageAnimation.compare.blockers.noScan');
      case 'label':
        return t('imageAnimation.compare.blockers.label');
      case 'noFormat':
        return t('imageAnimation.export.noFormat');
      default:
        return '';
    }
  };
  return (
    <div className="compare-blockers">
      {waiting.length > 0 && (
        <p className="compare-note" role="status">
          {t('imageAnimation.compare.readingFrames')}
        </p>
      )}
      {refusals.length > 0 && (
        <Alert tone="attention">
          <ul>
            {refusals.map((blocker) => (
              <li key={blocker.code}>{text(blocker)}</li>
            ))}
          </ul>
        </Alert>
      )}
    </div>
  );
}

interface LabelFieldProps {
  readonly line: LineRef;
  readonly form: CompareForm;
  readonly derived: CompareDerived;
  readonly name: (line: LineRef) => string;
}

/** The optional text shown on the panel of a line; at most 64 bytes. */
function LabelField({ line, form, derived, name }: LabelFieldProps) {
  const { t } = useI18n();
  const key = lineKey(line);
  const tooLong = derived.labelTooLong(line);
  return (
    <Field label={t('imageAnimation.compare.labelOf', { name: name(line) })} error={tooLong ? t('imageAnimation.compare.labelTooLong') : undefined}>
      {(control) => (
        <Input
          {...control}
          type="text"
          autoComplete="off"
          value={derived.labels[key] ?? ''}
          onChange={(event) => {
            form.setLabel(line, event.target.value);
          }}
        />
      )}
    </Field>
  );
}

interface LinesFieldProps {
  readonly title: string;
  readonly help: string;
  readonly error: string | undefined;
  readonly form: CompareForm;
  readonly derived: CompareDerived;
  readonly first: LineRef;
  readonly name: (line: LineRef) => string;
  /** How many lines beside the first fit. */
  readonly limit: number;
  readonly mode: 'panels' | 'sheet';
  readonly utc?: ((value: string | Date) => string) | undefined;
  readonly tolerance?: number | undefined;
}

/** The lines of the panels or of the contact sheet: the first line, fixed, and a checkbox for each other line of the satellite. */
function LinesField({ title, help, error, form, derived, first, name, limit, mode, utc, tolerance }: LinesFieldProps) {
  const { t } = useI18n();
  const chosen = derived.extras;
  const full = mode === 'panels' ? chosen.length >= limit : derived.pictures.length >= limit + 1;
  return (
    <Field label={title} help={help} error={error} group wide>
      {() => (
        <ul className="compare-lines">
          <li className="compare-line">
            <p className="compare-line-name">
              <span className="compare-order" aria-hidden="true">
                1
              </span>
              {name(first)}
              <span className="compare-line-help">{mode === 'sheet' ? t('imageAnimation.compare.firstOfSheet') : t('imageAnimation.compare.firstOfPanels')}</span>
            </p>
            <LabelField line={first} form={form} derived={derived} name={name} />
          </li>
          {derived.others.map((line) => {
            const checked = chosen.some((candidate) => lineKey(candidate) === lineKey(line));
            const rendition: Rendition | null = mode === 'sheet' ? derived.renditionOf(line) : null;
            const unavailable = rendition !== null && rendition.status !== 'ready' && rendition.status !== 'loading';
            const lacking = rendition !== null && (rendition.status === 'none' || rendition.status === 'error');
            const on = checked && !lacking;
            return (
              <li key={lineKey(line)} className="compare-line" data-chosen={on ? 'true' : undefined}>
                <label className="kind-option">
                  <input
                    type="checkbox"
                    checked={on}
                    disabled={lacking || (!on && full) || unavailable}
                    onChange={(event) => {
                      form.setExtra(line, event.target.checked);
                    }}
                  />
                  <span>
                    {name(line)}
                    {rendition !== null && utc !== undefined && tolerance !== undefined && (
                      <span className="kind-help">{renditionText(t, rendition, utc, tolerance)}</span>
                    )}
                  </span>
                </label>
                {rendition !== null && rendition.status === 'error' && (
                  <Button
                    size="small"
                    onClick={() => {
                      form.reload(line);
                    }}
                  >
                    {t('viewer.retry')}
                  </Button>
                )}
                {on && <LabelField line={line} form={form} derived={derived} name={name} />}
                {mode === 'panels' && on && <Matching entry={derived.matchingOf(line)} tolerance={derived.caps.composition.toleranceSeconds} onRetry={form.reload} />}
              </li>
            );
          })}
        </ul>
      )}
    </Field>
  );
}

function renditionText(
  t: ReturnType<typeof useI18n>['t'],
  rendition: Rendition,
  utc: (value: string | Date) => string,
  tolerance: number,
): string {
  switch (rendition.status) {
    case 'loading':
      return t('imageAnimation.compare.readingFrames');
    case 'error':
      return t('imageAnimation.compare.linesFailed');
    case 'none':
      return t('imageAnimation.compare.noRendition', { seconds: tolerance });
    case 'ready':
      return t('imageAnimation.compare.rendition', { time: utc(rendition.time), seconds: rendition.distanceSeconds });
  }
}

/** How many scans of the first line have a frame of this line, and how many are gaps. */
function Matching({ entry, tolerance, onRetry }: { readonly entry: LineMatching; readonly tolerance: number; readonly onRetry: (line: LineRef) => void }) {
  const { t, formatNumber } = useI18n();
  const { state, match } = entry;
  if (state === null || state.status === 'loading') {
    return <p className="compare-match compare-note">{t('imageAnimation.compare.readingFrames')}</p>;
  }
  if (state.status === 'error' || match === null) {
    return (
      <p className="compare-match compare-note">
        {t('imageAnimation.compare.linesFailed')}{' '}
        <Button
          size="small"
          onClick={() => {
            onRetry(entry.line);
          }}
        >
          {t('viewer.retry')}
        </Button>
      </p>
    );
  }
  return (
    <p className="compare-match compare-note" data-matched={match.matched} data-gaps={match.gaps}>
      {t('imageAnimation.compare.matched', { matched: formatNumber(match.matched), total: formatNumber(match.total), count: match.gaps })}{' '}
      {t('imageAnimation.compare.matchedRule', { seconds: tolerance })}
      {entry.truncated && ` ${t('imageAnimation.compare.truncated')}`}
    </p>
  );
}

interface ScanFieldProps {
  readonly form: CompareForm;
  readonly derived: CompareDerived;
  readonly label: string;
  readonly help: string | undefined;
  readonly utc: (value: string | Date) => string;
}

/** The scan of the first line the preview, or the contact sheet, is of. */
function ScanField({ form, derived, label, help, utc }: ScanFieldProps) {
  const { t } = useI18n();
  if (derived.frames.length === 0) return null;
  return (
    <Field label={label} help={help}>
      {(control) => (
        <Select
          {...control}
          value={derived.scan?.id ?? ''}
          onChange={(event) => {
            form.setScan(event.target.value);
          }}
        >
          {[...derived.frames].reverse().map((frame) => (
            <option key={frame.id} value={frame.id}>
              {utc(frame.time)}
              {frame.status === 'complete' ? '' : ` (${t(`gallery.status.${frame.status}`)})`}
            </option>
          ))}
        </Select>
      )}
    </Field>
  );
}
