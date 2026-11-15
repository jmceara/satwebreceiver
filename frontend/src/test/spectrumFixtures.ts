// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Builds a binary spectrum frame as the server writes it (docs/modules/swr-api.md#spectrum-frames,
 * version 1), so the tests of the decoder, the socket client and the screen read the same bytes.
 */

export interface FrameSpec {
  readonly binaryId?: number;
  readonly seq?: number;
  readonly dropped?: number;
  readonly centerHz?: number;
  readonly spanHz?: number;
  readonly captureMicros?: number;
  readonly spectrumSeq?: number;
  readonly fftBins?: number;
  readonly floorDb?: number;
  readonly stepDb?: number;
  readonly flags?: number;
  /** One quantized value per bin. */
  readonly bins: readonly number[];
}

export function encodeFrame(spec: FrameSpec): ArrayBuffer {
  const buffer = new ArrayBuffer(72 + spec.bins.length);
  const view = new DataView(buffer);
  view.setUint8(0, 1);
  view.setUint8(1, 1);
  view.setUint16(2, spec.binaryId ?? 1, true);
  view.setUint32(4, spec.seq ?? 0, true);
  view.setBigUint64(8, 1_700_000_000_000n, true);
  view.setUint32(16, spec.dropped ?? 0, true);
  view.setFloat64(20, spec.centerHz ?? 137_500_000, true);
  view.setFloat64(28, spec.spanHz ?? 2_400_000, true);
  view.setBigUint64(36, BigInt(spec.captureMicros ?? 1_700_000_000_000_000), true);
  view.setBigUint64(44, BigInt(spec.spectrumSeq ?? 0), true);
  view.setUint32(52, spec.bins.length, true);
  view.setUint32(56, spec.fftBins ?? spec.bins.length, true);
  view.setFloat32(60, spec.floorDb ?? -120, true);
  view.setFloat32(64, spec.stepDb ?? 0.5, true);
  view.setUint8(68, spec.flags ?? 0);
  new Uint8Array(buffer, 72).set(spec.bins);
  return buffer;
}

/** The quantized value of a level, dBFS, with the default floor and step. */
export function quantize(levelDb: number): number {
  return Math.round((levelDb + 120) / 0.5);
}

/** A flat noise floor at `floorLevelDb` with one tone of `toneLevelDb` at `toneBin`. */
export function toneBins(count: number, toneBin: number, toneLevelDb: number, floorLevelDb = -80): number[] {
  return Array.from({ length: count }, (_, index) => quantize(index === toneBin ? toneLevelDb : floorLevelDb));
}
