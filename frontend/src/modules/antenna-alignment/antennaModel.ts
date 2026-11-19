// SPDX-License-Identifier: GPL-3.0-or-later

/** Antenna types, polarizations, mounts and front-end kinds: the values `antenna.antenna` accepts. */
export const ANTENNA_TYPES = ['dish', 'grid', 'patchHelix', 'other'] as const;
export const POLARIZATIONS = ['linear', 'rhcp', 'lhcp', 'dual'] as const;
export const MOUNTS = ['fixed', 'polar', 'azEl'] as const;
export const FRONT_END_KINDS = ['lna', 'filter', 'cable', 'other'] as const;

export type AntennaType = (typeof ANTENNA_TYPES)[number];
export type Polarization = (typeof POLARIZATIONS)[number];
export type Mount = (typeof MOUNTS)[number];
export type FrontEndKind = (typeof FRONT_END_KINDS)[number];

export interface FrontEndForm {
  readonly kind: FrontEndKind;
  readonly description: string;
}

/** The antenna as the form holds it: numbers are the text the operator typed; a choice may be unset (''). */
export interface AntennaForm {
  readonly type: AntennaType | '';
  readonly diameter: string;
  readonly width: string;
  readonly height: string;
  readonly feed: string;
  readonly polarization: Polarization | '';
  readonly mount: Mount | '';
  readonly frontEnd: readonly FrontEndForm[];
  readonly notes: string;
}

export type AntennaField = 'diameter' | 'width' | 'height' | 'feed' | 'notes' | 'frontEnd';

export const EMPTY_ANTENNA: AntennaForm = {
  type: '',
  diameter: '',
  width: '',
  height: '',
  feed: '',
  polarization: '',
  mount: '',
  frontEnd: [],
  notes: '',
};

/** The limits of the server (`swr-config`), repeated so a mistake is shown before the request. */
export const ANTENNA_LIMITS = {
  textChars: 64,
  notesChars: 500,
  dimensionMin: 0.01,
  dimensionMax: 30,
  frontEndItems: 12,
} as const;

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

const choice = <T extends string>(values: readonly T[], value: unknown): T | '' =>
  typeof value === 'string' && (values as readonly string[]).includes(value) ? (value as T) : '';

/** The form of the `antenna.antenna` object of the configuration (empty when none is stored). */
export function formFromAntenna(antenna: unknown): AntennaForm {
  if (!isRecord(antenna)) return EMPTY_ANTENNA;
  const text = (key: string) => (typeof antenna[key] === 'string' ? antenna[key] : '');
  const number = (key: string) => (typeof antenna[key] === 'number' ? String(antenna[key]) : '');
  const chain = Array.isArray(antenna.frontEnd) ? antenna.frontEnd : [];
  return {
    type: choice(ANTENNA_TYPES, antenna.type),
    diameter: number('diameterM'),
    width: number('widthM'),
    height: number('heightM'),
    feed: text('feed'),
    polarization: choice(POLARIZATIONS, antenna.polarization),
    mount: choice(MOUNTS, antenna.mount),
    frontEnd: chain.filter(isRecord).map((item) => ({
      kind: choice(FRONT_END_KINDS, item.kind) || 'other',
      description: typeof item.description === 'string' ? item.description : '',
    })),
    notes: text('notes'),
  };
}

export type AntennaProblem = 'invalid' | 'tooLong' | 'tooMany';

export type AntennaResult =
  | { readonly ok: true; readonly antenna: Record<string, unknown> }
  | { readonly ok: false; readonly problems: Partial<Record<AntennaField, AntennaProblem>> };

const dimension = (text: string): number | null => {
  const value = Number(text.trim().replace(',', '.'));
  return Number.isFinite(value) && value >= ANTENNA_LIMITS.dimensionMin && value <= ANTENNA_LIMITS.dimensionMax
    ? value
    : null;
};

/** The `antenna.antenna` object for a form, or the problems by field. An empty form is an empty object. */
export function antennaFromForm(form: AntennaForm): AntennaResult {
  const problems: Partial<Record<AntennaField, AntennaProblem>> = {};
  const antenna: Record<string, unknown> = {};
  if (form.type !== '') antenna.type = form.type;
  if (form.polarization !== '') antenna.polarization = form.polarization;
  if (form.mount !== '') antenna.mount = form.mount;
  for (const [field, key, text] of [
    ['diameter', 'diameterM', form.diameter],
    ['width', 'widthM', form.width],
    ['height', 'heightM', form.height],
  ] as const) {
    if (text.trim() === '') continue;
    const value = dimension(text);
    if (value === null) problems[field] = 'invalid';
    else antenna[key] = value;
  }
  const feed = form.feed.trim();
  if (feed.length > ANTENNA_LIMITS.textChars) problems.feed = 'tooLong';
  else if (feed !== '') antenna.feed = feed;
  const notes = form.notes.trim();
  if (notes.length > ANTENNA_LIMITS.notesChars) problems.notes = 'tooLong';
  else if (notes !== '') antenna.notes = notes;
  if (form.frontEnd.length > ANTENNA_LIMITS.frontEndItems) {
    problems.frontEnd = 'tooMany';
  } else if (form.frontEnd.some((item) => item.description.trim().length > ANTENNA_LIMITS.textChars)) {
    problems.frontEnd = 'tooLong';
  } else if (form.frontEnd.length > 0) {
    antenna.frontEnd = form.frontEnd.map((item) => {
      const description = item.description.trim();
      return description === '' ? { kind: item.kind } : { kind: item.kind, description };
    });
  }
  return Object.keys(problems).length > 0 ? { ok: false, problems } : { ok: true, antenna };
}

/** Maps the path the server reports (`antenna.antenna.diameterM`) to a form field. */
export function fieldOfPath(path: string): AntennaField | null {
  const key = path.replace(/^antenna\.antenna\./u, '').split('.')[0];
  switch (key) {
    case 'diameterM':
      return 'diameter';
    case 'widthM':
      return 'width';
    case 'heightM':
      return 'height';
    case 'feed':
    case 'notes':
    case 'frontEnd':
      return key;
    default:
      return null;
  }
}

/** Whether the stored record has anything in it. */
export function isRegistered(antenna: unknown): boolean {
  return isRecord(antenna) && Object.keys(antenna).length > 0;
}

/** The speed of light, in meters per second. */
const SPEED_OF_LIGHT = 299_792_458;

/**
 * The factor of the half-power beamwidth of a parabolic dish: `HPBW ≈ 70 · λ / D` degrees. 70 is the
 * usual figure for a dish with a typical feed illumination; real values lie roughly between 65 and 75.
 */
export const BEAMWIDTH_FACTOR = 70;

/** The frequency the beamwidth is shown for until the operator changes it: GOES-R HRIT, 1694.1 MHz. */
export const DEFAULT_BEAMWIDTH_MHZ = 1694.1;

/**
 * The estimated half-power beamwidth, in degrees, of a dish of `diameterM` meters at `frequencyMhz`, or
 * `null` when an input is not a positive number. An estimate: it ignores the feed, the blockage and the surface.
 */
export function estimateBeamwidthDeg(diameterM: number, frequencyMhz: number): number | null {
  if (!(diameterM > 0) || !(frequencyMhz > 0) || !Number.isFinite(diameterM) || !Number.isFinite(frequencyMhz)) {
    return null;
  }
  const wavelength = SPEED_OF_LIGHT / (frequencyMhz * 1e6);
  return (BEAMWIDTH_FACTOR * wavelength) / diameterM;
}
