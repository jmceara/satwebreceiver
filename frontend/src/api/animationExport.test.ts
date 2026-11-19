// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { createApiClient } from './client';
import { ApiClientError } from './errors';
import { isAnimationCapabilities, isAnimationExportCancelled, isAnimationExportJob } from './guards';
import type { AnimationCapabilities, AnimationExportJob, AnimationExportRequest } from './types';

// Synthetic bodies of the shape of the animation export endpoints (the backend contract tests are
// crates/swr-api/tests/animations.rs).
const CAPABILITIES: AnimationCapabilities = {
  gif: true,
  mp4: { state: 'unsupported', reason: 'No encoder program is set.', encoder: null },
  limits: {
    fps: { min: 1, max: 30 },
    maxSide: { min: 128, max: 1920 },
    dwellLastMs: { min: 0, max: 10_000 },
    defaultFps: 6,
    defaultMaxSide: 720,
    defaultDwellLastMs: 1000,
    maxFrames: 300,
    maxExportBytes: 209_715_200,
  },
};

const JOB: AnimationExportJob = {
  id: 'job-1',
  state: 'running',
  format: 'gif',
  framesDone: 2,
  framesTotal: 5,
  framesSkipped: 0,
  productId: null,
  error: null,
  queuedAt: '2026-11-16T13:00:00Z',
};

function answer(status: number, body: unknown) {
  return vi.fn<typeof fetch>(() =>
    Promise.resolve(new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })),
  );
}

describe('the guards of the animation export', () => {
  it('accept the capabilities, with or without an MP4 encoder', () => {
    expect(isAnimationCapabilities(CAPABILITIES)).toBe(true);
    expect(isAnimationCapabilities({ ...CAPABILITIES, mp4: { state: 'available', reason: null, encoder: 'ffmpeg 7.1' } })).toBe(true);
  });

  it('refuse capabilities that are not the documented shape', () => {
    expect(isAnimationCapabilities(null)).toBe(false);
    expect(isAnimationCapabilities({ ...CAPABILITIES, gif: 'yes' })).toBe(false);
    expect(isAnimationCapabilities({ ...CAPABILITIES, mp4: { state: 'maybe', reason: null, encoder: null } })).toBe(false);
    expect(isAnimationCapabilities({ ...CAPABILITIES, mp4: { state: 'available', encoder: null } })).toBe(false);
    expect(isAnimationCapabilities({ ...CAPABILITIES, limits: { ...CAPABILITIES.limits, fps: { min: 5, max: 1 } } })).toBe(false);
    expect(isAnimationCapabilities({ ...CAPABILITIES, limits: { ...CAPABILITIES.limits, fps: { min: 1 } } })).toBe(false);
    expect(isAnimationCapabilities({ ...CAPABILITIES, limits: { ...CAPABILITIES.limits, maxFrames: -1 } })).toBe(false);
    expect(isAnimationCapabilities({ gif: true, mp4: CAPABILITIES.mp4 })).toBe(false);
  });

  it('accept a job in every state, with or without its file and error', () => {
    for (const state of ['queued', 'running', 'done', 'failed', 'cancelled'] as const) {
      expect(isAnimationExportJob({ ...JOB, state })).toBe(true);
    }
    expect(isAnimationExportJob({ ...JOB, format: 'mp4', state: 'done', productId: 'a'.repeat(32) })).toBe(true);
    expect(isAnimationExportJob({ ...JOB, state: 'failed', error: { code: 'image.export_failed', message: 'x' } })).toBe(true);
  });

  it('refuse a job that is not the documented shape', () => {
    expect(isAnimationExportJob(null)).toBe(false);
    expect(isAnimationExportJob({ ...JOB, state: 'paused' })).toBe(false);
    expect(isAnimationExportJob({ ...JOB, format: 'webm' })).toBe(false);
    expect(isAnimationExportJob({ ...JOB, framesDone: -1 })).toBe(false);
    expect(isAnimationExportJob({ ...JOB, framesTotal: 1.5 })).toBe(false);
    expect(isAnimationExportJob({ ...JOB, productId: 7 })).toBe(false);
    expect(isAnimationExportJob({ ...JOB, error: { code: 'x' } })).toBe(false);
    expect(isAnimationExportJob({ ...JOB, queuedAt: undefined })).toBe(false);
    expect(isAnimationExportJob({ ...JOB, id: undefined })).toBe(false);
  });

  it('accept the answer of a cancellation in each outcome', () => {
    for (const outcome of ['cancelled', 'requested', 'finished'] as const) {
      expect(isAnimationExportCancelled({ outcome, job: JOB })).toBe(true);
    }
    expect(isAnimationExportCancelled({ outcome: 'gone', job: JOB })).toBe(false);
    expect(isAnimationExportCancelled({ outcome: 'cancelled', job: { ...JOB, state: 'x' } })).toBe(false);
    expect(isAnimationExportCancelled({ outcome: 'cancelled' })).toBe(false);
  });
});

