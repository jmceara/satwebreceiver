// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { ConfigField, ConfigSaved } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { MetricsHistoryPanel, writeRate } from './MetricsHistoryPanel';
import { SectionForm, type FieldPanels, type SectionApi } from './SectionForm';

const SAVED: ConfigSaved = { revision: 'r2', changedSections: ['monitoring'], restartPending: [], warnings: [] };

const FIELD: ConfigField = {
  key: 'monitoring.metricsHistory',
  kind: { type: 'metricsHistory' },
  default: { enabled: true, flushMinutes: 10, keepDays: 7 },
  minimum: null,
  maximum: null,
  maxLength: null,
  maxItems: 3,
  unit: null,
  restartRequired: false,
  affectsReception: false,
  environment: null,
  descriptionKey: 'config.monitoring.metricsHistory',
  secret: false,
};

const settle = () =>
  act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

function renderForm(history: Record<string, unknown> = { enabled: true, flushMinutes: 10, keepDays: 7 }) {
  const saveConfigSection = vi.fn(() => Promise.resolve(SAVED));
  const api = {
    validateConfigSection: vi.fn(() => Promise.resolve({ valid: true, issues: [] })),
    saveConfigSection,
  } as unknown as SectionApi;
  const panels: FieldPanels = {
    'monitoring.metricsHistory': ({ value, onChange, error }) => (
      <MetricsHistoryPanel value={value} onChange={onChange} error={error} />
    ),
  };
  const result = render(
    <TestProviders language="en">
      <SectionForm
        section="monitoring"
        fields={[FIELD]}
        settings={{ monitoring: { metricsHistory: history } }}
        revision="r1"
        api={api}
        onSaved={vi.fn()}
        onConflict={vi.fn()}
        panels={panels}
      />
    </TestProviders>,
  );
  return { ...result, saveConfigSection };
}

describe('the metrics history panel', () => {
  it('calculates the write rate of an interval', () => {
    const ten = writeRate(10);
    expect(ten.writesPerDay).toBeCloseTo(144);
    expect(ten.megabytesPerDay).toBeGreaterThan(3);
    expect(ten.megabytesPerDay).toBeLessThan(4.5);
    expect(writeRate(60).writesPerDay).toBeCloseTo(24);
    expect(writeRate(5).megabytesPerDay).toBeGreaterThan(ten.megabytesPerDay);
  });

  it('shows the values, the rate and what a crash loses', () => {
    renderForm();
    expect(screen.getByLabelText('Minutes between two writes to the disk')).toHaveValue('10');
    expect(screen.getByLabelText('Days kept')).toHaveValue('7');
    expect(screen.getByText(/about 144 writes a day/)).toBeInTheDocument();
    expect(screen.getByText(/at most the last 10 minutes/)).toBeInTheDocument();
  });

  it('is saved by the page Save with the numbers as numbers', async () => {
    const { saveConfigSection } = renderForm();
    fireEvent.change(screen.getByLabelText('Minutes between two writes to the disk'), { target: { value: '30' } });
    fireEvent.change(screen.getByLabelText('Days kept'), { target: { value: '3' } });
    fireEvent.click(screen.getByRole('switch', { name: 'Keep the metrics history' }));
    expect(screen.getByText(/about 48 writes a day/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await settle();
    await waitFor(() => {
      expect(saveConfigSection).toHaveBeenCalledTimes(1);
    });
    const calls = saveConfigSection.mock.calls as unknown as [string, Record<string, unknown>][];
    expect(calls[0]?.[1]['metricsHistory']).toEqual({ enabled: false, flushMinutes: 30, keepDays: 3 });
  });

  it('refuses text that is not a whole number and says so', async () => {
    const { saveConfigSection } = renderForm();
    fireEvent.change(screen.getByLabelText('Minutes between two writes to the disk'), { target: { value: 'ten' } });
    expect(screen.getAllByText('Use a whole number inside the limits.').length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await settle();
    expect(saveConfigSection).not.toHaveBeenCalled();
  });

  it('has no accessibility violation', async () => {
    const { container } = renderForm();
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});
