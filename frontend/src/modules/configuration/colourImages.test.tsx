// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen, within } from '@testing-library/react';
import type { ReactElement } from 'react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';

import type { Measurement, MonitorSnapshot } from '../../api/types';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import type { MonitorServices } from '../dashboard/useMonitor';
import { COLOUR_COUNTERS, ColourImagesPanel } from './ColourImagesPanel';

function measurement(name: string, value: number | null, provenance: Measurement['provenance'] = 'measured'): Measurement {
  return { name, unit: 'count', value, provenance, sampledAt: '2026-11-18T12:00:00Z', thresholds: null };
}

function services(measurements: Measurement[]): MonitorServices {
  const snapshot: MonitorSnapshot = {
    sequence: 1,
    time: '2026-11-18T12:00:00Z',
    degradationLevel: 'normal',
    measurements,
  };
  return {
    api: { getMonitorSnapshot: vi.fn(() => Promise.resolve(snapshot)) },
    socket: { subscribeMonitor: () => () => undefined },
  };
}

const COUNTS = [
  measurement('images.colour.waiting', 2),
  measurement('images.colour.done', 17),
  measurement('images.colour.skipped', 3),
  measurement('images.colour.given_up', 1),
  measurement('images.colour.failed', 0),
  measurement('images.colour.dropped', 4),
];

function wrap(ui: ReactElement, language?: 'en' | 'pt-BR') {
  return (
    <TestProviders language={language}>
      <MemoryRouter>{ui}</MemoryRouter>
    </TestProviders>
  );
}

describe('the colour images panel (easy mode)', () => {
  it('says the mode is off by default and that nothing is made by itself', async () => {
    render(wrap(<ColourImagesPanel settings={{ images: { colourFalseColour: false, colourInfrared: false } }} monitor={services(COUNTS)} />));
    expect(await screen.findByTestId('colour-images-counters')).toBeTruthy();
    expect(screen.getByTestId('colour-images-state').textContent).toContain('Easy mode is off');
  });

  it('names what is on and the regions, from the settings the server holds', async () => {
    render(
      wrap(
        <ColourImagesPanel
          settings={{ images: { colourFalseColour: true, colourInfrared: true, colourRegionFd: true, colourRegionM1: false, colourRegionM2: true } }}
          monitor={services(COUNTS)}
        />,
      ),
    );
    await screen.findByTestId('colour-images-counters');
    const state = screen.getByTestId('colour-images-state').textContent;
    expect(state).toContain('false colour, enhanced infrared');
    expect(state).toContain('FD, M2');
    expect(state).not.toContain('M1');
  });

  it('shows the counters of the runner as the monitor measures them', async () => {
    render(wrap(<ColourImagesPanel settings={{ images: {} }} monitor={services(COUNTS)} />));
    const counters = await screen.findByTestId('colour-images-counters');
    const rows = within(counters).getAllByText(/./).map((node) => node.textContent);
    expect(rows).toContain('Colour images made');
    expect(rows).toContain('17');
    expect(rows).toContain('Jobs dropped because the queue was full');
    expect(rows).toContain('4');
  });

  it('says a counter is not available when the monitor does not provide it, and invents no value', async () => {
    render(wrap(<ColourImagesPanel settings={{ images: {} }} monitor={services([measurement('images.colour.done', null, 'unavailable')])} />));
    const counters = await screen.findByTestId('colour-images-counters');
    expect(within(counters).getAllByText('Not available')).toHaveLength(COLOUR_COUNTERS.length);
  });

  it('states that the map borders are not drawn, that the picture is not a measurement, and links to the manual way', async () => {
    render(wrap(<ColourImagesPanel settings={{ images: {} }} monitor={services(COUNTS)} />));
    await screen.findByTestId('colour-images-counters');
    expect(screen.getByText(/Map borders are not drawn yet/)).toBeTruthy();
    expect(screen.getByText(/not a calibrated measurement/)).toBeTruthy();
    expect(screen.getByRole('link', { name: /Image Enhancement/ }).getAttribute('href')).toBe('/image-enhancement');
  });

  it('is in Brazilian Portuguese too', async () => {
    render(wrap(<ColourImagesPanel settings={{ images: { colourFalseColour: true } }} monitor={services(COUNTS)} />, 'pt-BR'));
    await screen.findByTestId('colour-images-counters');
    expect(screen.getByText('Imagens coloridas (modo fácil)')).toBeTruthy();
    expect(screen.getByText(/fronteiras do mapa ainda não são desenhadas/)).toBeTruthy();
    expect(screen.getByText('Imagens coloridas feitas')).toBeTruthy();
  });

  it('has no accessibility violation in either theme', async () => {
    await expectAccessibleInBothThemes(wrap(<ColourImagesPanel settings={{ images: { colourFalseColour: true } }} monitor={services(COUNTS)} />));
  });
});
