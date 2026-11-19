// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import { isAnimationExportJob } from '../../api/guards';
import type { SocketClient } from '../../api/socket';
import {
  ANIMATION_EXPORT_CHANNEL,
  type AnimationCompositionRequest,
  type AnimationExportJob,
  type AnimationExportRequest,
} from '../../api/types';

/** What following a job of the server (an export or a composition) needs from the application. */
export interface AnimationJobServices {
  readonly api: Pick<ApiClient, 'getAnimationExport' | 'cancelAnimationExport'>;
  /** The live channel of the progress; without it the job is only read every `POLL_MS`. */
  readonly socket?: Pick<SocketClient, 'subscribe'> | undefined;
  /** Replaces the two seconds between two readings of a job (tests). */
  readonly pollMs?: number | undefined;
}

/** What the export of an animation needs from the application. */
export interface AnimationExportServices extends AnimationJobServices {
  readonly api: Pick<
    ApiClient,
    'getAnimationCapabilities' | 'createAnimationExport' | 'getAnimationExport' | 'cancelAnimationExport'
  >;
}

/** What the comparisons and contact sheets need from the application to make a job (task 250). */
export interface AnimationCompositionServices extends AnimationJobServices {
  readonly api: Pick<
    ApiClient,
    'getAnimationCapabilities' | 'createAnimationComposition' | 'getAnimationExport' | 'cancelAnimationExport'
  >;
}

/** How often a queued or running job is read, as a fallback to the channel, which may lose messages. */
export const POLL_MS = 2000;

/** Whether the job still changes: waiting or running. */
export function isActive(job: AnimationExportJob | null): boolean {
  return job !== null && (job.state === 'queued' || job.state === 'running');
}

/**
 * The job to keep when `next` arrives while `previous` is held. The channel and the readings may
 * cross, so a job that ended is final and the progress never goes back.
 */
export function mergeJob(previous: AnimationExportJob, next: AnimationExportJob): AnimationExportJob {
  if (previous.id !== next.id || !isActive(previous)) return previous;
  if (!isActive(next)) return next;
  if (previous.state === 'running' && next.state === 'queued') return previous;
  return { ...next, framesDone: Math.max(previous.framesDone, next.framesDone) };
}

export interface AnimationExportRun<Request = AnimationExportRequest> {
  /** The job asked for, until `reset`. */
  readonly job: AnimationExportJob | null;
  /** The request that creates the job is in flight. */
  readonly starting: boolean;
  /** Why the job could not be created, as thrown by the client. */
  readonly startError: unknown;
  /** The job was asked to stop and has not ended yet. */
  readonly cancelling: boolean;
  /** A problem with following or stopping the job, as thrown by the client. */
  readonly problem: unknown;
  readonly start: (request: Request) => void;
  readonly cancel: () => void;
  /** Forgets the job (an ended one) so that another export can be made. */
  readonly reset: () => void;
}

/**
 * One export at a time of this screen: creates the job (`POST /api/v1/animations/exports`), follows it
 * on the `animation.export` channel and, as a fallback, by reading it every two seconds while it is
 * queued or running, and stops it on request. The job goes on in the server when the screen is left.
 */
export function useAnimationExport(services: AnimationExportServices): AnimationExportRun {
  return useAnimationJob(services, services.api.createAnimationExport);
}

/** One composition (a comparison animation or a contact sheet, task 250) at a time: a job followed like an export. */
export function useAnimationComposition(
  services: AnimationCompositionServices,
): AnimationExportRun<AnimationCompositionRequest> {
  return useAnimationJob(services, services.api.createAnimationComposition);
}

/**
 * The job of the server that `create` makes: followed on the channel and by reading, stopped on request.
 * An export and a composition are the same kind of job, read and stopped by the same endpoints.
 */
export function useAnimationJob<Request>(
  { api, socket, pollMs = POLL_MS }: AnimationJobServices,
  create: (request: Request) => Promise<AnimationExportJob>,
): AnimationExportRun<Request> {
  const [job, setJob] = useState<AnimationExportJob | null>(null);
  const [starting, setStarting] = useState(false);
  const [startError, setStartError] = useState<unknown>(null);
  const [cancelRequested, setCancelRequested] = useState(false);
  const [problem, setProblem] = useState<unknown>(null);
  // A job that was forgotten while a request about it was in flight must not come back.
  const generation = useRef(0);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const accept = useCallback((next: AnimationExportJob) => {
    setJob((previous) => (previous === null || previous.id !== next.id ? previous : mergeJob(previous, next)));
  }, []);

  const { getAnimationExport, cancelAnimationExport } = api;
  const jobId = job?.id ?? null;
  const active = isActive(job);

  const start = useCallback(
    (request: Request) => {
      const mine = generation.current;
      setStarting(true);
      setStartError(null);
      setProblem(null);
      create(request).then(
        (created) => {
          if (!mounted.current || generation.current !== mine) return;
          setStarting(false);
          setCancelRequested(false);
          setJob(created);
        },
        (error: unknown) => {
          if (!mounted.current || generation.current !== mine) return;
          setStarting(false);
          setStartError(error);
        },
      );
    },
    [create],
  );

  const cancel = useCallback(() => {
    if (jobId === null) return;
    const mine = generation.current;
    setCancelRequested(true);
    setProblem(null);
    cancelAnimationExport(jobId).then(
      (answer) => {
        if (!mounted.current || generation.current !== mine) return;
        accept(answer.job);
      },
      (error: unknown) => {
        if (!mounted.current || generation.current !== mine) return;
        setCancelRequested(false);
        setProblem(error);
      },
    );
  }, [jobId, cancelAnimationExport, accept]);

  const reset = useCallback(() => {
    generation.current += 1;
    setJob(null);
    setStarting(false);
    setStartError(null);
    setCancelRequested(false);
    setProblem(null);
  }, []);

  // The channel: the messages of this job, while it is not over.
  useEffect(() => {
    if (socket === undefined || jobId === null || !active) return undefined;
    return socket.subscribe(ANIMATION_EXPORT_CHANNEL, isAnimationExportJob, {
      onEvent: (event) => {
        if (event.data.id === jobId) accept(event.data);
      },
    });
  }, [socket, jobId, active, accept]);

  // The fallback: the state of a job can always be read.
  useEffect(() => {
    if (jobId === null || !active) return undefined;
    const controller = new AbortController();
    const timer = window.setInterval(() => {
      getAnimationExport(jobId, { signal: controller.signal }).then(accept, (error: unknown) => {
        if (controller.signal.aborted) return;
        // A job the server does not know any more will never change: it is let go and the person told.
        // A reading that failed for another reason is tried again at the next turn.
        if (isApiClientError(error) && error.kind === 'api' && error.status === 404) {
          generation.current += 1;
          setJob(null);
          setCancelRequested(false);
          setProblem(error);
        }
      });
    }, pollMs);
    return () => {
      window.clearInterval(timer);
      controller.abort();
    };
  }, [jobId, active, getAnimationExport, accept, pollMs]);

  return {
    job,
    starting,
    startError,
    cancelling: cancelRequested && active,
    problem,
    start,
    cancel,
    reset,
  };
}
