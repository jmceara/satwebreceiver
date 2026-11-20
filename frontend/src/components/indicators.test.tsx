// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { CATALOGS } from '../i18n/catalog';
import { TestProviders } from '../test/providers';
import { expectAccessibleInBothThemes } from '../test/themes';
import { Compass } from './Compass';
import { ElevationGauge } from './ElevationGauge';
import { compassPoint, elevationPoint, normalizeDegrees, svgNumber } from './indicatorGeometry';
import { SkewIndicator } from './SkewIndicator';

const pt = (key: string) => CATALOGS['pt-BR'].get(key) ?? key;

function wrap(ui: React.ReactElement, language?: 'pt-BR') {
  return <TestProviders language={language}>{ui}</TestProviders>;
}

const needle = (container: HTMLElement, name: string) => container.querySelector(`[data-needle="${name}"]`);

describe('the geometry of the indicators', () => {
  it('puts a compass angle up for 0 and to the right for 90, clockwise', () => {
    expect(compassPoint({ x: 100, y: 100 }, 10, 0)).toEqual({ x: 100, y: 90 });
    expect(compassPoint({ x: 100, y: 100 }, 10, 90)).toEqual({ x: 110, y: 100 });
    expect(compassPoint({ x: 100, y: 100 }, 10, 180)).toEqual({ x: 100, y: 110 });
  });

  it('puts an elevation to the right for 0 and up for 90', () => {
    expect(elevationPoint({ x: 0, y: 100 }, 10, 0)).toEqual({ x: 10, y: 100 });
    expect(elevationPoint({ x: 0, y: 100 }, 10, 90)).toEqual({ x: 0, y: 90 });
  });

  it('brings an angle into the circle and writes no negative zero', () => {
    expect(normalizeDegrees(-10)).toBe(350);
    expect(normalizeDegrees(370)).toBe(10);
    expect(svgNumber(-0.001)).toBe(0);
    expect(Object.is(svgNumber(-0.001), 0)).toBe(true);
    expect(svgNumber(1.23456)).toBe(1.23);
  });
});

describe('Compass', () => {
  it('is one image whose label says the true azimuth in words, with N, E, S and W marks', () => {
    const { container } = render(wrap(<Compass trueDeg={51.2345} />));
    const image = screen.getByRole('img', { name: 'Compass. True azimuth 51.2 degrees.' });
    expect(image.tagName.toLowerCase()).toBe('svg');
    expect(image).toHaveAttribute('viewBox');
    expect(image).not.toHaveAttribute('width');
    for (const mark of ['N', 'E', 'S', 'W']) expect(container.textContent).toContain(mark);
  });

  it('rotates the true needle to the azimuth and draws no magnetic needle or band without them', () => {
    const { container } = render(wrap(<Compass trueDeg={51.2345} />));
    expect(needle(container, 'true')).toHaveAttribute('transform', 'rotate(51.23 120 120)');
    expect(needle(container, 'true')).toHaveAttribute('data-angle', '51.23');
    expect(needle(container, 'magnetic')).toBeNull();
    expect(container.querySelector('[data-band]')).toBeNull();
    expect(screen.getByText('True azimuth (solid needle)')).toBeInTheDocument();
    expect(screen.queryByText('Magnetic azimuth (dashed needle)')).toBeNull();
  });

  it('draws a second, dashed needle for the magnetic azimuth and names both in the legend and the label', () => {
    const { container } = render(wrap(<Compass trueDeg={51.2} magneticDeg={72.7} />));
    expect(needle(container, 'magnetic')).toHaveAttribute('transform', 'rotate(72.7 120 120)');
    // The shapes differ: a filled kite for the true azimuth, a dashed line with an open head for the magnetic one.
    expect(needle(container, 'true')?.querySelector('polygon.needle-true')).not.toBeNull();
    expect(needle(container, 'magnetic')?.querySelector('line.needle-magnetic')).not.toBeNull();
    expect(needle(container, 'magnetic')?.querySelector('polygon.needle-magnetic-head')).not.toBeNull();
    expect(screen.getByText('Magnetic azimuth (dashed needle)')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Compass. True azimuth 51.2 degrees. Magnetic azimuth 72.7 degrees.' })).toBeInTheDocument();
  });

  it('draws the tolerance band around the true azimuth and says it is an estimate, in the label and the legend', () => {
    const { container } = render(wrap(<Compass trueDeg={51.2} toleranceDeg={2.34} />));
    expect(container.querySelector('[data-band="tolerance"]')).not.toBeNull();
    expect(screen.getByText('Tolerance ± 2.3° (an estimate, shaded arc)')).toBeInTheDocument();
    expect(screen.getByRole('img').getAttribute('aria-label')).toContain('Tolerance plus or minus 2.3 degrees, an estimate.');
  });

  it('draws no band for a missing or zero tolerance', () => {
    const { container, rerender } = render(wrap(<Compass trueDeg={51.2} toleranceDeg={null} />));
    expect(container.querySelector('[data-band]')).toBeNull();
    rerender(wrap(<Compass trueDeg={51.2} toleranceDeg={0} />));
    expect(container.querySelector('[data-band]')).toBeNull();
  });

  it('draws no needle for an undefined azimuth and says so in the label', () => {
    const { container } = render(wrap(<Compass trueDeg={null} toleranceDeg={2} />));
    expect(needle(container, 'true')).toBeNull();
    expect(needle(container, 'magnetic')).toBeNull();
    expect(container.querySelector('[data-band]')).toBeNull();
    expect(screen.getByRole('img', { name: 'Compass. The azimuth is undefined: the satellite is at the zenith.' })).toBeInTheDocument();
  });

  it('brings a negative magnetic azimuth into 0 to 360', () => {
    const { container } = render(wrap(<Compass trueDeg={5} magneticDeg={-16.5} />));
    expect(needle(container, 'magnetic')).toHaveAttribute('data-angle', '343.5');
  });

  it('is labelled and marked in Brazilian Portuguese', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const { container } = render(wrap(<Compass trueDeg={51.2} magneticDeg={70} toleranceDeg={2} />, 'pt-BR'));
    expect(screen.getByRole('img').getAttribute('aria-label')).toContain(pt('indicators.compass.ariaTrue').replace('{value}', '51,2'));
    expect(container.textContent).toContain('L');
    expect(container.textContent).toContain('O');
    expect(warn.mock.calls.filter((call) => String(call[0]).startsWith('Missing translation'))).toEqual([]);
    warn.mockRestore();
  });

  it('has no accessibility violation in the light and dark themes', async () => {
    await expectAccessibleInBothThemes(wrap(<Compass trueDeg={51.2} magneticDeg={70} toleranceDeg={2} />));
  });
});

