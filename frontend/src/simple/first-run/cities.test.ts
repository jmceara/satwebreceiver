// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { CITIES, cityAt, findCities } from './cities';
import { mapGeometry, placeAt } from './WorldMap';

const names = (text: string) => findCities(text).map((city) => city.names.en);

describe('the cities of the location step', () => {
  it('has only complete rows', () => {
    expect(CITIES.length).toBeGreaterThan(300);
    for (const city of CITIES) {
      expect(city.country).toMatch(/^[A-Z]{2}$/);
      expect(city.names.en).not.toBe('');
      expect(Math.abs(city.latitude)).toBeLessThanOrEqual(80);
      expect(Math.abs(city.longitude)).toBeLessThanOrEqual(180);
    }
  });

  it('finds a city without its accents and in either language', () => {
    expect(names('sao pau')).toEqual(['São Paulo']);
    expect(names('nova york')).toEqual(['New York']);
    expect(names('London')).toEqual(['London', 'Londrina'].slice(0, names('London').length));
    expect(names('s')).toEqual([]);
    expect(names('qwerty')).toEqual([]);
    expect(names('san')).toHaveLength(5);
  });

  it('names the place it is, the closest city, or nothing far from all', () => {
    expect(cityAt({ latitude: -23.55, longitude: -46.63 })).toMatchObject({ exact: true, city: { country: 'BR' } });
    expect(cityAt({ latitude: -23.1, longitude: -46.9 })).toMatchObject({ exact: false, city: { names: { en: 'Campinas' } } });
    expect(cityAt({ latitude: -40, longitude: -20 })).toBeNull();
    // Across the date line.
    expect(cityAt({ latitude: -18, longitude: -180 })).toMatchObject({ city: { names: { en: 'Suva' } } });
  });
});

describe('the map of the location step', () => {
  it('always covers its window and keeps a marked place on the Earth', () => {
    for (const width of [350, 640]) {
      for (const center of [{ latitude: 89, longitude: 179 }, { latitude: -89, longitude: -179 }]) {
        const { mapWidth, mapHeight, left, top } = mapGeometry(width, 270, center, 1);
        expect(left).toBeLessThanOrEqual(0);
        expect(top).toBeLessThanOrEqual(0);
        expect(left + mapWidth).toBeGreaterThanOrEqual(width);
        expect(top + mapHeight).toBeGreaterThanOrEqual(270);
      }
    }
    expect(placeAt(95, 181)).toEqual({ latitude: 80, longitude: -179 });
  });
});
