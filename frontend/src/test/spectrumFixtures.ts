// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Builds a binary spectrum frame as the server writes it (docs/modules/swr-api.md#spectrum-frames,
 * version 3, or an older one on request), so the tests of the decoder, the socket client and the screen read the same bytes.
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
  /** Format version written (default 2: with the noise floor; 3 adds the quality block). */
  readonly version?: 1 | 2 | 3;
  /** Noise floor estimate of a version 2 or 3 frame, dBFS (default -90). */
  readonly noiseFloorDb?: number;
  /** Quality block of a version 3 frame; without it the frame has no measurement. */
  readonly quality?: {
    readonly level: 0 | 1 | 2 | 3;
    readonly bandCenterHz: number;
    readonly bandwidthHz: number;
    readonly channelPowerDbfs: number;
    readonly noisePowerDbfs: number;
    readonly noiseDensityDbfsHz: number;
    readonly snrDb: number;
    /** `null` is carried as not a number. */
    readonly occupiedBandwidthHz: number | null;
  };
  /** One quantized value per bin. */
  readonly bins: readonly number[];
}

export function encodeFrame(spec: FrameSpec): ArrayBuffer {
  const version = spec.version ?? 2;
  const headerBytes = version === 3 ? 108 : version === 2 ? 76 : 72;
  const buffer = new ArrayBuffer(headerBytes + spec.bins.length);
  const view = new DataView(buffer);
  view.setUint8(0, version);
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
  const quality = version === 3 ? spec.quality : undefined;
  view.setUint8(68, (spec.flags ?? 0) | (quality === undefined ? 0 : 2));
  if (version >= 2) view.setFloat32(72, spec.noiseFloorDb ?? -90, true);
  if (quality !== undefined) {
    view.setUint8(69, quality.level);
    view.setFloat64(76, quality.bandCenterHz, true);
    view.setFloat32(84, quality.bandwidthHz, true);
    view.setFloat32(88, quality.channelPowerDbfs, true);
    view.setFloat32(92, quality.noisePowerDbfs, true);
    view.setFloat32(96, quality.noiseDensityDbfsHz, true);
    view.setFloat32(100, quality.snrDb, true);
    view.setFloat32(104, quality.occupiedBandwidthHz ?? Number.NaN, true);
  }
  new Uint8Array(buffer, headerBytes).set(spec.bins);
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