describe('ElevationGauge', () => {
  const gauge = (extra: Partial<Parameters<typeof ElevationGauge>[0]> = {}) => (
    <ElevationGauge elevationDeg={34.5678} maskDeg={5} thresholdDeg={10} {...extra} />
  );

  it('is one image whose label states the elevation, the mask and the threshold in words', () => {
    render(wrap(gauge()));
    expect(
      screen.getByRole('img', {
        name: 'Elevation gauge. Elevation 34.6 degrees. Elevation mask 5 degrees. Low elevation threshold 10 degrees.',
      }),
    ).toBeInTheDocument();
  });

  it('puts the needle at the elevation used, counter-clockwise from the horizon', () => {
    const { container } = render(wrap(gauge()));
    expect(needle(container, 'elevation')).toHaveAttribute('transform', 'rotate(-34.57 30 142)');
    expect(needle(container, 'elevation')).toHaveAttribute('data-below', 'false');
    expect(container.querySelector('[data-line="mask"]')).toHaveAttribute('data-angle', '5');
    expect(container.querySelector('[data-line="threshold"]')).toHaveAttribute('data-angle', '10');
    expect(container.querySelector('[data-band]')).toBeNull();
    expect(screen.getByText('mask 5°')).toBeInTheDocument();
    expect(screen.getByText('low 10°')).toBeInTheDocument();
    expect(screen.queryByTestId('elevation-below')).toBeNull();
  });

  it('draws the tolerance band, clipped to the dial, and names it as an estimate', () => {
    const { container, rerender } = render(wrap(gauge({ toleranceDeg: 2.5 })));
    expect(container.querySelector('[data-band="tolerance"]')).not.toBeNull();
    expect(screen.getByText('Tolerance ± 2.5° (an estimate, shaded arc)')).toBeInTheDocument();
    rerender(wrap(gauge({ elevationDeg: 89, toleranceDeg: 5 })));
    expect(container.querySelector('[data-band="tolerance"]')).not.toBeNull();
    rerender(wrap(gauge({ toleranceDeg: null })));
    expect(container.querySelector('[data-band]')).toBeNull();
  });

  it('holds the needle on the horizon for a negative elevation and says it is below the horizon', () => {
    const { container } = render(wrap(gauge({ elevationDeg: -7.25 })));
    expect(needle(container, 'elevation')).toHaveAttribute('data-angle', '0');
    expect(needle(container, 'elevation')).toHaveAttribute('data-below', 'true');
    expect(container.querySelector('[data-mark="below"]')).not.toBeNull();
    expect(screen.getByTestId('elevation-below')).toHaveTextContent('Below the horizon');
    expect(screen.getByRole('img').getAttribute('aria-label')).toContain('Elevation gauge. Elevation -7.3 degrees. Below the horizon.');
  });

  it('keeps the needle on the dial for an elevation above 90', () => {
    const { container } = render(wrap(gauge({ elevationDeg: 95 })));
    expect(needle(container, 'elevation')).toHaveAttribute('data-angle', '90');
  });

  it('is labelled in Brazilian Portuguese without a missing text', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    render(wrap(gauge({ elevationDeg: -3, toleranceDeg: 2 }), 'pt-BR'));
    expect(screen.getByRole('img').getAttribute('aria-label')).toContain(pt('indicators.elevation.ariaBelow'));
    expect(warn.mock.calls.filter((call) => String(call[0]).startsWith('Missing translation'))).toEqual([]);
    warn.mockRestore();
  });

  it('has no accessibility violation in the light and dark themes, also below the horizon', async () => {
    await expectAccessibleInBothThemes(wrap(gauge({ toleranceDeg: 2 })));
    await expectAccessibleInBothThemes(wrap(gauge({ elevationDeg: -4 })));
  });
});

