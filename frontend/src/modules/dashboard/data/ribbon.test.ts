// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { FULL, ribbonOf, type StageBox } from './ribbon';

const BOX: StageBox = { x: 100, y: 0, width: 160, height: 340, ribbonTop: 100, exits: [{ x: 110, y: 240, height: 40 }, { x: 110, y: 280, height: 40 }] };

describe('the ribbon of the signal chain', () => {
  it('stays full when nothing left', () => {
    const { body, exits } = ribbonOf(BOX, [], false);
    expect(body).toContain(`L257.0 ${(114 + FULL).toFixed(1)}`);
    expect(exits).toEqual([]);
  });

  it('narrows by the share that left, and each exit is as wide as its share', () => {
    const { body, exits } = ribbonOf(BOX, [{ kind: 'lost', share: 0.25 }, { kind: 'dropped', share: 0.25 }], false);
    expect(body).toContain(`L257.0 ${(114 + FULL / 2).toFixed(1)}`);
    expect(exits.map((exit) => [exit.kind, exit.width, exit.dashed])).toEqual([['lost', 16.5, false], ['dropped', 16.5, false]]);
  });

  it('draws a share that is zero or unknown thin and dashed, and never more than the whole ribbon', () => {
    expect(ribbonOf(BOX, [{ kind: 'dropped', share: null }, { kind: 'lost', share: 0 }], true).exits.map((exit) => [exit.width, exit.dashed])).toEqual([[1.6, true], [1.6, true]]);
    const over = ribbonOf(BOX, [{ kind: 'lost', share: 0.8 }, { kind: 'dropped', share: 0.8 }], false);
    expect(over.body).toContain('L257.0 114.0');
    expect(over.exits.reduce((sum, exit) => sum + exit.width, 0)).toBeCloseTo(FULL);
  });
});
