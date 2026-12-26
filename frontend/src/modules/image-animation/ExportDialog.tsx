// SPDX-License-Identifier: GPL-3.0-or-later

import { Download } from 'lucide-react';
import { type SubmitEvent, useCallback, useEffect, useId, useRef, useState } from 'react';

import { presentApiError } from '../../api/present';
import type {
  AnimationCapabilities,
  AnimationExportFormat,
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
import { Modal } from '../../components/Modal';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { buildExportRequest, clampTo, type ExportSettings, parseSeconds, parseWhole } from './exportRequest';
import { mp4Help } from './mp4Help';
import { JobActions, JobPanel, serverFieldsOf, StartFailed } from './JobPanel';
import { type AnimationExportServices, useAnimationExport } from './useAnimationExport';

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
    content = <JobPanel job={job} cancelling={cancelling} scope="export" />;
    footer = <JobActions job={job} cancelling={cancelling} onClose={onClose} onCancel={run.cancel} onReset={run.reset} />;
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
    // The server names the setting at fault and says what is wrong with it, in its own words: the form
    // shows that next to the field, and the notice lists what the form has no field for.
    const serverFields = serverFieldsOf(startError);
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
        <StartFailed
          error={startError}
          shown={(field) => FORM_FIELDS.some((known) => known === field)}
          title={t('imageAnimation.export.startFailed')}
        />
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

  const [writeTimes, setWriteTimes] = useState(false);

  const maxSide = parseWhole(side, limits.maxSide);
  const speedValue = parseWhole(speed, limits.fps);
  const dwellLastMs = parseSeconds(pause, limits.dwellLastMs);
  const seconds = (ms: number) => formatNumber(ms / 1000);

  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (busy || maxSide === null || speedValue === null || dwellLastMs === null) return;
    onSubmit({ format, maxSide, fps: speedValue, dwellLastMs, writeTimes });
  };

  const formatHelp = mp4Help(t, mp4);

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
        <label className="export-check">
          <input
            type="checkbox"
            checked={writeTimes}
            onChange={(event) => {
              setWriteTimes(event.target.checked);
            }}
          />
          <span>{t('imageAnimation.export.writeTimes')}</span>
        </label>
      </fieldset>
    </form>
  );
}
