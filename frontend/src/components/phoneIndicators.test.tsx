// SPDX-License-Identifier: GPL-3.0-or-later

import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { accessibilityViolations } from '../test/axe';
import { TestProviders } from '../test/providers';
import { HeadingDial } from './HeadingDial';
import { TiltGauge } from './TiltGauge';

const view = (node: React.ReactNode, language?: 'pt-BR') => render(<TestProviders language={language}>{node}</TestProviders>);

describe('HeadingDial', () => {
  it('turns the dial so the heading is at the top and puts the target mark at its azimuth', () => {
    const { container } = view(<HeadingDial headingDeg={235} targetDeg={247} toleranceDeg={3} />);
    expect(container.querySelector('[data-part="turning"]')?.getAttribute('transform')).toBe('rotate(-235 130 130)');
    expect(container.querySelector('[data-mark="target"]')?.getAttribute('data-angle')).toBe('247');
    expect(container.querySelector('[data-band="tolerance"]')).not.toBeNull();
    expect(container.querySelector('[data-mark="turn"]')).not.toBeNull();
    const label = container.querySelector('svg')?.getAttribute('aria-label') ?? '';
    expect(label).toContain('Heading 235 degrees');
    expect(label).toContain('Target 247 degrees');
    expect(label).toContain('Turn right 12 degrees');
    expect(container.textContent).toContain('12° →');
  });

  it('turns left across north the short way', () => {
    const { container } = view(<HeadingDial headingDeg={5} targetDeg={355} toleranceDeg={3} />);
    expect(container.querySelector('svg')?.getAttribute('aria-label')).toContain('Turn left 10 degrees');
    expect(container.textContent).toContain('10° ←');
  });

  it('says on target in words and draws no turn arc inside the tolerance', () => {
    const { container } = view(<HeadingDial headingDeg={246} targetDeg={247} toleranceDeg={3} />);
    expect(container.textContent).toContain('ON TARGET');
    expect(container.querySelector('[data-mark="turn"]')).toBeNull();
    expect(container.querySelector('svg')?.getAttribute('aria-label')).toContain('On target.');
  });

  it('draws the target alone when there is no heading, and nothing to turn', () => {
    const { container } = view(<HeadingDial headingDeg={null} targetDeg={247} toleranceDeg={3} />);
    expect(container.querySelector('[data-part="turning"]')?.getAttribute('transform')).toBe('rotate(0 130 130)');
    expect(container.querySelector('[data-mark="turn"]')).toBeNull();
    expect(container.querySelector('svg')?.getAttribute('aria-label')).toContain('No heading reading');
  });

  it('draws the heading alone when there is no target', () => {
    const { container } = view(<HeadingDial headingDeg={90} targetDeg={null} toleranceDeg={3} />);
    expect(container.querySelector('[data-mark="target"]')).toBeNull();
    expect(container.querySelector('svg')?.getAttribute('aria-label')).toContain('No target');
  });

  it('is written in Brazilian Portuguese', () => {
    const { container } = view(<HeadingDial headingDeg={235} targetDeg={247} toleranceDeg={3} />, 'pt-BR');
    expect(container.querySelector('svg')?.getAttribute('aria-label')).toContain('Gire à direita 12 graus');
  });

  it('has no accessibility violation in either theme', async () => {
    view(<HeadingDial headingDeg={235} targetDeg={247} toleranceDeg={3} />);
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
    }
    delete document.documentElement.dataset.theme;
  });
});

describe('TiltGauge', () => {
  it('puts the needle at the tilt and the target mark at the elevation, with a tolerance band', () => {
    const { container } = view(<TiltGauge tiltDeg={31} targetDeg={38} toleranceDeg={3} />);
    expect(container.querySelector('[data-needle="tilt"]')).not.toBeNull();
    expect(container.querySelector('[data-mark="target"]')?.getAttribute('data-angle')).toBe('38');
    expect(container.querySelector('[data-band="tolerance"]')).not.toBeNull();
    expect(container.querySelector('svg')?.getAttribute('data-tilt')).toBe('31');
    expect(container.querySelector('svg')?.getAttribute('aria-label')).toBe('Tilt gauge. Tilt 31 degrees. Target 38 degrees.');
  });

  it('marks the needle when it is inside the tolerance', () => {
    const { container } = view(<TiltGauge tiltDeg={37} targetDeg={38} toleranceDeg={3} />);
    expect(container.querySelector('.tilt-needle-on')).not.toBeNull();
  });

  it('keeps the needle on the dial when the tilt is below the horizon, and says the value', () => {
    const { container } = view(<TiltGauge tiltDeg={-12} targetDeg={38} toleranceDeg={3} />);
    expect(container.querySelector('svg')?.getAttribute('data-tilt')).toBe('0');
    expect(container.querySelector('svg')?.getAttribute('aria-label')).toContain('Tilt -12 degrees');
  });

  it('draws nothing it does not know', () => {
    const { container } = view(<TiltGauge tiltDeg={null} targetDeg={null} toleranceDeg={3} />);
    expect(container.querySelector('[data-needle="tilt"]')).toBeNull();
    expect(container.querySelector('[data-mark="target"]')).toBeNull();
    expect(container.querySelector('svg')?.getAttribute('aria-label')).toBe('Tilt gauge. No tilt reading. No target.');
  });

  it('has no accessibility violation in either theme', async () => {
    view(<TiltGauge tiltDeg={31} targetDeg={38} toleranceDeg={3} />);
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
    }
    delete document.documentElement.dataset.theme;
  });
});
