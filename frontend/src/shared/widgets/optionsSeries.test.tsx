// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { WIDGET_REGISTRY } from '../../modules/dashboard/catalogue';
import { TestProviders } from '../../test/providers';
import { OptionsDialog } from './OptionsDialog';
import { SeriesChoicesContext, type SeriesChoices } from './seriesChoices';
import type { WidgetDefinition } from './types';

const READY: SeriesChoices = {
  status: 'ready',
  series: [
    { name: 'cpu.usage_percent', unit: 'percent' },
    { name: 'pipeline.mer_db', unit: 'dB' },
    { name: 'pipeline.packets_lost', unit: 'count' },
  ],
};

function open(type: string, options: Record<string, string | readonly string[]>, choices: SeriesChoices | null) {
  const definition = WIDGET_REGISTRY.get(type) as unknown as WidgetDefinition<never>;
  const onApply = vi.fn();
  render(
    <TestProviders>
      <SeriesChoicesContext.Provider value={choices}>
        <OptionsDialog title="Widget" definition={definition} options={options} onApply={onApply} onClose={() => undefined} />
      </SeriesChoicesContext.Provider>
    </TestProviders>,
  );
  return onApply;
}

describe('the series choosers of the options panel', () => {
  it('offers the real series list for one measurement, grouped, and applies the choice', async () => {
    const user = userEvent.setup();
    const onApply = open('number-card', { series: 'pipeline.mer_db' }, READY);
    const select = screen.getByRole('combobox', { name: 'Measurement' });
    expect(within(select).getAllByRole('option').map((option) => option.textContent)).toEqual(['cpu.usage_percent (percent)', 'pipeline.mer_db (dB)', 'pipeline.packets_lost (count)']);
    await user.selectOptions(select, 'cpu.usage_percent');
    await user.click(screen.getByRole('button', { name: 'Apply' }));
    expect(onApply).toHaveBeenCalledWith(expect.objectContaining({ series: 'cpu.usage_percent' }));
  });

  it('keeps a value the station no longer lists, and says so', () => {
    open('number-card', { series: 'old.measurement' }, READY);
    expect(screen.getByRole('option', { name: 'old.measurement (not kept by this station)' })).toBeInTheDocument();
  });

  it('chooses several measurements with a search and a limit', async () => {
    const user = userEvent.setup();
    const many: SeriesChoices = { status: 'ready', series: Array.from({ length: 10 }, (_, index) => ({ name: `s.m${String(index)}`, unit: 'count' })) };
    const onApply = open('time-series', { chart: 'custom', series: [] }, many);
    const group = screen.getByRole('group', { name: 'Measurement' });
    await user.type(within(group).getByRole('searchbox', { name: 'Search the measurements' }), 'm3');
    expect(within(group).getAllByRole('checkbox')).toHaveLength(1);
    await user.clear(within(group).getByRole('searchbox'));
    for (let index = 0; index < 8; index += 1) await user.click(within(group).getByRole('checkbox', { name: `s.m${String(index)} (count)` }));
    expect(within(group).getByText('8 of 8 chosen')).toBeInTheDocument();
    expect(within(group).getByRole('checkbox', { name: 's.m8 (count)' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: 'Apply' }));
    expect(onApply).toHaveBeenCalledWith(expect.objectContaining({ series: ['s.m0', 's.m1', 's.m2', 's.m3', 's.m4', 's.m5', 's.m6', 's.m7'] }));
  });

  it('keeps the text field while the list is not available', () => {
    open('number-card', { series: 'pipeline.mer_db' }, { status: 'unavailable', series: [] });
    expect(screen.getByRole('textbox', { name: 'Measurement' })).toHaveValue('pipeline.mer_db');
    expect(screen.queryByRole('combobox', { name: 'Measurement' })).toBeNull();
  });
});
