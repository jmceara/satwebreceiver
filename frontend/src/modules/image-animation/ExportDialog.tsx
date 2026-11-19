// SPDX-License-Identifier: GPL-3.0-or-later

import { Download } from 'lucide-react';
import { type SubmitEvent, useCallback, useEffect, useId, useRef, useState } from 'react';
import { Link } from 'react-router';

import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import { downloadUrl } from '../../api/products';
import type {
  AnimationCapabilities,
  AnimationExportFormat,
  AnimationExportJob,
  AnimationExportSeries,
  SeriesFrame,
} from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { formatBytes } from '../../components/bytes';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { Field } from '../../components/Field';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Meter } from '../../components/Meter';
import { Modal } from '../../components/Modal';
import { Select } from '../../components/Select';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { viewerLinkTo } from '../image-viewer/DerivedNotice';
import { buildExportRequest, clampTo, type ExportSettings, parseSeconds, parseWhole } from './exportRequest';
import { type AnimationExportServices, isActive, useAnimationExport } from './useAnimationExport';

/** The fewest frames an animation has. */
const MIN_FRAMES = 2;
/** The settings the server names in an `image.invalid_export` answer that the form shows next to the control. */
const FORM_FIELDS = ['format', 'maxSide', 'fps', 'dwellLastMs'] as const;

interface ExportDialogProps {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly services: AnimationExportServices;
  /** The series that is shown. */
  readonly series: AnimationExportSeries;
  /** The frames that are shown, oldest first: the ones exported. */
  readonly frames: readonly SeriesFrame[];
  /** The speed of the player, the default of the file. */
  readonly fps: number;
  /** The pause on the last frame of the player, in milliseconds, the default of the file. */
  readonly dwellMs: number;
}

/**
 * Export of the animation that is shown as a GIF, or as an MP4 when the server says it can encode one
 * (task 222). The server builds the file from the frames and stores it as a product; this dialog sends
 * the series and the frames shown, follows the job and, at the end, links the download and the viewer.
 * The job goes on in the server when the dialog is closed, and is shown again when it is reopened.
 */
export function ExportDialog({ open, onClose, services, series, frames, fps, dwellMs }: ExportDialogProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const formId = useId();
  const { getAnimationCapabilities } = services.api;
  // The capabilities are read each time the dialog opens: the program of the MP4 may have been set since.
  const loadCapabilities = useCallback(
    (signal: AbortSignal): Promise<AnimationCapabilities | null> =>
      open ? getAnimationCapabilities({ signal }) : Promise.resolve(null),
    [open, getAnimationCapabilities],
  );
  const capabilities = useRequest(loadCapabilities);
  const run = useAnimationExport(services);
  const { job, starting, startError, cancelling, problem } = run;

  // Focus follows the content: the form is replaced by the job and the job by the form again.
  const bodyRef = useRef<HTMLDivElement>(null);
  const jobId = job?.id ?? null;
  useEffect(() => {
    bodyRef.current?.focus({ preventScroll: true });
  }, [jobId, startError, problem]);

  const caps = capabilities.data;
  const limits = caps?.limits;
  let content;
  let footer;
  if (open && job !== null) {
    content = <JobPanel job={job} cancelling={cancelling} />;
    footer = (
      <>
        <Button onClick={onClose}>{t('imageAnimation.export.close')}</Button>
        {isActive(job) ? (
          <Button variant="danger" disabled={cancelling} onClick={run.cancel}>
            {cancelling ? t('imageAnimation.export.cancelling') : t('imageAnimation.export.cancel')}
          </Button>
        ) : (
          <Button variant="primary" onClick={run.reset}>
            {t('imageAnimation.export.again')}
          </Button>
        )}
      </>
    );
  } else if (caps === null || limits === undefined) {
    content =
      capabilities.status === 'error' ? (
        <ErrorBlock error={capabilities.error} onRetry={capabilities.reload} />
      ) : (
        <LoadingIndicator />
      );
    footer = <Button onClick={onClose}>{t('imageAnimation.export.close')}</Button>;
  } else {
    const count = frames.length;
    const tooFew = count < MIN_FRAMES;
    const tooMany = count > limits.maxFrames;
    const formatAvailable = caps.gif || caps.mp4.state === 'available';
    const presented = startError === null ? null : presentApiError(startError, i18n);
    // The server names the setting at fault and says what is wrong with it, in its own words: the form
    // shows that next to the field, and the notice lists what the form has no field for.
    const serverFields: Record<string, string> = {};
    if (isApiClientError(startError)) {
      for (const problem of startError.fields) serverFields[problem.field] ??= problem.message;
    }
    const otherFields = Object.entries(serverFields).filter(([field]) => !FORM_FIELDS.some((known) => known === field));
    content = (
      <>
        <p>{t('imageAnimation.export.intro')}</p>
        <p className="export-frames" data-count={count}>
          {t('imageAnimation.export.frames', { count })}
        </p>
        {tooFew && (
          <Alert tone="attention">
            <p>{t('imageAnimation.export.tooFew', { count })}</p>
          </Alert>
        )}
        {tooMany && (
          <Alert tone="attention">
            <p>{t('imageAnimation.export.tooMany', { count, max: limits.maxFrames })}</p>
          </Alert>
        )}
        {!formatAvailable && (
          <Alert tone="attention">
            <p>{t('imageAnimation.export.noFormat')}</p>
          </Alert>
        )}
        {presented !== null && (
          <Alert tone="error" title={t('imageAnimation.export.startFailed')}>
            <p>{presented.message}</p>
            {otherFields.length > 0 && (
              <ul className="export-problems">
                {otherFields.map(([field, text]) => (
                  <li key={field}>{`${field}: ${text}`}</li>
                ))}
              </ul>
            )}
            {presented.requestId !== null && <p>{t('errorBlock.requestId', { id: presented.requestId })}</p>}
          </Alert>
        )}
        {problem !== null && (
          <Alert tone="attention">
            <p>{presentApiError(problem, i18n).message}</p>
          </Alert>
        )}
        <ExportForm
          id={formId}
          caps={caps}
          fps={fps}
          dwellMs={dwellMs}
          busy={starting}
          fieldErrors={serverFields}
          onSubmit={(settings) => {
            run.start(buildExportRequest(series, frames, settings));
          }}
        />
        <p className="export-limit">
          {t('imageAnimation.export.sizeLimit', { size: formatBytes(limits.maxExportBytes, formatNumber) })}
        </p>
      </>
    );
    footer = (
      <>
        <Button onClick={onClose}>{t('imageAnimation.export.close')}</Button>
        <Button
          variant="primary"
          type="submit"
          form={formId}
          disabled={starting || tooFew || tooMany || !formatAvailable}
        >
          <Icon icon={Download} />
          {starting ? t('imageAnimation.export.starting') : t('imageAnimation.export.start')}
        </Button>
      </>
    );
  }

  return (
    <Modal open={open} title={t('imageAnimation.export.title')} closeLabel={t('imageAnimation.export.close')} onClose={onClose} footer={footer}>
      <div className="export-body" tabIndex={-1} ref={bodyRef}>
        {content}
      </div>
    </Modal>
  );
}

