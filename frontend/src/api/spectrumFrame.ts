// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Decoder of the binary spectrum frame (`docs/modules/swr-api.md#spectrum-frames`, format versions 1 to 3):
 * the 20-byte header of every binary frame (`docs/architecture/api-conventions.md#binary-frames`)
 * followed by the spectrum header (52 bytes in version 1, 56 in version 2, which adds the noise floor
 * estimate, 88 in version 3, which adds the signal quality block) and one byte of quantized power per bin.
 */

/** Newest version of the binary format; the decoder also reads versions 1 (no noise floor) and 2 (no quality block). */
export const FRAME_VERSION = 3;
const FIRST_VERSION = 1;
/** Payload kind of a spectrum frame. */
export const KIND_SPECTRUM = 1;
/** Bytes of the header of every binary frame. */
export const FRAME_HEADER_BYTES = 20;
/** Bytes before the first bin of a version 3 frame (version 2: 76, version 1: 72). */
export const SPECTRUM_HEADER_BYTES = 108;
const SPECTRUM_HEADER_BYTES_V2 = 76;
const SPECTRUM_HEADER_BYTES_V1 = 72;

/** Bit 0 of the flags: samples were lost, the device was retuned or the FFT reconfigured. */
const FLAG_DISCONTINUITY = 1;
/** Bit 1 of the flags (version 3): the quality block holds a measurement. */
const FLAG_QUALITY = 2;

/** The indicator of the signal quality, from the spectrum only. */
export type QualityLevel = 'none' | 'weak' | 'usable' | 'good';
const LEVELS: readonly QualityLevel[] = ['none', 'weak', 'usable', 'good'];

/**
 * The measurement of the selected band on one frame (task 055). Every value is calculated from the
 * spectrum; none is a hardware measurement.
 */
export interface FrameQuality {
  /** The band measured: the one selected, cut to the span and to whole FFT bins. */
  readonly bandCenterHz: number;
  readonly bandwidthHz: number;
  /** Power of everything in the band, dBFS. */
  readonly channelPowerDbfs: number;
  /** Noise power in the band bandwidth, dBFS. */
  readonly noisePowerDbfs: number;
  /** Noise power density, dBFS per hertz. */
  readonly noiseDensityDbfsHz: number;
  /** Signal power over noise power in the band, dB. */
  readonly snrDb: number;
  /** Width holding 99 % of the signal power; `null` when the SNR is too low to tell. */
  readonly occupiedBandwidthHz: number | null;
  readonly level: QualityLevel;
}

export interface SpectrumFrame {
  /** `binaryId` the server gave the subscription. */
  readonly binaryId: number;
  /** Sequence of the binary frame on this connection. */
  readonly seq: number;
  /** Frames the server replaced before this one reached the client. */
  readonly dropped: number;
  /** Center frequency of the device, hertz. */
  readonly centerHz: number;
  /** Span, hertz: the sample rate. The bins cover the center plus or minus half of it. */
  readonly spanHz: number;
  /** Capture time, microseconds since the Unix epoch. */
  readonly captureMicros: number;
  /** Sequence of the frame in the spectrum tap. */
  readonly spectrumSeq: number;
  /** Bins of the FFT the frame was reduced from. */
  readonly fftBins: number;
  /** Level of the value 0, dBFS. */
  readonly floorDb: number;
  /** Decibels per step of the value. */
  readonly stepDb: number;
  /** Samples were lost, the device retuned or the FFT reconfigured just before this frame. */
  readonly discontinuity: boolean;
  /** Noise floor estimate of the full-resolution spectrum, dBFS; `null` in a version 1 frame. */
  readonly noiseFloorDb: number | null;
  /** Measurement of the selected quality band; `null` without a band, when it cannot be measured, or in a version 1 or 2 frame. */
  readonly quality: FrameQuality | null;
  /** One byte per bin, ascending frequency: `dBFS = floorDb + value * stepDb`. A view, not a copy. */
  readonly bins: Uint8Array;
}

