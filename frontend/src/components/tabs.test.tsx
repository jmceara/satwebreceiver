// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Radio, Settings } from 'lucide-react';
import { useState } from 'react';
import { describe, expect, it } from 'vitest';

import { expectAccessibleInBothThemes } from '../test/themes';
import { SectionNav } from './SectionNav';
import { TabPanel } from './TabPanel';
import { Tabs, type TabItem } from './Tabs';

const ITEMS: TabItem[] = [
  { id: 'general', label: 'General', icon: Settings },
  { id: 'network', label: 'Network' },
  { id: 'sdr', label: 'Receivers', icon: Radio },
];

function TabsHarness() {
  const [selected, setSelected] = useState('general');
  return (
    <>
      <Tabs label="Configuration" idPrefix="cfg" items={ITEMS} selected={selected} onSelect={setSelected} />
      {ITEMS.map((item) => (
        <TabPanel key={item.id} idPrefix="cfg" id={item.id} selected={item.id === selected}>
          Panel {item.label}
        </TabPanel>
      ))}
    </>
  );
}

describe('Tabs', () => {
  it('is a tab list with the selected tab and its panel linked', () => {
    render(<TabsHarness />);
    expect(screen.getByRole('tablist', { name: 'Configuration' })).toBeInTheDocument();
    const general = screen.getByRole('tab', { name: 'General' });
    expect(general).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tabpanel', { name: 'General' })).toHaveTextContent('Panel General');
    expect(screen.getByRole('tab', { name: 'Network' })).toHaveAttribute('aria-selected', 'false');
  });

  it('shows only the selected panel', async () => {
    const user = userEvent.setup();
    render(<TabsHarness />);
    await user.click(screen.getByRole('tab', { name: 'Network' }));
    expect(screen.getByRole('tabpanel', { name: 'Network' })).toBeVisible();
    expect(screen.queryByRole('tabpanel', { name: 'General' })).toBeNull();
  });

  it('keeps one tab in the tab order (roving tabindex)', () => {
    render(<TabsHarness />);
    expect(screen.getByRole('tab', { name: 'General' })).toHaveAttribute('tabindex', '0');
    expect(screen.getByRole('tab', { name: 'Network' })).toHaveAttribute('tabindex', '-1');
  });

  it('moves with the arrow keys, Home and End, wrapping around', async () => {
    const user = userEvent.setup();
    render(<TabsHarness />);
    await user.tab();
    expect(screen.getByRole('tab', { name: 'General' })).toHaveFocus();
    await user.keyboard('{ArrowRight}');
    expect(screen.getByRole('tab', { name: 'Network' })).toHaveFocus();
    expect(screen.getByRole('tab', { name: 'Network' })).toHaveAttribute('aria-selected', 'true');
    await user.keyboard('{End}');
    expect(screen.getByRole('tab', { name: 'Receivers' })).toHaveFocus();
    await user.keyboard('{ArrowRight}');
    expect(screen.getByRole('tab', { name: 'General' })).toHaveFocus();
    await user.keyboard('{ArrowLeft}');
    expect(screen.getByRole('tab', { name: 'Receivers' })).toHaveFocus();
    await user.keyboard('{Home}');
    expect(screen.getByRole('tab', { name: 'General' })).toHaveFocus();
  });

  it('leaves the list with Tab, going to the selected panel', async () => {
    const user = userEvent.setup();
    render(<TabsHarness />);
    await user.tab();
    await user.tab();
    expect(screen.getByRole('tabpanel', { name: 'General' })).toHaveFocus();
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(<TabsHarness />);
  });
});

function NavHarness() {
  const [current, setCurrent] = useState('general');
  return <SectionNav label="Sections" items={ITEMS} current={current} onSelect={setCurrent} />;
}

describe('SectionNav', () => {
  it('marks the current section and changes it by click or keyboard', async () => {
    const user = userEvent.setup();
    render(<NavHarness />);
    expect(screen.getByRole('button', { name: 'General' })).toHaveAttribute('aria-current', 'true');
    await user.click(screen.getByRole('button', { name: 'Network' }));
    expect(screen.getByRole('button', { name: 'Network' })).toHaveAttribute('aria-current', 'true');
    expect(screen.getByRole('button', { name: 'General' })).not.toHaveAttribute('aria-current');
    await user.tab();
    await user.keyboard('{Enter}');
    expect(screen.getByRole('navigation', { name: 'Sections' })).toBeInTheDocument();
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(<NavHarness />);
  });
});
