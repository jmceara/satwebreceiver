// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { encodeFrame, toneBins } from '../test/spectrumFixtures';
import {
  binFrequencyHz,
  binLevelDb,
  decodeSpectrumFrame,
  peakDb,
  peekBinaryId,
  SPECTRUM_HEADER_BYTES,
} from './spectrumFrame';

describe('decodeSpectrumFrame', () => {
  it('reads every field of a frame the way the server writes it', () => {
    const bins = toneBins(8, 3, -20);
    const frame = decodeSpectrumFrame(
      encodeFrame({
        binaryId: 7,
        seq: 41,
        dropped: 2,
        centerHz: 137_912_500,
        spanHz: 2_400_000,
        captureMicros: 1_700_000_123_456_789,
        spectrumSeq: 99,
        fftBins: 2048,
        flags: 1,
        bins,
      }),
    );
    expect(frame).not.toBeNull();
    expect(frame?.binaryId).toBe(7);
    expect(frame?.seq).toBe(41);
    expect(frame?.dropped).toBe(2);
    expect(frame?.centerHz).toBe(137_912_500);
    expect(frame?.spanHz).toBe(2_400_000);
    expect(frame?.captureMicros).toBe(1_700_000_123_456_789);
    expect(frame?.spectrumSeq).toBe(99);
    expect(frame?.fftBins).toBe(2048);
    expect(frame?.floorDb).toBe(-120);
    expect(frame?.stepDb).toBe(0.5);
    expect(frame?.discontinuity).toBe(true);
    expect(Array.from(frame?.bins ?? [])).toEqual(bins);
  });

  it('does not copy the bins: they are a view of the message', () => {
    const buffer = encodeFrame({ bins: [1, 2, 3, 4] });
    const frame = decodeSpectrumFrame(buffer);
    expect(frame?.bins.buffer).toBe(buffer);
    expect(frame?.bins.byteOffset).toBe(SPECTRUM_HEADER_BYTES);
  });

  it('maps a quantized value to dBFS with the floor and the step of the frame', () => {
    const frame = decodeSpectrumFrame(encodeFrame({ bins: [0, 100, 240], floorDb: -120, stepDb: 0.5 }));
    expect(frame).not.toBeNull();
    if (frame === null) return;
    expect(binLevelDb(frame, 0)).toBe(-120);
    expect(binLevelDb(frame, 100)).toBe(-70);
    expect(peakDb(frame)).toBe(0);
  });

  it('drops what is not a frame it can read: another version, another kind, a damaged length', () => {
    const good = encodeFrame({ bins: [1, 2, 3] });
    const version = new Uint8Array(good.slice(0));
    version[0] = 3;
    expect(decodeSpectrumFrame(version.buffer)).toBeNull();
    const kind = new Uint8Array(good.slice(0));
    kind[1] = 9;
    expect(decodeSpectrumFrame(kind.buffer)).toBeNull();
    expect(decodeSpectrumFrame(good.slice(0, good.byteLength - 1))).toBeNull();
    expect(decodeSpectrumFrame(new ArrayBuffer(10))).toBeNull();
    expect(decodeSpectrumFrame(encodeFrame({ bins: [] }))).toBeNull();
    expect(decodeSpectrumFrame(encodeFrame({ bins: [1], spanHz: 0 }))).toBeNull();
  });

  it('reads the noise floor of a version 2 frame and the bins that follow it', () => {
    const frame = decodeSpectrumFrame(encodeFrame({ bins: [10, 20, 30], noiseFloorDb: -87.5 }));
    expect(frame?.noiseFloorDb).toBe(-87.5);
    expect(Array.from(frame?.bins ?? [])).toEqual([10, 20, 30]);
  });

  it('still reads a version 1 frame, which has no noise floor', () => {
    const frame = decodeSpectrumFrame(encodeFrame({ version: 1, bins: [10, 20, 30], seq: 5 }));
    expect(frame).not.toBeNull();
    expect(frame?.noiseFloorDb).toBeNull();
    expect(frame?.seq).toBe(5);
    expect(Array.from(frame?.bins ?? [])).toEqual([10, 20, 30]);
  });

  it('refuses a version it does not know, and a version 2 header cut to the version 1 length', () => {
    const unknown = encodeFrame({ bins: [1, 2] });
    new DataView(unknown).setUint8(0, 3);
    expect(decodeSpectrumFrame(unknown)).toBeNull();
    const v1 = encodeFrame({ version: 1, bins: [1, 2] });
    new DataView(v1).setUint8(0, 2);
    expect(decodeSpectrumFrame(v1)).toBeNull();
    const zero = encodeFrame({ bins: [1] });
    new DataView(zero).setUint8(0, 0);
    expect(decodeSpectrumFrame(zero)).toBeNull();
  });

  it('reads the binary id without decoding the rest', () => {
    expect(peekBinaryId(encodeFrame({ binaryId: 513, bins: [1] }))).toBe(513);
    expect(peekBinaryId(new ArrayBuffer(4))).toBeNull();
  });
});

describe('binFrequencyHz', () => {
  it('puts the DC bin of an unreduced frame at the center', () => {
    const frame = decodeSpectrumFrame(encodeFrame({ bins: new Array<number>(8).fill(0), centerHz: 100_000_000, spanHz: 8_000 }));
    expect(frame).not.toBeNull();
    if (frame === null) return;
    expect(binFrequencyHz(frame, 4)).toBe(100_000_000);
    expect(binFrequencyHz(frame, 0)).toBe(100_000_000 - 4_000);
    expect(binFrequencyHz(frame, 7)).toBe(100_000_000 + 3_000);
  });

  it('puts a reduced bin at the middle of the FFT bins it covers', () => {
    // 8 FFT bins of 1 kHz reduced to 4: output bin 0 covers FFT bins 0 and 1, whose middle is 0.5 bin up.
    const frame = decodeSpectrumFrame(
      encodeFrame({ bins: [0, 0, 0, 0], fftBins: 8, centerHz: 100_000_000, spanHz: 8_000 }),
    );
    expect(frame).not.toBeNull();
    if (frame === null) return;
    expect(binFrequencyHz(frame, 0)).toBe(100_000_000 - 4_000 + 500);
    expect(binFrequencyHz(frame, 3)).toBe(100_000_000 - 4_000 + 6_500);
  });
});
