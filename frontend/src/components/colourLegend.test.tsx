// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import type { LegendBar } from '../api/enhancement';
import styles from '../styles/components/legend.css?raw';
import { TestProviders } from '../test/providers';
import { expectAccessibleInBothThemes } from '../test/themes';
import { barBackground, ColourLegend } from './ColourLegend';

/** The legend of the Goestools channel 13 gradient as the server sends it: a hard step at 238 K, 237.999 and 238 K a thousandth apart. */
const CHANNEL_13: LegendBar = {
  unit: 'K',
  kelvin: true,
  stops: [
    { position: 0, color: '#ffffff', alpha: 255 },
    { position: 0.3871, color: '#00ffff', alpha: 255 },
    { position: 0.38710645, color: '#b9b9b9', alpha: 255 },
    { position: 1, color: '#000000', alpha: 255 },
  ],
  ticks: [
    { text: '200', celsius: '-73', position: 0.1419, hardStep: false },
    { text: '238', celsius: '-35', position: 0.3871, hardStep: true },
    { text: '300', celsius: '27', position: 0.7871, hardStep: false },
  ],
};

const FACTS = { satellite: 'goes-19', product: 'image-abi', region: 'Full Disk', time: '2026-11-19 12:00 UTC', channel: 'C13' };

function legend(language?: 'pt-BR', props: Partial<Parameters<typeof ColourLegend>[0]> = {}) {
  return (
    <TestProviders language={language}>
      <ColourLegend legend={CHANNEL_13} facts={FACTS} {...props} />
    </TestProviders>
  );
}

describe('ColourLegend', () => {
  it('shows the caption and every tick as text, with degrees Celsius for kelvin', () => {
    render(legend());
    expect(screen.getByText('goes-19 · image-abi · Full Disk · 2026-11-19 12:00 UTC')).toBeInTheDocument();
    // The accessible name of a tick carries the value, the unit and the Celsius value: not colour alone.
    expect(screen.getByText('200 K (-73 °C)')).toBeInTheDocument();
    expect(screen.getByText('238 K (-35 °C)')).toBeInTheDocument();
    expect(screen.getByRole('figure', { name: 'Colour legend' })).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Colour scale in K' })).toBeInTheDocument();
  });

  it('says the hard step in words', () => {
    render(legend());
    expect(screen.getByText('The colours change abruptly at 238 K.')).toBeInTheDocument();
  });

  it('lists the caption fields for a screen reader', () => {
    render(legend());
    expect(screen.getByText('Satellite')).toBeInTheDocument();
    expect(screen.getByText('Channel')).toBeInTheDocument();
    expect(screen.getByText('C13')).toBeInTheDocument();
  });

  it('is localised', () => {
    render(legend('pt-BR'));
    expect(screen.getByRole('figure', { name: 'Legenda de cores' })).toBeInTheDocument();
    expect(screen.getByText('As cores mudam bruscamente em 238 K.')).toBeInTheDocument();
    expect(screen.getByText('Satélite')).toBeInTheDocument();
  });

  it('draws the bar from the stops of the server, with the hard step as two stops at the same place', () => {
    const { container } = render(legend());
    const bar = container.querySelector<HTMLElement>('.colour-legend-bar');
    expect(bar).not.toBeNull();
    expect(bar?.getAttribute('aria-hidden')).toBe('true');
    const css = barBackground(CHANNEL_13);
    expect(css).toBe(
      'linear-gradient(to right, #ffffff 0.0000%, #00ffff 38.7100%, #b9b9b9 38.7106%, #000000 100.0000%)',
    );
  });

  it('keeps a transparent colour transparent in the bar', () => {
    const css = barBackground({ ...CHANNEL_13, stops: [{ position: 0, color: '#ff0000', alpha: 0 }, { position: 1, color: '#ff0000', alpha: 255 }] });
    expect(css).toContain('rgb(255 0 0 / 0.000) 0.0000%');
    expect(css).toContain('#ff0000 100.0000%');
  });

  it('reads counts when the colours stand for counts, and has no Celsius row', () => {
    render(
      <TestProviders>
        <ColourLegend
          legend={{ unit: '', kelvin: false, stops: CHANNEL_13.stops, ticks: [{ text: '128', celsius: null, position: 0.5, hardStep: false }] }}
          facts={{}}
        />
      </TestProviders>,
    );
    expect(screen.getByRole('list', { name: 'Colour scale in counts of the image' })).toBeInTheDocument();
    expect(screen.getAllByText('128')).toHaveLength(2);
    expect(screen.queryByText('°C')).toBeNull();
  });

  it('gives a false-colour table with no scale the caption and a visual-enhancement note, never a bar', () => {
    const { container } = render(
      <TestProviders>
        <ColourLegend legend={null} facts={FACTS} />
      </TestProviders>,
    );
    expect(screen.getByText('Visual enhancement: the colours do not stand for a measured scale.')).toBeInTheDocument();
    expect(container.querySelector('.colour-legend-bar')).toBeNull();
    expect(screen.queryByRole('list', { name: /Colour scale/ })).toBeNull();
  });

  it('is accessible in both themes, as an overlay and in the page', async () => {
    await expectAccessibleInBothThemes(legend(undefined, { placement: 'overlay' }));
    await expectAccessibleInBothThemes(legend('pt-BR'));
  });

  it('stays inside a 360 px screen and uses the tokens of both themes only', () => {
    expect(styles).toContain('min(30rem, calc(100% - 2 * var(--space-2)))');
    expect(styles).toMatch(/@media \(max-width: 480px\)/);
    expect(styles).toContain('min-width: 0');
    expect(styles).toContain('pointer-events: none');
    expect(styles).not.toMatch(/#[0-9a-fA-F]{3,6}\b/);
    expect(styles).not.toMatch(/(?<![-\w])width:\s*\d{3,}px/);
  });
});
