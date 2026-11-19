// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { createApiClient } from './client';
import { ApiClientError } from './errors';
import { isAnimationCapabilities, isAnimationExportCancelled, isAnimationExportJob } from './guards';
import type {
  AnimationCapabilities,
  AnimationCompositionRequest,
  AnimationExportJob,
  AnimationExportRequest,
} from './types';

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
  composition: {
    layouts: [
      { id: 'side', panels: 2 },
      { id: 'grid2x2', panels: 4 },
      { id: 'grid3x3', panels: 9 },
    ],
    transitionStyles: ['crossfade', 'wipe'],
    sheetFormats: ['png', 'jpeg'],
    maxPanels: 9,
    holdMs: { min: 0, max: 5000 },
    transitionMs: { min: 100, max: 5000 },
    defaultHoldMs: 800,
    defaultTransitionMs: 1000,
    maxSide: { min: 128, max: 1024 },
    maxOutputFrames: 900,
    toleranceSeconds: 60,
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

  it('refuse capabilities whose composition part is missing or not the documented shape', () => {
    const { composition, ...withoutComposition } = CAPABILITIES;
    expect(isAnimationCapabilities(withoutComposition)).toBe(false);
    const broken = (changes: Record<string, unknown>) => isAnimationCapabilities({ ...CAPABILITIES, composition: { ...composition, ...changes } });
    expect(broken({})).toBe(true);
    expect(broken({ layouts: [{ id: 'side' }] })).toBe(false);
    expect(broken({ layouts: 'side' })).toBe(false);
    expect(broken({ transitionStyles: [1] })).toBe(false);
    expect(broken({ sheetFormats: undefined })).toBe(false);
    expect(broken({ holdMs: { min: 9, max: 1 } })).toBe(false);
    expect(broken({ transitionMs: { min: 100 } })).toBe(false);
    expect(broken({ maxSide: undefined })).toBe(false);
    expect(broken({ toleranceSeconds: -1 })).toBe(false);
    expect(broken({ maxOutputFrames: 'many' })).toBe(false);
    expect(broken({ defaultHoldMs: 0.5 })).toBe(false);
  });

  it('accept a job in every state, with or without its file and error', () => {
    for (const state of ['queued', 'running', 'done', 'failed', 'cancelled'] as const) {
      expect(isAnimationExportJob({ ...JOB, state })).toBe(true);
    }
    expect(isAnimationExportJob({ ...JOB, format: 'mp4', state: 'done', productId: 'a'.repeat(32) })).toBe(true);
    // The job of a contact sheet has the format of the picture.
    expect(isAnimationExportJob({ ...JOB, format: 'png', state: 'done', productId: 'a'.repeat(32) })).toBe(true);
    expect(isAnimationExportJob({ ...JOB, format: 'jpeg' })).toBe(true);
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

describe('the requests of the compositions', () => {
  const line = { satellite: 'sat-1', productType: 'image-abi', channel: '13', region: 'Full Disk' };
  const range = { from: '2026-11-16T00:00:00Z', to: '2026-11-16T13:00:31Z' };
  const bodies: Record<string, AnimationCompositionRequest> = {
    panels: { kind: 'panels', range, lines: [line, { ...line, channel: '2', label: 'Visible' }], layout: 'side', fps: 6, maxSide: 768, format: 'gif', dwellLastMs: 1000 },
    transition: {
      kind: 'transition',
      range,
      lines: [line, { ...line, channel: '2' }],
      transition: { style: 'wipe', holdMs: 800, transitionMs: 1000 },
      fps: 8,
      maxSide: 768,
      format: 'mp4',
    },
    contactSheet: { kind: 'contactSheet', productIds: ['a'.repeat(32), 'b'.repeat(32)], labels: ['IR', null], maxSide: 768, format: 'png' },
  };

  it.each(Object.keys(bodies))('creates a %s job with POST /api/v1/animations/compositions and the body as given', async (kind) => {
    const fetchMock = answer(202, { ...JOB, state: 'queued', framesDone: 0, format: kind === 'contactSheet' ? 'png' : 'gif' });
    const client = createApiClient({ fetch: fetchMock });
    const body = bodies[kind] as AnimationCompositionRequest;
    await expect(client.createAnimationComposition(body)).resolves.toMatchObject({ id: 'job-1', state: 'queued' });
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe('/api/v1/animations/compositions');
    expect(init?.method).toBe('POST');
    expect(JSON.parse(init?.body as string)).toEqual(body);
    expect((init?.headers as Record<string, string>)['Content-Type']).toBe('application/json');
  });

  it('turns the refusals into errors with their code, status and the member at fault', async () => {
    const refusal = (status: number, code: string, fields?: unknown[]) =>
      answer(status, { error: { code, class: 'x', message: 'refused', requestId: 'req-1', ...(fields !== undefined && { fields }) } });
    const body = bodies['panels'] as AnimationCompositionRequest;
    const invalid = createApiClient({
      fetch: refusal(400, 'image.invalid_export', [{ field: 'lines[1].satellite', code: 'image.invalid_export', message: 'The satellite is empty.' }]),
    });
    const error: unknown = await invalid.createAnimationComposition(body).catch((cause: unknown) => cause);
    expect(error).toBeInstanceOf(ApiClientError);
    expect((error as ApiClientError).fields).toEqual([{ field: 'lines[1].satellite', code: 'image.invalid_export', message: 'The satellite is empty.' }]);
    for (const [status, code] of [[422, 'image.export_unsupported'], [429, 'image.export_busy'], [501, 'image.index_unavailable']] as const) {
      const client = createApiClient({ fetch: refusal(status, code) });
      await expect(client.createAnimationComposition(body)).rejects.toMatchObject({ kind: 'api', status, code });
    }
  });

  it('refuses an answer that is not a job as malformed', async () => {
    const client = createApiClient({ fetch: answer(202, { id: 'job-1' }) });
    await expect(client.createAnimationComposition(bodies['contactSheet'] as AnimationCompositionRequest)).rejects.toMatchObject({ kind: 'malformed' });
  });
});

