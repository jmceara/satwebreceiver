// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { formatDate, formatDateTime, formatNumber } from './format';

const INSTANT = new Date('2026-11-11T14:05:09Z');

describe('formatNumber', () => {
  it('follows the language', () => {
    expect(formatNumber('en', 1234567.891, { maximumFractionDigits: 2 })).toBe('1,234,567.89');
    expect(formatNumber('pt-BR', 1234567.891, { maximumFractionDigits: 2 })).toBe('1.234.567,89');
  });

  it('formats frequencies with the unit given by the caller', () => {
    expect(formatNumber('en', 137.1, { minimumFractionDigits: 3 })).toBe('137.100');
    expect(formatNumber('pt-BR', 137.1, { minimumFractionDigits: 3 })).toBe('137,100');
  });
});

describe('formatDateTime', () => {
  it('shows the UTC reference explicitly', () => {
    const en = formatDateTime('en', INSTANT, 'utc');
    expect(en).toContain('14:05:09');
    expect(en).toContain('UTC');
    expect(en).toContain('Nov');
    const pt = formatDateTime('pt-BR', INSTANT, 'utc');
    expect(pt).toContain('14:05:09');
    expect(pt).toContain('UTC');
    expect(pt).toContain('nov');
  });

  it('shows the zone of the local clock, converted', () => {
    const local = formatDateTime('en', INSTANT, 'local', 'America/Sao_Paulo');
    expect(local).toContain('11:05:09');
    expect(local).toMatch(/GMT-3|BRT/);
    expect(local).not.toContain('UTC');
  });

  it('does not depend on the zone of the browser when UTC is asked', () => {
    expect(formatDateTime('en', INSTANT, 'utc', 'Asia/Tokyo')).toContain('14:05:09');
  });

  it('accepts a timestamp in milliseconds', () => {
    expect(formatDateTime('en', INSTANT.getTime(), 'utc')).toContain('14:05:09');
  });
});

describe('formatDate', () => {
  it('shows the day with the reference and no time of day', () => {
    const text = formatDate('en', INSTANT, 'utc');
    expect(text).toContain('2026');
    expect(text).toContain('UTC');
    expect(text).not.toContain('14:05');
  });

  it('follows the language and the local zone near midnight', () => {
    const late = new Date('2026-11-11T02:30:00Z');
    expect(formatDate('en', late, 'local', 'America/Sao_Paulo')).toContain('10');
    expect(formatDate('pt-BR', late, 'utc')).toContain('11');
  });
});
