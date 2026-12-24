// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { InterfaceMode } from '../../shared/interfaceMode';
import { AlignmentInRoute } from '../../test/alignmentRoute';
import { TestProviders } from '../../test/providers';
import type { PhoneApi } from './PhoneAlignment';

const api = {
  getConfig: vi.fn(() => new Promise(() => undefined)),
  getSatellites: vi.fn(() => new Promise(() => undefined)),
  getPointing: vi.fn(() => new Promise(() => undefined)),
  getOrbital: vi.fn(() => new Promise(() => undefined)),
} as unknown as PhoneApi;

function tabsOf(mode: InterfaceMode, path?: string) {
  render(
    <TestProviders>
      <AlignmentInRoute
        mode={mode}
        path={path}
        phoneServices={api}
        pointingServices={api}
        location={null}
        phoneDevice={{ orientation: null, position: null, wake: null, store: null }}
      />
    </TestProviders>,
  );
  return screen.getAllByRole('tab').map((tab) => tab.textContent);
}

describe('the tabs of the antenna alignment by mode (task 448)', () => {
  it('lists the place, the phone and the signal in the Simple mode', () => {
    expect(tabsOf('simple')).toEqual(['Station', 'Phone', 'Signal']);
    fireEvent.click(screen.getByRole('tab', { name: 'Phone' }));
    expect(screen.getAllByRole('tab')).toHaveLength(3);
  });

  it('lists every tab in the Advanced mode', () => {
    expect(tabsOf('advanced')).toHaveLength(9);
  });

  it('opens any other tab from its address in the Simple mode, listed while it is open', () => {
    expect(tabsOf('simple', '/antenna-alignment/pointing')).toEqual(['Station', 'Pointing', 'Phone', 'Signal']);
    expect(screen.getByRole('tab', { selected: true })).toHaveTextContent('Pointing');
  });
});
