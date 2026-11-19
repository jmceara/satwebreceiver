// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { productQueryParams } from '../../api/client';
import { isLatestProducts, isProductFacets } from '../../api/guards';
import type { LatestProduct } from '../../api/types';
import { apiFilters, parseFilters } from '../image-gallery/galleryView';
import { cardKey, withProduct } from '../latest-images/useLatestImages';
import { animationSearch, channelsOf, kindKey, kindsOf, resolveSelection, splitKind } from './series';

function latest(change: Partial<LatestProduct>): LatestProduct {
  return {
    id: 'a'.repeat(32),
    satellite: 'goes-19',
    productType: 'image-abi',
    channel: '13',
    region: 'FD',
    time: '2026-11-19T12:00:00Z',
    status: 'complete',
    width: 5424,
    height: 5424,
    ...change,
  };
}

/** Task 249: the outputs of each rule of automatic enhanced products are a product line of their own. */
describe('a rule of the enhanced products as a product line', () => {
  const original = latest({});
  const fc = latest({ id: 'b'.repeat(32), productType: 'enhanced', channel: null, rule: 'fc' });
  const ir = latest({ id: 'c'.repeat(32), productType: 'enhanced', rule: 'ch13-enhanced' });
  const manual = latest({ id: 'd'.repeat(32), productType: 'enhanced' });

  it('makes each rule a kind of the animation and asks the series of that rule', () => {
    expect(kindKey(fc)).toBe('enhanced#fc');
    expect(kindKey(manual)).toBe('enhanced');
    expect(splitKind('enhanced#fc')).toEqual({ productType: 'enhanced', rule: 'fc' });
    expect(splitKind('image-abi')).toEqual({ productType: 'image-abi', rule: null });
    const items = [original, fc, ir, manual];
    expect(kindsOf(items)).toEqual(['image-abi', 'enhanced#fc', 'enhanced#ch13-enhanced', 'enhanced']);
    expect(channelsOf(items, 'enhanced#fc')).toEqual([null]);
    expect(resolveSelection(items, { productType: 'enhanced#ch13-enhanced', channel: '13', region: 'FD' })).toEqual({
      productType: 'enhanced#ch13-enhanced',
      channel: '13',
      region: 'FD',
    });
    expect(animationSearch(fc)).toContain('productType=enhanced%23fc');
  });

  it('gives each rule its own card in Latest Images', () => {
    expect(cardKey(fc)).not.toBe(cardKey({ ...fc, rule: undefined }));
    expect(cardKey(ir)).not.toBe(cardKey(manual));
    const newer = { ...ir, id: 'e'.repeat(32), time: '2026-11-19T12:10:00Z' };
    const cards = withProduct([original, ir, manual], newer);
    expect(cards.map((card) => card.id)).toEqual([original.id, newer.id, manual.id]);
    expect(isLatestProducts({ satellite: 'goes-19', items: [fc, original] })).toBe(true);
  });

  it('filters the gallery by rule and accepts the facet of the rules', () => {
    const filters = parseFilters(new URLSearchParams('rule=fc&rule=ch13-enhanced&type=enhanced'));
    expect(filters.rule).toEqual(['fc', 'ch13-enhanced']);
    expect(apiFilters(filters).rule).toEqual(['fc', 'ch13-enhanced']);
    expect(productQueryParams({ rule: ['fc'] }).toString()).toBe('rule=fc');
    const facet = { values: [], truncated: false };
    const facets = { satellite: facet, channel: facet, region: facet, type: facet, format: facet, status: facet, earliest: null, latest: null };
    expect(isProductFacets(facets)).toBe(true);
    expect(isProductFacets({ ...facets, rule: { values: [{ value: 'fc', count: 3 }], truncated: false } })).toBe(true);
    expect(isProductFacets({ ...facets, rule: 'fc' })).toBe(false);
  });
});
