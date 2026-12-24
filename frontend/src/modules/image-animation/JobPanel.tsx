// SPDX-License-Identifier: GPL-3.0-or-later

import { Download } from 'lucide-react';
import { Link } from 'react-router';

import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import { downloadUrl } from '../../api/products';
import type { AnimationExportJob } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { Meter } from '../../components/Meter';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { viewerLinkTo } from '../image-viewer/DerivedNotice';
import { isActive } from './useAnimationExport';

/**
 * The parts of a dialog that follows a job of the server, shared by the export of an animation (task 222)
 * and the comparisons and contact sheets (task 250): they are the same kind of job.
 */

/**
 * What the error of a job that failed says: the translated sentence of its code when there is one and
 * then the server's own words as the detail; when the code is not known, the server's words alone.
 */
export function useJobErrorText(): (error: NonNullable<AnimationExportJob['error']>) => { text: string; detail: string | null } {
  const { t, has } = useI18n();
  return (error) => {
    const key = `errors.${error.code}`;
    if (!has(key)) return { text: error.message, detail: null };
    return { text: t(key as TranslationKey), detail: error.message === '' ? null : error.message };
  };
}

/** The problems the server named in an `image.invalid_export` answer, by member; the first of each member. */
export function serverFieldsOf(error: unknown): Readonly<Record<string, string>> {
  const fields: Record<string, string> = {};
  if (isApiClientError(error)) {
    for (const problem of error.fields) fields[problem.field] ??= problem.message;
  }
  return fields;
}

interface StartFailedProps {
  /** Why the job could not be created, as thrown by the client. */
  readonly error: unknown;
  /** The members the form shows next to their control; the others are listed in the notice. */
  readonly shown: (field: string) => boolean;
  readonly title: string;
}

/** The notice of a job that was not created: the sentence of its code, the members the form has no place for and the request identifier. */
export function StartFailed({ error, shown, title }: StartFailedProps) {
  const i18n = useI18n();
  if (error === null) return null;
  const presented = presentApiError(error, i18n);
  const others = Object.entries(serverFieldsOf(error)).filter(([field]) => !shown(field));
  return (
    <Alert tone="error" title={title}>
      <p>{presented.message}</p>
      {others.length > 0 && (
        <ul className="export-problems">
          {others.map(([field, text]) => (
            <li key={field}>{`${field}: ${text}`}</li>
          ))}
        </ul>
      )}
      {presented.requestId !== null && <p>{i18n.t('errorBlock.requestId', { id: presented.requestId })}</p>}
    </Alert>
  );
}

interface JobActionsProps {
  readonly job: AnimationExportJob;
  readonly cancelling: boolean;
  readonly onClose: () => void;
  readonly onCancel: () => void;
  readonly onReset: () => void;
}

/** The buttons of the footer while a job is shown: close, and cancel while it runs or make another one once it ended. */
export function JobActions({ job, cancelling, onClose, onCancel, onReset }: JobActionsProps) {
  const { t } = useI18n();
  return (
    <>
      <Button onClick={onClose}>{t('imageAnimation.export.close')}</Button>
      {isActive(job) ? (
        <Button variant="danger" disabled={cancelling} onClick={onCancel}>
          {cancelling ? t('imageAnimation.export.cancelling') : t('imageAnimation.export.cancel')}
        </Button>
      ) : (
        <Button variant="primary" onClick={onReset}>
          {t('imageAnimation.export.again')}
        </Button>
      )}
    </>
  );
}

/** Where the words of a job come from: the export of an animation, or a comparison or contact sheet. */
export type JobScope = 'export' | 'compare';

const STATES: Readonly<Record<JobScope, Readonly<Record<AnimationExportJob['state'] | 'cancelling', TranslationKey>>>> = {
  export: {
    queued: 'imageAnimation.export.states.queued',
    running: 'imageAnimation.export.states.running',
    done: 'imageAnimation.export.states.done',
    failed: 'imageAnimation.export.states.failed',
    cancelled: 'imageAnimation.export.states.cancelled',
    cancelling: 'imageAnimation.export.states.cancelling',
  },
  compare: {
    queued: 'imageAnimation.compare.job.states.queued',
    running: 'imageAnimation.compare.job.states.running',
    done: 'imageAnimation.compare.job.states.done',
    failed: 'imageAnimation.compare.job.states.failed',
    cancelled: 'imageAnimation.compare.job.states.cancelled',
    cancelling: 'imageAnimation.compare.job.states.cancelling',
  },
};

/** The job: its progress while it runs, and how it ended. */
export function JobPanel({ job, cancelling, scope }: { readonly job: AnimationExportJob; readonly cancelling: boolean; readonly scope: JobScope }) {
  const { t, formatNumber } = useI18n();
  const errorText = useJobErrorText();
  const failure = job.error === null ? null : errorText(job.error);
  const format = t(`imageAnimation.export.formats.${job.format}`);
  const active = isActive(job);
  const share = job.framesTotal === 0 ? 0 : (job.framesDone / job.framesTotal) * 100;
  const state = t(STATES[scope][cancelling ? 'cancelling' : job.state], { format });
  // A JPEG is not shown by the Image Viewer; the PNG of a sheet and the animations are.
  const viewable = job.format !== 'jpeg';
  return (
    <div className="export-job" data-state={job.state}>
      {active && (
        <>
          <p className="export-state" role="status">
            {job.marked === 'encoding' ? t('imageAnimation.export.marked.encoding') : state}
          </p>
          <Meter
            label={t(scope === 'export' ? 'imageAnimation.export.progress' : 'imageAnimation.compare.job.progress')}
            value={share}
            max={100}
            unit="%"
            detail={t(scope === 'export' ? 'imageAnimation.export.framesDone' : 'imageAnimation.compare.job.stepsDone', {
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
            {job.marked === 'made' && <p className="export-marked">{t('imageAnimation.export.marked.made')}</p>}
          </Alert>
          {job.marked === 'failed' && (
            <Alert tone="attention" title={t('imageAnimation.export.marked.failedTitle')}>
              <p>{t('imageAnimation.export.marked.failed')}</p>
              {job.markedError !== undefined && job.markedError !== null && job.markedError !== '' && (
                <p className="export-detail">{t('imageAnimation.export.detail', { message: job.markedError })}</p>
              )}
            </Alert>
          )}
          {job.productId !== null && (
            <div className="export-links">
              <a className="button button-primary" href={downloadUrl(job.productId)} download>
                <Icon icon={Download} />
                {t('imageAnimation.export.download', { format })}
              </a>
              {viewable && (
                <Link className="button button-secondary" to={viewerLinkTo(new URLSearchParams(), job.productId)}>
                  {t('imageAnimation.export.openViewer')}
                </Link>
              )}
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
