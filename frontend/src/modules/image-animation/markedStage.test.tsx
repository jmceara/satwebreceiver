// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it } from 'vitest';

import { isAnimationExportJob } from '../../api/guards';
import type { AnimationExportJob } from '../../api/types';
import { TestProviders } from '../../test/providers';
import { JobPanel } from './JobPanel';

const JOB: AnimationExportJob = {
  id: 'job-1',
  state: 'running',
  format: 'gif',
  framesDone: 0,
  framesTotal: 24,
  framesSkipped: 0,
  productId: null,
  error: null,
  queuedAt: '2026-12-23T13:00:00Z',
};

const PRODUCT = 'a'.repeat(32);

function show(job: AnimationExportJob, language: 'en' | 'pt-BR' = 'en') {
  return render(
    <TestProviders language={language}>
      <MemoryRouter>
        <JobPanel job={job} cancelling={false} scope="export" />
      </MemoryRouter>
    </TestProviders>,
  );
}

describe('the second stage of an animation job (the copy with the watermark)', () => {
  it('is told while the copy is made, instead of the first stage state', () => {
    show({ ...JOB, marked: 'encoding' });
    expect(screen.getByText('Making the copy with the watermark (second stage)…')).toHaveClass('export-state');
  });

  it('says the copy was made when the job is done', () => {
    show({ ...JOB, state: 'done', framesDone: 24, productId: PRODUCT, marked: 'made' });
    expect(screen.getByText('The copy with the watermark was made too.')).toBeInTheDocument();
  });

  it('warns, with the reason, when the animation is stored without its copy', () => {
    show({ ...JOB, state: 'done', framesDone: 24, productId: PRODUCT, marked: 'failed', markedError: 'the encoder stopped' });
    expect(screen.getByText('The copy with the watermark was not made')).toBeInTheDocument();
    expect(screen.getByText(/does not show it until it is marked/)).toBeInTheDocument();
    expect(screen.getByText('Detail: the encoder stopped')).toBeInTheDocument();
    // The original is still offered.
    expect(screen.getByRole('link', { name: /Download the/ })).toBeInTheDocument();
  });

  it('says nothing when no watermark covered the job', () => {
    show({ ...JOB, state: 'done', framesDone: 24, productId: PRODUCT, marked: 'notAsked' });
    expect(screen.queryByText(/watermark/i)).not.toBeInTheDocument();
  });

  it('is translated', () => {
    show({ ...JOB, marked: 'encoding' }, 'pt-BR');
    expect(screen.getByText("Fazendo a cópia com a marca d'água (segunda etapa)…")).toHaveClass('export-state');
  });

  it('is accepted by the guard with or without the two members, and refused when they are wrong', () => {
    expect(isAnimationExportJob(JOB)).toBe(true);
    expect(isAnimationExportJob({ ...JOB, marked: 'encoding', markedError: null })).toBe(true);
    expect(isAnimationExportJob({ ...JOB, marked: 'failed', markedError: 'x' })).toBe(true);
    expect(isAnimationExportJob({ ...JOB, marked: 'half' })).toBe(false);
    expect(isAnimationExportJob({ ...JOB, markedError: 4 })).toBe(false);
  });
});
