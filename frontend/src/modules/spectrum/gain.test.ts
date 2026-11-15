// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { draftOfApplied, requestOfDraft } from './gain';

describe('the gain of the spectrum screen', () => {
  it('turns the applied gain of each form into a draft and back into a request', () => {
    expect(requestOfDraft(draftOfApplied({ overallDb: 12.5 }) ?? { mode: 'overall', db: null })).toEqual({ overallDb: 12.5 });
    expect(requestOfDraft(draftOfApplied({ preset: 'linearity', index: 3 }) ?? { mode: 'overall', db: null })).toEqual({
      preset: 'linearity',
      index: 3,
    });
    const stages = draftOfApplied({
      stages: [
        { stage: 'lna', db: 10, index: null },
        { stage: 'vga', db: null, index: 5 },
      ],
    });
    expect(stages === null ? null : requestOfDraft(stages)).toEqual({
      stages: [
        { stage: 'lna', db: 10 },
        { stage: 'vga', index: 5 },
      ],
    });
  });

  it('has no draft without an applied gain and no request while a value is missing', () => {
    expect(draftOfApplied(undefined)).toBeNull();
    expect(requestOfDraft({ mode: 'overall', db: null })).toBeNull();
    expect(requestOfDraft({ mode: 'preset', name: 'linearity', index: null })).toBeNull();
    expect(requestOfDraft({ mode: 'stages', stages: [{ stage: 'lna', unit: 'db', value: null }] })).toBeNull();
  });
});
