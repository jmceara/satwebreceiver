// SPDX-License-Identifier: GPL-3.0-or-later

import { Film, RotateCw, Satellite as SatelliteIcon, SquareDashed } from 'lucide-react';
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { useSearchParams } from 'react-router';

import { api, socket } from '../../api';
import type {
  AnimationExportSeries,
  CatalogSatellite,
  LatestProduct,
  ProductCatalog,
  ProductSeries,
} from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Meter } from '../../components/Meter';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { ImageMeaning, meaningOfRule } from '../../shared/imageMeaning';
import { AnimationPlayer } from './AnimationPlayer';
import { CompareDialog } from './CompareDialog';
import type { LineRef } from './compositionRequest';
import { ExportDialog } from './ExportDialog';
import { exportSeriesOf } from './exportRequest';
import { channelLabel, kindNameOf } from './lineNames';
import { DEFAULT_DWELL_MS, isIncompleteStatus, usePlayback } from './playback';
import { PlayerControls } from './PlayerControls';
import { RangePicker, type RangeChoice } from './RangePicker';
import {
  type AnimationParams,
  channelsOf,
  kindsOf,
  MAX_FPS,
  MIN_FPS,
  parseParams,
  type PlaybackMode,
  regionsOf,
  resolveRange,
  resolveSelection,
  toSearchParams,
  splitKind,
} from './series';
import { Timeline } from './Timeline';
import { type AnimationServices, useFramePreloader, useSeries } from './useSeries';

const APPLICATION_SERVICES: AnimationServices = { api, socket };

/** Whether the person asked the system for less motion: then the animation waits for the play button. */
function prefersReducedMotion(): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/** Whether a key press belongs to a field (a text box, a list or the timeline), which keeps it. */
function isFieldTarget(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    (['INPUT', 'SELECT', 'TEXTAREA'].includes(target.tagName) || target.isContentEditable)
  );
}

/** What the comparison of the line shown with the other lines of its satellite needs of the page (task 250). */
interface CompareContext {
  readonly satellite: string;
  /** The line shown. */
  readonly first: LineRef;
  /** The product lines of the satellite: the latest images. */
  readonly items: readonly LatestProduct[];
  readonly catalog: CatalogSatellite | null;
}

interface PlayerViewProps {
  readonly series: ProductSeries;
  /** The series as the export names it. */
  readonly exportSeries: AnimationExportSeries;
  readonly compare: CompareContext;
  readonly params: AnimationParams;
  readonly services: AnimationServices;
  readonly onFps: (fps: number) => void;
  readonly onMode: (mode: PlaybackMode) => void;
}

/**
 * The player of one series: preloads the previews, plays them (from the first frame once they are
 * all loaded, or when asked), and answers the keyboard and the touch gestures. It is made again for
 * every new series (a `key`), so nothing of the previous one is kept.
 */