describe('SkewIndicator', () => {
  it('draws the feed rotated by the skew and writes the value, the sign convention and the polarization', () => {
    const { container } = render(wrap(<SkewIndicator state="available" reason={null} deg={-12.3456} polarization="vertical" />));
    // A negative skew is clockwise: a positive angle in SVG.
    expect(container.querySelector('[data-feed="skew"]')).toHaveAttribute('transform', 'rotate(12.35 60 60)');
    expect(screen.getByRole('img', { name: 'Skew -12.3 degrees, clockwise (negative).' })).toBeInTheDocument();
    expect(screen.getByTestId('skew-value')).toHaveTextContent('Skew -12.3°');
    expect(screen.getByText('Positive = counter-clockwise, seen from behind the dish, looking at the satellite.')).toBeInTheDocument();
    expect(screen.getByText('Polarization: vertical')).toBeInTheDocument();
  });

  it('turns a positive skew counter-clockwise', () => {
    const { container } = render(wrap(<SkewIndicator state="available" reason={null} deg={30} polarization="horizontal" />));
    expect(container.querySelector('[data-feed="skew"]')).toHaveAttribute('transform', 'rotate(-30 60 60)');
    expect(screen.getByRole('img', { name: 'Skew 30.0 degrees, counter-clockwise (positive).' })).toBeInTheDocument();
    expect(screen.getByText('Polarization: horizontal')).toBeInTheDocument();
  });

  it('says the polarization is not stated when it is null', () => {
    render(wrap(<SkewIndicator state="available" reason={null} deg={4} polarization={null} />));
    expect(screen.getByText('The polarization is not stated for this satellite.')).toBeInTheDocument();
    expect(screen.queryByText(/^Polarization:/u)).toBeNull();
  });

  it('draws no arc for a skew of zero', () => {
    const { container } = render(wrap(<SkewIndicator state="available" reason={null} deg={0} polarization={null} />));
    expect(container.querySelector('[data-arc]')).toBeNull();
    expect(screen.getByRole('img', { name: 'Skew 0.0 degrees, no rotation.' })).toBeInTheDocument();
  });

  it.each([
    ['notApplicable', 'notGeostationary', 'Not applicable', 'The skew is calculated only for a geostationary satellite.'],
    ['notApplicable', 'circularPolarization', 'Not applicable', 'The skew does not apply to a circular polarization.'],
    ['unavailable', 'atZenith', 'Unavailable', 'The skew cannot be calculated while the satellite is at the zenith.'],
  ] as const)('shows %s (%s) as text with its reason and never a number or a drawing', (state, reason, stateText, reasonText) => {
    const { container } = render(wrap(<SkewIndicator state={state} reason={reason} deg={null} polarization={null} />));
    expect(screen.getByText(stateText)).toBeInTheDocument();
    expect(screen.getByText(reasonText)).toBeInTheDocument();
    expect(container.querySelector('svg')).toBeNull();
    expect(screen.queryByTestId('skew-value')).toBeNull();
    expect(container.textContent).not.toMatch(/\d/u);
  });

  it('is written in Brazilian Portuguese without a missing text', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    render(wrap(<SkewIndicator state="available" reason={null} deg={12} polarization="rightHandCircular" />, 'pt-BR'));
    expect(screen.getByText(pt('indicators.skew.convention'))).toBeInTheDocument();
    expect(warn.mock.calls.filter((call) => String(call[0]).startsWith('Missing translation'))).toEqual([]);
    warn.mockRestore();
  });

  it('has no accessibility violation in the light and dark themes', async () => {
    await expectAccessibleInBothThemes(wrap(<SkewIndicator state="available" reason={null} deg={12} polarization="vertical" />));
    await expectAccessibleInBothThemes(wrap(<SkewIndicator state="notApplicable" reason="notGeostationary" deg={null} polarization={null} />));
  });
});
