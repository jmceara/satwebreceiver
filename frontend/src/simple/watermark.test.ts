// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { markedWith, readMark } from './watermark';

const plain = { scope: 'off', mode: 'text', text: { content: '', colour: '#ffffff', size: 0 }, repeat: { enabled: false }, placement: { x: 0.66, y: 0.91, width: 0.32, height: 0.07, anchor: 'bottomRight' } };

describe('the watermark of the Simple mode', () => {
  it('writes a name and the time in a corner and reads it back', () => {
    const made = markedWith(plain, { ...readMark(plain), on: true, name: 'Roof {1}', corner: 'topLeft', size: 'large' });
    expect(made).toMatchObject({ scope: 'all', text: { content: 'Roof {{1}}\n{time}', colour: '#ffffff', size: 0.048 }, placement: { anchor: 'topLeft' } });
    expect(readMark(made)).toEqual({ on: true, advanced: false, name: 'Roof {1}', when: true, corner: 'topLeft', size: 'large' });
  });

  it('only turns on and off a mark made in the Advanced mode', () => {
    const made = { ...plain, scope: 'publicGallery', mode: 'textAndLogo', logo: { file: 'logo-0123456789abcdef.png' } };
    const mark = readMark(made);
    expect(mark.advanced).toBe(true);
    expect(markedWith(made, mark)).toEqual(made);
    expect(markedWith(made, { ...mark, on: false })).toEqual({ ...made, scope: 'off' });
    expect(markedWith({ ...made, scope: 'off' }, { ...mark, on: true })).toEqual({ ...made, scope: 'all' });
  });
});