function PlayerView({ series, exportSeries, compare, params, services, onFps, onMode }: PlayerViewProps) {
  const { t, formatNumber } = useI18n();
  const { frames, gaps } = series;
  const preload = useFramePreloader(frames, services);
  const [dwellMs, setDwellMs] = useState(DEFAULT_DWELL_MS);
  const [skipIncomplete, setSkipIncomplete] = useState(false);
  const [exporting, setExporting] = useState(false);
  // The range of the comparison is the one shown when it was opened: a range that ends now must not move while the dialog reads frames.
  const [comparing, setComparing] = useState(false);
  const [compareRange, setCompareRange] = useState(() => ({ from: new Date(exportSeries.from), to: new Date(exportSeries.to) }));
  // The frames the export takes are the ones the player shows: without the incomplete ones when they are skipped.
  const exportFrames = useMemo(
    () => (skipIncomplete ? frames.filter((candidate) => !isIncompleteStatus(candidate.status)) : frames),
    [frames, skipIncomplete],
  );
  const exportServices = useMemo(
    () => ({ api: services.api, socket: services.socket, pollMs: services.exportPollMs }),
    [services.api, services.socket, services.exportPollMs],
  );
  const { stateOf, bitmapOf, progress } = preload;
  const usable = useCallback(
    (position: number) => {
      const frame = frames[position];
      if (frame === undefined || stateOf(frame.id) === 'missing') return false;
      return !(skipIncomplete && isIncompleteStatus(frame.status));
    },
    [frames, stateOf, skipIncomplete],
  );
  const playback = usePlayback({ count: frames.length, fps: params.fps, dwellMs, mode: params.mode, usable });
  const { toggle, step, seek, restart, touched } = playback;
  const { fps } = params;

  // Once every preview is loaded (or given up) the animation starts from the first frame, unless the
  // person already took control or asked for less motion.
  const settled = progress.total > 0 && progress.loaded + progress.missing >= progress.total;
  const started = useRef(false);
  useEffect(() => {
    if (!settled || started.current) return;
    started.current = true;
    if (!touched && !prefersReducedMotion()) restart();
  }, [settled, touched, restart]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // The keys belong to the export and comparison dialogs while one is open.
      if (exporting || comparing || event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey || isFieldTarget(event.target)) return;
      const onControl = event.target instanceof HTMLElement && ['BUTTON', 'A'].includes(event.target.tagName);
      switch (event.key) {
        case ' ':
          // A focused button keeps the space bar: it presses it.
          if (onControl) return;
          toggle();
          break;
        case 'ArrowLeft':
          step(-1);
          break;
        case 'ArrowRight':
          step(1);
          break;
        case 'Home':
          seek(0);
          break;
        case 'End':
          seek(frames.length - 1);
          break;
        case '+':
        case '=':
          onFps(Math.min(MAX_FPS, fps + 1));
          break;
        case '-':
          onFps(Math.max(MIN_FPS, fps - 1));
          break;
        default:
          return;
      }
      event.preventDefault();
    };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
    };
  }, [toggle, step, seek, onFps, fps, frames.length, exporting, comparing]);

  const frame = frames[playback.index];
  if (frame === undefined) return null;
  const done = progress.loaded + progress.missing;
  return (
    <>
      <Card>
        <CardBody>
          <AnimationPlayer
            frame={frame}
            position={playback.index + 1}
            count={frames.length}
            bitmap={bitmapOf(frame.id)}
            state={stateOf(frame.id)}
            onToggle={toggle}
            onStep={step}
          />
          <ImageMeaning meaning={meaningOfRule(splitKind(compare.first.kind).rule)} />
        </CardBody>
      </Card>
      {settled ? (
        <p className="animation-loaded" role="status">
          {progress.missing > 0
            ? t('imageAnimation.loadedWithMissing', {
                loaded: formatNumber(progress.loaded),
                total: formatNumber(progress.total),
                missing: formatNumber(progress.missing),
              })
            : t('imageAnimation.loaded', { loaded: formatNumber(progress.loaded), total: formatNumber(progress.total) })}
        </p>
      ) : (
        <Meter
          label={t('imageAnimation.loading')}
          value={progress.total === 0 ? 0 : (done / progress.total) * 100}
          max={100}
          unit="%"
          detail={t('imageAnimation.loadedCount', { loaded: formatNumber(progress.loaded), total: formatNumber(progress.total) })}
        />
      )}
      <Timeline frames={frames} gaps={gaps} index={playback.index} stateOf={stateOf} onSeek={seek} />
      <PlayerControls
        playing={playback.playing}
        index={playback.index}
        count={frames.length}
        fps={params.fps}
        mode={params.mode}
        dwellMs={dwellMs}
        skipIncomplete={skipIncomplete}
        onToggle={toggle}
        onStep={step}
        onSeek={seek}
        onFps={onFps}
        onMode={onMode}
        onDwell={setDwellMs}
        onSkipIncomplete={setSkipIncomplete}
        onExport={() => {
          setExporting(true);
        }}
        onCompare={() => {
          setCompareRange({ from: new Date(exportSeries.from), to: new Date(exportSeries.to) });
          setComparing(true);
        }}
      />
      <ExportDialog
        open={exporting}
        onClose={() => {
          setExporting(false);
        }}
        services={exportServices}
        series={exportSeries}
        frames={exportFrames}
        fps={params.fps}
        dwellMs={dwellMs}
      />
      <CompareDialog
        open={comparing}
        onClose={() => {
          setComparing(false);
        }}
        services={exportServices}
        satellite={compare.satellite}
        first={compare.first}
        from={compareRange.from}
        to={compareRange.to}
        firstFrames={frames}
        items={compare.items}
        catalog={compare.catalog}
        fps={fps}
        dwellMs={dwellMs}
        skipsIncomplete={skipIncomplete}
      />
    </>
  );
}