describe('the requests of the animation export', () => {
  it('reads the capabilities with GET /api/v1/animations/capabilities', async () => {
    const fetchMock = answer(200, CAPABILITIES);
    const client = createApiClient({ fetch: fetchMock });
    await expect(client.getAnimationCapabilities()).resolves.toEqual(CAPABILITIES);
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe('/api/v1/animations/capabilities');
    expect(init?.method).toBe('GET');
  });

  it('creates a job with POST /api/v1/animations/exports and the body as given, and takes the 202 answer', async () => {
    const fetchMock = answer(202, { ...JOB, state: 'queued', framesDone: 0 });
    const client = createApiClient({ fetch: fetchMock });
    const body: AnimationExportRequest = {
      series: {
        satellite: 'sat-1',
        productType: 'image-abi',
        channel: '13',
        region: 'Full Disk',
        from: '2026-11-16T00:00:00Z',
        to: '2026-11-16T13:00:31Z',
      },
      frameIds: ['a', 'b'],
      fps: 6,
      maxSide: 720,
      format: 'gif',
      dwellLastMs: 1000,
    };
    await expect(client.createAnimationExport(body)).resolves.toMatchObject({ id: 'job-1', state: 'queued' });
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe('/api/v1/animations/exports');
    expect(init?.method).toBe('POST');
    expect(JSON.parse(init?.body as string)).toEqual(body);
    expect((init?.headers as Record<string, string>)['Content-Type']).toBe('application/json');
  });

  it('reads a job with GET /api/v1/animations/exports/{id}, the identifier escaped', async () => {
    const fetchMock = answer(200, JOB);
    const client = createApiClient({ fetch: fetchMock });
    await expect(client.getAnimationExport('job 1/x')).resolves.toEqual(JOB);
    expect(fetchMock.mock.calls[0]?.[0]).toBe('/api/v1/animations/exports/job%201%2Fx');
  });

  it('stops a job with DELETE /api/v1/animations/exports/{id} and returns the outcome and the job', async () => {
    const stopped = { outcome: 'requested', job: JOB };
    const fetchMock = answer(200, stopped);
    const client = createApiClient({ fetch: fetchMock });
    await expect(client.cancelAnimationExport('job-1')).resolves.toEqual(stopped);
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe('/api/v1/animations/exports/job-1');
    expect(init?.method).toBe('DELETE');
  });

  it('turns the refusals into errors with their code, status and fields', async () => {
    const refusal = (status: number, code: string, fields?: unknown[]) =>
      answer(status, { error: { code, class: 'x', message: 'refused', requestId: 'req-1', ...(fields !== undefined && { fields }) } });
    const busy = createApiClient({ fetch: refusal(429, 'image.export_busy') });
    await expect(busy.createAnimationExport({ series: { satellite: 's', productType: 'p', from: 'a', to: 'b' } })).rejects.toMatchObject({
      kind: 'api',
      status: 429,
      code: 'image.export_busy',
    });
    const invalid = createApiClient({
      fetch: refusal(400, 'image.invalid_export', [{ field: 'maxSide', code: 'image.invalid_export', message: 'too large' }]),
    });
    const error: unknown = await invalid
      .createAnimationExport({ series: { satellite: 's', productType: 'p', from: 'a', to: 'b' }, maxSide: 99999 })
      .catch((cause: unknown) => cause);
    expect(error).toBeInstanceOf(ApiClientError);
    expect((error as ApiClientError).fields).toEqual([{ field: 'maxSide', code: 'image.invalid_export', message: 'too large' }]);
    const unsupported = createApiClient({ fetch: refusal(422, 'image.export_unsupported') });
    await expect(unsupported.createAnimationExport({ series: { satellite: 's', productType: 'p', from: 'a', to: 'b' }, format: 'mp4' })).rejects.toMatchObject({
      status: 422,
      code: 'image.export_unsupported',
    });
    const missing = createApiClient({ fetch: refusal(404, 'image.export_not_found') });
    await expect(missing.getAnimationExport('nope')).rejects.toMatchObject({ status: 404, code: 'image.export_not_found' });
    const withoutIndex = createApiClient({ fetch: refusal(501, 'image.index_unavailable') });
    await expect(withoutIndex.getAnimationCapabilities()).rejects.toMatchObject({ status: 501 });
  });

  it('refuses an answer that is not a job as malformed', async () => {
    const client = createApiClient({ fetch: answer(202, { id: 'job-1' }) });
    await expect(client.createAnimationExport({ series: { satellite: 's', productType: 'p', from: 'a', to: 'b' } })).rejects.toMatchObject({
      kind: 'malformed',
    });
  });
});