function readQuality(view: DataView): FrameQuality | null {
  const level = LEVELS[view.getUint8(69)];
  if ((view.getUint8(68) & FLAG_QUALITY) === 0 || level === undefined) return null;
  const values = [76, 84, 88, 92, 96, 100].map((at) => (at === 76 ? view.getFloat64(at, true) : view.getFloat32(at, true)));
  if (!values.every(Number.isFinite)) return null;
  const occupied = view.getFloat32(104, true);
  return {
    bandCenterHz: values[0] ?? 0,
    bandwidthHz: values[1] ?? 0,
    channelPowerDbfs: values[2] ?? 0,
    noisePowerDbfs: values[3] ?? 0,
    noiseDensityDbfsHz: values[4] ?? 0,
    snrDb: values[5] ?? 0,
    occupiedBandwidthHz: Number.isFinite(occupied) ? occupied : null,
    level,
  };
}

/** What the first bytes of a binary message say, without reading the rest. */
export function peekBinaryId(buffer: ArrayBuffer): number | null {
  if (buffer.byteLength < FRAME_HEADER_BYTES) return null;
  return new DataView(buffer).getUint16(2, true);
}

/**
 * Decodes one message. Returns `null` for a message that is not a spectrum frame of version 1 to 3 or
 * whose length does not match its bin count: a damaged frame is dropped, never drawn.
 */
export function decodeSpectrumFrame(buffer: ArrayBuffer): SpectrumFrame | null {
  if (buffer.byteLength < SPECTRUM_HEADER_BYTES_V1) return null;
  const view = new DataView(buffer);
  const version = view.getUint8(0);
  if (version < FIRST_VERSION || version > FRAME_VERSION || view.getUint8(1) !== KIND_SPECTRUM) return null;
  const headerBytes =
    version === FRAME_VERSION ? SPECTRUM_HEADER_BYTES : version === 2 ? SPECTRUM_HEADER_BYTES_V2 : SPECTRUM_HEADER_BYTES_V1;
  const bins = view.getUint32(52, true);
  if (bins === 0 || buffer.byteLength !== headerBytes + bins) return null;
  const noiseFloor = version >= 2 ? view.getFloat32(72, true) : Number.NaN;
  const centerHz = view.getFloat64(20, true);
  const spanHz = view.getFloat64(28, true);
  const stepDb = view.getFloat32(64, true);
  if (!Number.isFinite(centerHz) || !Number.isFinite(spanHz) || spanHz <= 0 || !(stepDb > 0)) return null;
  return {
    binaryId: view.getUint16(2, true),
    seq: view.getUint32(4, true),
    dropped: view.getUint32(16, true),
    centerHz,
    spanHz,
    captureMicros: Number(view.getBigUint64(36, true)),
    spectrumSeq: Number(view.getBigUint64(44, true)),
    fftBins: view.getUint32(56, true),
    floorDb: view.getFloat32(60, true),
    stepDb,
    discontinuity: (view.getUint8(68) & FLAG_DISCONTINUITY) !== 0,
    noiseFloorDb: Number.isFinite(noiseFloor) ? noiseFloor : null,
    quality: version === FRAME_VERSION ? readQuality(view) : null,
    bins: new Uint8Array(buffer, headerBytes, bins),
  };
}

/** Level, dBFS, of one quantized value. */
export function binLevelDb(frame: Pick<SpectrumFrame, 'floorDb' | 'stepDb'>, value: number): number {
  return frame.floorDb + value * frame.stepDb;
}

/**
 * Frequency, hertz, of bin `index` of the frame: the frequency of the source FFT bins it stands for
 * (their middle), so the DC bin of an unreduced frame is exactly at the center.
 */
export function binFrequencyHz(
  frame: Pick<SpectrumFrame, 'centerHz' | 'spanHz' | 'fftBins'> & { readonly bins: { readonly length: number } },
  index: number,
): number {
  const count = frame.bins.length;
  const fft = Math.max(frame.fftBins, count);
  return frame.centerHz + ((index + 0.5) / count - 0.5) * frame.spanHz - (0.5 * frame.spanHz) / fft;
}

/** Largest level of the frame, dBFS. */
export function peakDb(frame: SpectrumFrame): number {
  let max = 0;
  for (let i = 0; i < frame.bins.length; i += 1) {
    const value = frame.bins[i] ?? 0;
    if (value > max) max = value;
  }
  return binLevelDb(frame, max);
}
