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
