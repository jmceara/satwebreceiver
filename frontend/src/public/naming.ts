// SPDX-License-Identifier: GPL-3.0-or-later

import type { PublicGallery, PublicProduct, PublicSelector } from '../api/publicGallery';
import { parseSelector } from '../api/publicGallery';
import type { Translator } from '../i18n/translate';

/** The name of a published selector: the rule's name, "Channel 13", or the title. */
export function selectorName(selector: PublicSelector, t: Translator['t']): string {
  switch (selector.kind) {
    case 'rule':
      return selector.name ?? selector.value;
    case 'channel':
      return t('publicGallery.channel', { channel: selector.value });
    case 'title':
      return selector.value;
    case 'animation':
      return t('publicGallery.animationOf', { name: selector.name ?? selector.value });
  }
}

/** The name of a published product, from the selector it is published under. */
export function productName(product: PublicProduct, gallery: PublicGallery | null, t: Translator['t']): string {
  const published = gallery?.products.find((selector) => selector.selector === product.product);
  if (published !== undefined) return selectorName(published, t);
  const parsed = parseSelector(product.product);
  if (parsed?.kind === 'channel') return t('publicGallery.channel', { channel: parsed.value });
  if (parsed?.kind === 'animation') return t('publicGallery.animationOf', { name: parsed.value });
  return product.title ?? parsed?.value ?? product.product;
}

/** Whether a region is the full disk: the picture is a round Earth on black. */
export function isFullDisk(region: string | null): boolean {
  return region !== null && /^(fd|full[\s_-]*disk)$/i.test(region.trim());
}

/** The time of a product as `HH:MM UTC`. */
export function utcClock(time: string, language: string): string {
  const clock = new Intl.DateTimeFormat(language, { hour: '2-digit', minute: '2-digit', hour12: false, timeZone: 'UTC' }).format(
    Date.parse(time),
  );
  return `${clock} UTC`;
}

/** The UTC day of a product, `YYYY-MM-DD`: the key of its group in the grid. */
export function utcDay(time: string): string {
  return new Date(Date.parse(time)).toISOString().slice(0, 10);
}

/** How long ago `time` was, in the words of the catalog. */
export function ago(time: string, now: number, t: Translator['t']): string {
  const minutes = Math.max(0, Math.floor((now - Date.parse(time)) / 60_000));
  if (minutes < 1) return t('publicGallery.justNow');
  if (minutes < 60) return t('publicGallery.minutesAgo', { count: minutes });
  const hours = Math.round(minutes / 60);
  if (hours < 48) return t('publicGallery.hoursAgo', { count: hours });
  return t('publicGallery.daysAgo', { count: Math.round(hours / 24) });
}

/** The period choices of the grid, in days: 1, 3 and 7 within the window, and the window itself. */
export function periodChoices(maxAgeDays: number): readonly number[] {
  const choices = [1, 3, 7].filter((days) => days <= maxAgeDays);
  if (!choices.includes(maxAgeDays)) choices.push(maxAgeDays);
  return choices;
}

/** The period shown first: the shortest choice that holds the newest image (`0`: none known, the shortest). */
export function autoPeriod(choices: readonly number[], newest: number, now: number): number {
  const fits = choices.find((choice) => newest === 0 || newest >= now - choice * 86_400_000);
  return fits ?? choices[choices.length - 1] ?? 1;
}

/** The ramp a product is marked with: the colours of its kind, not a reading of its table. */
export type ProductLook = 'composite' | 'infrared' | 'water-vapour' | 'rain' | 'grey';

/** The band of a channel of the imagers of GOES-R and Himawari-8/9, which number their sixteen channels the same way. */
function bandOf(channel: number): 'visible' | 'near-infrared' | 'water-vapour' | 'infrared' {
  if (channel <= 3) return 'visible';
  if (channel <= 6) return 'near-infrared';
  return channel >= 8 && channel <= 10 ? 'water-vapour' : 'infrared';
}

function ruleChannel(rule: string): number | null {
  const match = /^ch(\d{1,2})(?!\d)/.exec(rule);
  const channel = match === null ? Number.NaN : Number(match[1]);
  return channel >= 1 && channel <= 16 ? channel : null;
}

/** The look of a selector: a received channel is grey, a rule has the colours of what it makes. */
export function lookOf(selector: string): ProductLook {
  const parsed = parseSelector(selector);
  if (parsed === null || parsed.kind === 'channel' || parsed.kind === 'title') return 'grey';
  if (parsed.value.startsWith('l2-')) return 'rain';
  const channel = ruleChannel(parsed.value);
  if (channel === null) return 'composite';
  const band = bandOf(channel);
  return band === 'water-vapour' ? 'water-vapour' : band === 'infrared' ? 'infrared' : 'grey';
}

const BAND_CODES = { visible: 'VIS', 'near-infrared': 'NIR', 'water-vapour': 'WV', infrared: 'IR' } as const;

/** The short code of a product on its tile, such as `IR13` or `FC`; the full name when it has none. */
export function shortName(product: PublicProduct, name: string): string {
  const parsed = parseSelector(product.product);
  if (parsed === null) return name;
  if (parsed.kind === 'channel') {
    const channel = Number(parsed.value);
    const known = /^(goes-1[6-9]|himawari-[89])$/i.test(product.satellite ?? '') && Number.isInteger(channel) && channel >= 1 && channel <= 16;
    return known ? `${BAND_CODES[bandOf(channel)]}${String(channel).padStart(2, '0')}` : `CH${parsed.value}`;
  }
  if (parsed.kind !== 'rule') return name;
  if (parsed.value === 'fc') return 'FC';
  if (parsed.value.startsWith('l2-')) return parsed.value.slice(3).toUpperCase();
  const channel = /^ch\d{1,2}-enhanced$/.test(parsed.value) ? ruleChannel(parsed.value) : null;
  return channel === null ? name : `${BAND_CODES[bandOf(channel)]}${String(channel).padStart(2, '0')}`;
}

/** The name of a region in the language of the page; a region that is not known keeps its own name. */
export function regionName(region: string, t: Translator['t']): string {
  if (isFullDisk(region)) return t('publicGallery.fullDisk');
  const meso = /^(?:m|meso(?:scale)?[\s_-]*)([12])$/i.exec(region.trim());
  return meso === null ? region : t('publicGallery.mesoscale', { number: meso[1] ?? '' });
}