/**
 * Image Animation: the images of one product (satellite, product kind, channel and region) played as
 * a loop, by default the current day. The product, the range and the playback options are in the
 * address (`?satellite=…&productType=…&channel=…&region=…&range=today-utc&fps=6&mode=loop`), so a reload
 * or a copied address restores the same animation. Frames come from the previews only; gaps and
 * incomplete frames are shown on the timeline, never filled in.
 */
export function ImageAnimationPage({ services = APPLICATION_SERVICES }: { readonly services?: AnimationServices }) {
  const { t, language } = useI18n();
  const ids = useId();
  const [search, setSearch] = useSearchParams();
  const params = useMemo(() => parseParams(search), [search]);
  const { getSatellites, getCatalog, getLatestProducts } = services.api;

  const loadSatellites = useCallback((signal: AbortSignal) => getSatellites({ signal }), [getSatellites]);
  const satellites = useRequest(loadSatellites);
  const loadCatalog = useCallback(
    (signal: AbortSignal): Promise<ProductCatalog | null> =>
      getCatalog === undefined ? Promise.resolve(null) : getCatalog({ signal }).catch(() => null),
    [getCatalog],
  );
  const catalog = useRequest(loadCatalog).data;

  const profiles = useMemo(
    () => satellites.data?.profiles.map((view) => ({ id: view.profile.id, name: view.profile.name })) ?? [],
    [satellites.data],
  );
  const active =
    satellites.data?.selections.find((s) => s.profileId !== null)?.profileId ?? satellites.data?.suggestion ?? null;
  const wanted = params.satellite?.toLowerCase() ?? null;
  const satellite =
    profiles.find((p) => p.id.toLowerCase() === wanted)?.id ??
    profiles.find((p) => p.id === active)?.id ??
    profiles[0]?.id ??
    null;

  const loadLatest = useCallback(
    (signal: AbortSignal) =>
      satellite === null ? Promise.resolve(null) : getLatestProducts(satellite, { signal }),
    [getLatestProducts, satellite],
  );
  const latest = useRequest(loadLatest);
  const items: readonly LatestProduct[] =
    latest.status === 'success' && latest.data !== null && latest.data.satellite.toLowerCase() === satellite?.toLowerCase()
      ? latest.data.items
      : [];
  const selection = resolveSelection(items, params);

  const product = satellite === null || selection === null ? null : { satellite, ...selection };
  const rangeChoice: RangeChoice = { range: params.range, from: params.from, to: params.to };
  const resolved = resolveRange(rangeChoice, new Date());
  const series = useSeries(services.api, resolved.ok ? product : null, rangeChoice);
  const exportSeries =
    product !== null && resolved.ok ? exportSeriesOf(product, resolved.from, resolved.to) : null;

  const update = useCallback(
    (changes: Partial<AnimationParams>) => {
      setSearch(toSearchParams({ ...params, ...changes }), { replace: true });
    },
    [params, setSearch],
  );

  // The address always names the product being shown, so a copied address restores it.
  useEffect(() => {
    if (satellite === null || selection === null) return;
    if (
      params.satellite !== satellite ||
      params.productType !== selection.productType ||
      params.channel !== selection.channel ||
      params.region !== selection.region
    ) {
      setSearch(toSearchParams({ ...params, satellite, ...selection }), { replace: true });
    }
  }, [params, satellite, selection, setSearch]);

  const header = <PageHeader title={t('modules.imageAnimation')} subtitle={t('imageAnimation.intro')} />;
  if (satellites.data === null) {
    return (
      <>
        {header}
        {satellites.status === 'error' ? <ErrorBlock error={satellites.error} onRetry={satellites.reload} /> : <LoadingIndicator />}
      </>
    );
  }
  if (profiles.length === 0 || satellite === null) {
    return (
      <>
        {header}
        <EmptyState icon={SatelliteIcon} title={t('imageAnimation.noSatellitesTitle')}>
          {t('imageAnimation.noSatellitesText')}
        </EmptyState>
      </>
    );
  }
  const catalogSatellite = catalog?.satellites.find((s) => s.id.toLowerCase() === satellite.toLowerCase()) ?? null;
  const kindName = (id: string): string => kindNameOf(id, catalogSatellite, language, t);
  const none = t('imageAnimation.none');
  const channels = selection === null ? [] : channelsOf(items, selection.productType);
  const regions = selection === null ? [] : regionsOf(items, selection.productType, selection.channel);

  let body;
  if (latest.status === 'error') {
    body = <ErrorBlock error={latest.error} onRetry={latest.reload} />;
  } else if (latest.status === 'loading') {
    body = <LoadingIndicator />;
  } else if (selection === null) {
    body = (
      <EmptyState icon={SquareDashed} title={t('imageAnimation.noImagesTitle')}>
        {t('imageAnimation.noImagesText')}
      </EmptyState>
    );
  } else if (!resolved.ok) {
    body = (
      <EmptyState icon={Film} title={t('imageAnimation.noRangeTitle')}>
        {t('imageAnimation.noRangeText')}
      </EmptyState>
    );
  } else if (series.state.status === 'error') {
    body = <ErrorBlock error={series.state.error} onRetry={series.reload} />;
  } else if (series.state.status !== 'ready') {
    body = <LoadingIndicator />;
  } else if (series.state.series.frames.length === 0 || exportSeries === null) {
    body = (
      <EmptyState icon={Film} title={t('imageAnimation.emptyTitle')}>
        {t('imageAnimation.emptyText')}
      </EmptyState>
    );
  } else {
    const loaded = series.state.series;
    body = (
      <>
        {loaded.truncated && (
          <Alert tone="info" title={t('imageAnimation.truncatedTitle')}>
            <p>{t('imageAnimation.truncatedText', { count: loaded.frames.length })}</p>
          </Alert>
        )}
        <PlayerView
          key={`${loaded.frames[0]?.id ?? ''}-${loaded.frames[loaded.frames.length - 1]?.id ?? ''}-${String(loaded.frames.length)}`}
          series={loaded}
          exportSeries={exportSeries}
          compare={{ satellite, first: { kind: selection.productType, channel: selection.channel, region: selection.region }, items, catalog: catalogSatellite }}
          params={params}
          services={services}
          onFps={(fps) => {
            update({ fps });
          }}
          onMode={(mode) => {
            update({ mode });
          }}
        />
      </>
    );
  }

  return (
    <>
      {header}
      <div className="animation-selectors">
        <div className="animation-option">
          <label htmlFor={`${ids}-satellite`}>{t('imageAnimation.satellite')}</label>
          <Select
            id={`${ids}-satellite`}
            value={satellite}
            onChange={(event) => {
              update({ satellite: event.target.value, productType: null, channel: null, region: null });
            }}
          >
            {profiles.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </Select>
        </div>
        {selection !== null && (
          <>
            <div className="animation-option">
              <label htmlFor={`${ids}-kind`}>{t('imageAnimation.kind')}</label>
              <Select
                id={`${ids}-kind`}
                value={selection.productType}
                onChange={(event) => {
                  update({ productType: event.target.value, channel: null, region: null });
                }}
              >
                {kindsOf(items).map((kind) => (
                  <option key={kind} value={kind}>
                    {kindName(kind)}
                  </option>
                ))}
              </Select>
            </div>
            <div className="animation-option">
              <label htmlFor={`${ids}-channel`}>{t('imageAnimation.channel')}</label>
              <Select
                id={`${ids}-channel`}
                value={selection.channel ?? ''}
                onChange={(event) => {
                  update({ channel: event.target.value === '' ? null : event.target.value, region: null });
                }}
              >
                {channels.map((channel) => (
                  <option key={channel ?? ''} value={channel ?? ''}>
                    {channelLabel(channel, catalogSatellite, language, none, (value) => t('imageAnimation.channelName', { channel: value }))}
                  </option>
                ))}
              </Select>
            </div>
            <div className="animation-option">
              <label htmlFor={`${ids}-region`}>{t('imageAnimation.region')}</label>
              <Select
                id={`${ids}-region`}
                value={selection.region ?? ''}
                onChange={(event) => {
                  update({ region: event.target.value === '' ? null : event.target.value });
                }}
              >
                {regions.map((region) => (
                  <option key={region ?? ''} value={region ?? ''}>
                    {region ?? none}
                  </option>
                ))}
              </Select>
            </div>
          </>
        )}
        <RangePicker
          value={rangeChoice}
          problem={resolved.ok ? null : resolved.reason}
          onChange={(choice) => {
            update(choice);
          }}
        />
        <Button size="small" onClick={series.reload} disabled={product === null || !resolved.ok}>
          <Icon icon={RotateCw} />
          {t('imageAnimation.refresh')}
        </Button>
      </div>
      {body}
    </>
  );
}
