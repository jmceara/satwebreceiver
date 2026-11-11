// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { TestProviders } from '../test/providers';
import { expectAccessibleInBothThemes } from '../test/themes';
import { Meter, meterLevel } from './Meter';

const THRESHOLDS = { warning: 80, error: 95 };

function renderMeter(value: number | null, extra: Partial<Parameters<typeof Meter>[0]> = {}, language?: 'pt-BR') {
  return render(
    <TestProviders language={language}>
      <Meter label="CPU" value={value} max={100} unit="%" thresholds={THRESHOLDS} {...extra} />
    </TestProviders>,
  );
}

describe('meterLevel', () => {
  it('is normal below the warning, warning from it and error from the error threshold', () => {
    expect(meterLevel(79.9, THRESHOLDS)).toBe('normal');
    expect(meterLevel(80, THRESHOLDS)).toBe('warning');
    expect(meterLevel(94.9, THRESHOLDS)).toBe('warning');
    expect(meterLevel(95, THRESHOLDS)).toBe('error');
  });

  it('is normal without a value or without thresholds', () => {
    expect(meterLevel(null, THRESHOLDS)).toBe('normal');
    expect(meterLevel(99, null)).toBe('normal');
    expect(meterLevel(99, undefined)).toBe('normal');
  });
});

describe('Meter', () => {
  it('exposes the value as a meter with its range and a text', () => {
    const { container } = renderMeter(37.46);
    const meter = screen.getByRole('meter', { name: 'CPU' });
    expect(meter).toHaveAttribute('aria-valuemin', '0');
    expect(meter).toHaveAttribute('aria-valuemax', '100');
    expect(meter).toHaveAttribute('aria-valuenow', '37.5');
    expect(meter).toHaveAttribute('aria-valuetext', '37.5 %');
    expect(container.querySelector('.meter-fill')).toHaveStyle({ width: '37.5%' });
    expect(container.querySelector('.meter')).not.toHaveClass('warning', 'error');
  });

  it('says it in words when a threshold is reached, not only in color', () => {
    const { container, rerender } = renderMeter(85);
    expect(screen.getByText('warning level reached')).toBeInTheDocument();
    expect(container.querySelector('.meter')).toHaveClass('warning');
    rerender(
      <TestProviders>
        <Meter label="CPU" value={97} max={100} unit="%" thresholds={THRESHOLDS} />
      </TestProviders>,
    );
    expect(screen.getByText('error level reached')).toBeInTheDocument();
    expect(container.querySelector('.meter')).toHaveClass('error');
  });

  it('shows an unavailable value as "—" with an empty bar and no value for the meter', () => {
    const { container } = renderMeter(null);
    expect(screen.getByRole('img', { name: 'No value available' })).toHaveTextContent('—');
    expect(screen.getByRole('img', { name: 'CPU: No value available' })).toBeInTheDocument();
    expect(screen.queryByRole('meter')).toBeNull();
    expect(container.querySelector('.meter-fill')).toHaveStyle({ width: '0.0%' });
    expect(screen.queryByText(/level reached/)).toBeNull();
  });

  it('keeps the bar inside the scale', () => {
    const { container } = renderMeter(140);
    expect(container.querySelector('.meter-fill')).toHaveStyle({ width: '100.0%' });
  });

  it('marks an estimate and outdated data', () => {
    renderMeter(50, { estimated: true, stale: true });
    expect(screen.getByText('estimated')).toBeInTheDocument();
    expect(screen.getByText('outdated')).toBeInTheDocument();
  });

  it('is in Brazilian Portuguese', () => {
    renderMeter(85, {}, 'pt-BR');
    expect(screen.getByText('nível de aviso atingido')).toBeInTheDocument();
    expect(screen.getByRole('meter')).toHaveAttribute('aria-valuetext', '85 %');
  });

  it('has no accessibility violation in both themes, normal, warning and unavailable', async () => {
    for (const value of [20, 85, 97, null]) {
      await expectAccessibleInBothThemes(
        <TestProviders>
          <Meter label="CPU" value={value} max={100} unit="%" thresholds={THRESHOLDS} detail="detail" />
        </TestProviders>,
      );
    }
  });
});