interface ExportFormProps {
  readonly id: string;
  readonly caps: AnimationCapabilities;
  readonly fps: number;
  readonly dwellMs: number;
  readonly busy: boolean;
  /** Problems the server named, by setting. */
  readonly fieldErrors: Readonly<Record<string, string>>;
  readonly onSubmit: (settings: ExportSettings) => void;
}

/** The format, the size, the speed and the pause on the last frame; the values of the player are the starting ones. */
function ExportForm({ id, caps, fps, dwellMs, busy, fieldErrors, onSubmit }: ExportFormProps) {
  const { t, formatNumber } = useI18n();
  const { limits, mp4 } = caps;
  const mp4Available = mp4.state === 'available';
  const [format, setFormat] = useState<AnimationExportFormat>(caps.gif || !mp4Available ? 'gif' : 'mp4');
  const [side, setSide] = useState(String(limits.defaultMaxSide));
  const [speed, setSpeed] = useState(String(clampTo(fps, limits.fps)));
  const [pause, setPause] = useState(String(clampTo(dwellMs, limits.dwellLastMs) / 1000));

  const maxSide = parseWhole(side, limits.maxSide);
  const speedValue = parseWhole(speed, limits.fps);
  const dwellLastMs = parseSeconds(pause, limits.dwellLastMs);
  const seconds = (ms: number) => formatNumber(ms / 1000);

  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (busy || maxSide === null || speedValue === null || dwellLastMs === null) return;
    onSubmit({ format, maxSide, fps: speedValue, dwellLastMs });
  };

  let formatHelp: string;
  if (!mp4Available) {
    formatHelp = `${t('imageAnimation.export.mp4Unsupported')} ${mp4.reason ?? t('imageAnimation.export.mp4NoReason')}`;
  } else if (mp4.encoder !== null) {
    formatHelp = t('imageAnimation.export.mp4Encoder', { encoder: mp4.encoder });
  } else {
    formatHelp = t('imageAnimation.export.mp4Available');
  }

  return (
    <form id={id} className="export-form" onSubmit={submit} noValidate>
      <fieldset className="export-settings" disabled={busy}>
        <div className="form-grid">
          <Field label={t('imageAnimation.export.format')} help={formatHelp} error={fieldErrors['format']} wide>
            {(control) => (
              <Select
                {...control}
                value={format}
                onChange={(event) => {
                  setFormat(event.target.value === 'mp4' ? 'mp4' : 'gif');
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
          <Field
            label={t('imageAnimation.export.size')}
            help={t('imageAnimation.export.sizeHelp', {
              min: formatNumber(limits.maxSide.min),
              max: formatNumber(limits.maxSide.max),
            })}
            error={
              maxSide === null
                ? t('imageAnimation.export.sizeInvalid', {
                    min: formatNumber(limits.maxSide.min),
                    max: formatNumber(limits.maxSide.max),
                  })
                : fieldErrors['maxSide']
            }
          >
            {(control) => (
              <Input
                {...control}
                type="number"
                inputMode="numeric"
                min={limits.maxSide.min}
                max={limits.maxSide.max}
                step={1}
                value={side}
                onChange={(event) => {
                  setSide(event.target.value);
                }}
              />
            )}
          </Field>
          <Field
            label={t('imageAnimation.export.speed')}
            help={t('imageAnimation.export.speedHelp', {
              min: formatNumber(limits.fps.min),
              max: formatNumber(limits.fps.max),
            })}
            error={
              speedValue === null
                ? t('imageAnimation.export.speedInvalid', {
                    min: formatNumber(limits.fps.min),
                    max: formatNumber(limits.fps.max),
                  })
                : fieldErrors['fps']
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
                value={speed}
                onChange={(event) => {
                  setSpeed(event.target.value);
                }}
              />
            )}
          </Field>
          <Field
            label={t('imageAnimation.export.pause')}
            help={t('imageAnimation.export.pauseHelp', {
              min: seconds(limits.dwellLastMs.min),
              max: seconds(limits.dwellLastMs.max),
            })}
            error={
              dwellLastMs === null
                ? t('imageAnimation.export.pauseInvalid', {
                    min: seconds(limits.dwellLastMs.min),
                    max: seconds(limits.dwellLastMs.max),
                  })
                : fieldErrors['dwellLastMs']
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
                value={pause}
                onChange={(event) => {
                  setPause(event.target.value);
                }}
              />
            )}
          </Field>
        </div>
      </fieldset>
    </form>
  );
}

/**
 * What the error of a job that failed says: the translated sentence of its code when there is one and
 * then the server's own words as the detail; when the code is not known, the server's words alone.
 */
function useJobErrorText(): (error: NonNullable<AnimationExportJob['error']>) => { text: string; detail: string | null } {
  const { t, has } = useI18n();
  return (error) => {
    const key = `errors.${error.code}`;
    if (!has(key)) return { text: error.message, detail: null };
    return { text: t(key as TranslationKey), detail: error.message === '' ? null : error.message };
  };
}

/** The job: its progress while it runs, and how it ended. */
function JobPanel({ job, cancelling }: { readonly job: AnimationExportJob; readonly cancelling: boolean }) {
  const { t, formatNumber } = useI18n();
  const errorText = useJobErrorText();
  const failure = job.error === null ? null : errorText(job.error);
  const format = t(`imageAnimation.export.formats.${job.format}`);
  const active = isActive(job);
  const share = job.framesTotal === 0 ? 0 : (job.framesDone / job.framesTotal) * 100;
  let state;
  if (cancelling) state = t('imageAnimation.export.states.cancelling');
  else state = t(`imageAnimation.export.states.${job.state}`, { format });
  return (
    <div className="export-job" data-state={job.state}>
      {active && (
        <>
          <p className="export-state" role="status">
            {state}
          </p>
          <Meter
            label={t('imageAnimation.export.progress')}
            value={share}
            max={100}
            unit="%"
            detail={t('imageAnimation.export.framesDone', {
              done: formatNumber(job.framesDone),
              total: formatNumber(job.framesTotal),
            })}
          />
        </>
      )}
      {job.state === 'done' && (
        <>
          <Alert tone="success" title={state}>
            {job.productId === null ? (
              <p>{t('imageAnimation.export.noProduct')}</p>
            ) : (
              <p>{t('imageAnimation.export.doneText', { format })}</p>
            )}
            {job.framesSkipped > 0 && (
              <p className="export-skipped">{t('imageAnimation.export.skipped', { count: job.framesSkipped })}</p>
            )}
          </Alert>
          {job.productId !== null && (
            <div className="export-links">
              <a className="button button-primary" href={downloadUrl(job.productId)} download>
                <Icon icon={Download} />
                {t('imageAnimation.export.download', { format })}
              </a>
              <Link className="button button-secondary" to={viewerLinkTo(new URLSearchParams(), job.productId)}>
                {t('imageAnimation.export.openViewer')}
              </Link>
            </div>
          )}
        </>
      )}
      {job.state === 'failed' && (
        <Alert tone="error" title={state}>
          <p>{failure === null ? t('errors.unknown') : failure.text}</p>
          {failure !== null && failure.detail !== null && <p className="export-detail">{t('imageAnimation.export.detail', { message: failure.detail })}</p>}
        </Alert>
      )}
      {job.state === 'cancelled' && (
        <Alert tone="info" title={state}>
          <p>{t('imageAnimation.export.cancelledText')}</p>
        </Alert>
      )}
    </div>
  );
}
