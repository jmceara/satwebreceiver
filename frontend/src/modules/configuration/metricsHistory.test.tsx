// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { isSeriesList, type SeriesList } from '../../api/metricsHistory';
import type { ConfigField, ConfigSaved } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { MetricsHistoryPanel, writeRate } from './MetricsHistoryPanel';
import { setChosen } from './metricsSeries';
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

const info = (name: string, kept = true) => ({ name, unit: 'u', kind: 'gauge' as const, provenance: 'measured', thresholds: null, oldest: null, kept });

const LIST: SeriesList = {
  enabled: true,
  keepDays: 7,
  flushMinutes: 10,
  startedAt: '2026-12-24T09:00:00Z',
  capacity: 3,
  bytesPerSeries: 109_440,
  series: [info('test.alpha'), info('test.beta'), info('other.gamma')],
  leftOut: [{ name: 'other.delta', unit: 'u', reason: 'cap' }],
};

const settle = () =>
  act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

function renderForm(
  history: Record<string, unknown> = { enabled: true, flushMinutes: 10, keepDays: 7 },
  language: 'en' | 'pt-BR' = 'en',
  getMetricsSeries: () => Promise<SeriesList> = () => Promise.resolve(LIST),
) {
  const saveConfigSection = vi.fn(() => Promise.resolve(SAVED));
  const api = {
    validateConfigSection: vi.fn(() => Promise.resolve({ valid: true, issues: [] })),
    saveConfigSection,
  } as unknown as SectionApi;
  const panels: FieldPanels = {
    'monitoring.metricsHistory': ({ value, onChange, error }) => (
      <MetricsHistoryPanel api={{ getMetricsSeries }} value={value} onChange={onChange} error={error} />
    ),
  };
  const result = render(
    <TestProviders language={language}>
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

  const savedHistory = async (saveConfigSection: ReturnType<typeof renderForm>['saveConfigSection']) => {
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await settle();
    await waitFor(() => {
      expect(saveConfigSection).toHaveBeenCalledTimes(1);
    });
    const calls = saveConfigSection.mock.calls as unknown as [string, Record<string, unknown>][];
    return calls[0]?.[1]['metricsHistory'];
  };

  it('says what is left out while the station chooses, and starts the choice from what is kept', async () => {
    const { saveConfigSection } = renderForm();
    expect(await screen.findByText('Measurements without a history: 1 (the station has memory for 3)')).toBeInTheDocument();
    expect(screen.queryByRole('checkbox', { name: /test\.alpha/ })).toBeNull();
    fireEvent.click(screen.getByRole('switch', { name: 'Choose the measurements to keep' }));
    expect(screen.getByRole('checkbox', { name: /test\.alpha kept now/ })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: /other\.delta left out now: no place/ })).not.toBeChecked();
    expect(screen.getByText('3 of at most 3 chosen: about 0.3 MB of memory.')).toBeInTheDocument();
    // One more than the station has memory for.
    fireEvent.click(screen.getByRole('checkbox', { name: /other\.delta/ }));
    expect(screen.getByText(/4 of at most 3 chosen.*untick some/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('checkbox', { name: /test\.alpha/ }));
    expect(await savedHistory(saveConfigSection)).toEqual({
      enabled: true,
      flushMinutes: 10,
      keepDays: 7,
      series: ['other.gamma', 'test.beta', 'other.delta'],
    });
  });

  it('gives the choice back to the station by removing the key', async () => {
    const { saveConfigSection } = renderForm({ enabled: true, flushMinutes: 10, keepDays: 7, series: ['test.', 'later.name'] });
    expect(await screen.findByRole('checkbox', { name: /test\.beta/ })).toBeChecked();
    // An entry the station does not measure now stays visible and chosen.
    expect(screen.getByRole('checkbox', { name: /later\.name kept when it appears/ })).toBeChecked();
    fireEvent.click(screen.getByRole('switch', { name: 'Choose the measurements to keep' }));
    expect(await savedHistory(saveConfigSection)).toEqual({ enabled: true, flushMinutes: 10, keepDays: 7 });
  });

  it('speaks Portuguese, and says when the list cannot be read', async () => {
    const { unmount } = renderForm({ series: ['test.'] }, 'pt-BR');
    expect(await screen.findByRole('checkbox', { name: /test\.alpha guardada agora/ })).toBeChecked();
    expect(screen.getByRole('switch', { name: 'Escolher as medições guardadas' })).toBeChecked();
    unmount();
    renderForm(undefined, 'en', () => Promise.reject(new Error('no')));
    expect(await screen.findByText('The list of measurements could not be read from the station.')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Choose the measurements to keep' })).toBeDisabled();
  });

  it('turns a prefix into the names left when one of its measurements is unticked', () => {
    const known = (['a.one', 'a.two', 'b.one'] as const).map((name) => ({ name, state: 'kept' as const }));
    expect(setChosen(['a.', 'b.one'], known, ['a.one'], false)).toEqual(['a.two', 'b.one']);
    expect(setChosen(['a.'], known, ['a.one', 'b.one'], true)).toEqual(['a.', 'b.one']);
    expect(setChosen(['a.', 'x.'], known, ['x.'], false)).toEqual(['a.']);
  });

  it('accepts the list of a station with and without the new fields', () => {
    expect(isSeriesList(LIST)).toBe(true);
    expect(isSeriesList({ enabled: true, keepDays: 7, flushMinutes: 10, startedAt: '', series: [] })).toBe(true);
    expect(isSeriesList({ ...LIST, leftOut: [{ name: 'a', unit: 'u', reason: 'other' }] })).toBe(false);
  });

  it('has no accessibility violation', async () => {
    const { container } = renderForm({ series: ['test.', 'later.name'] });
    await screen.findByRole('checkbox', { name: /test\.beta/ });
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});
