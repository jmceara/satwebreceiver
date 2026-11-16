// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { CatalogChannel, CatalogKind, CatalogSatellite } from '../../api/types';
import { findChannel, localized, normalize, searchCatalog } from './catalogSearch';

// Synthetic entries of the shape of GET /api/v1/catalog (the backend contract test is
// crates/swr-api/tests/products.rs); the wording is invented for the tests.
function channel(number: number, shortEn: string, shortPt: string, showsEn: string, showsPt: string, usesEn = '', usesPt = ''): CatalogChannel {
  return {
    described: true,
    id: String(number),
    instrument: 'abi',
    number,
    wavelengthMicrometers: number,
    category: 'infrared',
    shortName: { en: shortEn, 'pt-BR': shortPt },
    shows: { en: showsEn, 'pt-BR': showsPt },
    uses: { en: usesEn || showsEn, 'pt-BR': usesPt || showsPt },
    transmissions: ['hrit'],
    source: 's',
    verifiedOn: '2026-11-16',
    count: 0,
    latest: null,
    carriedByActiveTransmission: true,
  };
}

const kind = (id: string, nameEn: string, namePt: string, descEn: string, descPt: string): CatalogKind => ({
  described: true,
  id,
  name: { en: nameEn, 'pt-BR': namePt },
  description: { en: descEn, 'pt-BR': descPt },
  virtualChannels: [],
  nominalRepeatMinutes: null,
  source: 's',
  verifiedOn: '2026-11-16',
  count: 0,
  latest: null,
});

const SATELLITE: CatalogSatellite = {
  id: 'sat-1',
  name: 'Sat 1',
  activeTransmission: 'hrit',
  channels: [
    channel(7, 'Shortwave', 'Onda curta', 'Fires and hot spots', 'Incêndios (fogo) e pontos quentes'),
    channel(8, 'Upper Water Vapor', 'Vapor d’água alto', 'Jet streams', 'Correntes de jato'),
    channel(13, 'Clean Window', 'Janela limpa', 'Clouds and storms', 'Nuvens e tempestades', 'Water vapor is not this', 'Vapor não é isto'),
    { described: false, id: 'X9', count: 3, latest: null, carriedByActiveTransmission: false },
  ],
  productKinds: [
    kind('image-a', 'Imagery', 'Imagens', 'Pictures of 13 channels', 'Imagens de canais'),
    { described: false, id: 'odd-type', count: 1, latest: null },
  ],
};

const ids = (result: { readonly channels: readonly CatalogChannel[] }) => result.channels.map((c) => c.id);

describe('searchCatalog', () => {
  it('finds a channel by its number, exact first', () => {
    const found = searchCatalog(SATELLITE, '13', 'en');
    expect(ids(found)).toEqual(['13']);
    // A number inside a description finds the kind too, but a kind is never mixed into the channels.
    expect(found.kinds.map((k) => k.id)).toEqual(['image-a']);
  });

  it('finds the Portuguese word with and without the accent, case-insensitively', () => {
    expect(ids(searchCatalog(SATELLITE, 'incêndios', 'pt-BR'))).toEqual(['7']);
    expect(ids(searchCatalog(SATELLITE, 'INCENDIOS', 'pt-BR'))).toEqual(['7']);
    expect(ids(searchCatalog(SATELLITE, 'fogo', 'pt-BR'))).toEqual(['7']);
    expect(ids(searchCatalog(SATELLITE, 'Vapor d’agua', 'pt-BR'))).toEqual(['8']);
  });

  it('matches the English text when the language is Portuguese', () => {
    expect(ids(searchCatalog(SATELLITE, 'fire', 'pt-BR'))).toEqual(['7']);
    expect(ids(searchCatalog(SATELLITE, 'fire', 'en'))).toEqual(['7']);
    // The Portuguese text is not searched in English.
    expect(ids(searchCatalog(SATELLITE, 'fogo', 'en'))).toEqual([]);
  });

  it('ranks the exact id, then the names, then the descriptive texts', () => {
    // "vapor" is in the name of 8, and in the "uses" text of 13: the name comes first.
    expect(ids(searchCatalog(SATELLITE, 'vapor', 'en'))).toEqual(['8', '13']);
    // "13" is the channel itself, and the product kind whose description says it.
    const found = searchCatalog(SATELLITE, '13', 'en');
    expect(found.channels[0]?.id).toBe('13');
  });

  it('finds a value only the index knows by its identifier', () => {
    expect(ids(searchCatalog(SATELLITE, 'x9', 'en'))).toEqual(['X9']);
    expect(searchCatalog(SATELLITE, 'odd', 'en').kinds.map((k) => k.id)).toEqual(['odd-type']);
  });

  it('finds product kinds by name and description', () => {
    expect(searchCatalog(SATELLITE, 'imagery', 'en').kinds.map((k) => k.id)).toEqual(['image-a']);
    expect(searchCatalog(SATELLITE, 'canais', 'pt-BR').kinds.map((k) => k.id)).toEqual(['image-a']);
  });

  it('finds nothing for an empty or blank query, and nothing for an unknown word', () => {
    expect(searchCatalog(SATELLITE, '', 'en')).toEqual({ channels: [], kinds: [] });
    expect(searchCatalog(SATELLITE, '   ', 'en')).toEqual({ channels: [], kinds: [] });
    expect(searchCatalog(SATELLITE, 'zzz', 'en')).toEqual({ channels: [], kinds: [] });
  });
});

describe('helpers', () => {
  it('normalize drops accents and case', () => {
    expect(normalize('  Íncêndio ÃO ')).toBe('incendio ao');
  });

  it('localized falls back to English for an empty text', () => {
    expect(localized({ en: 'a', 'pt-BR': 'b' }, 'pt-BR')).toBe('b');
    expect(localized({ en: 'a', 'pt-BR': ' ' }, 'pt-BR')).toBe('a');
  });

  it('findChannel matches the satellite ignoring case and only describes described channels', () => {
    const catalog = { satellites: [SATELLITE] };
    expect(findChannel(catalog, 'SAT-1', '13')?.number).toBe(13);
    expect(findChannel(catalog, 'sat-1', 'X9')).toBeNull();
    expect(findChannel(catalog, 'sat-2', '13')).toBeNull();
    expect(findChannel(catalog, null, '13')).toBeNull();
    expect(findChannel(null, 'sat-1', '13')).toBeNull();
  });
});
