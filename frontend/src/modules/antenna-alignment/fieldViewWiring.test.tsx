// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { TestProviders } from '../../test/providers';
import { AntennaAlignmentPage } from './AntennaAlignmentPage';
import type { PhoneApi } from './PhoneAlignment';

// The full-screen views of the phone (tasks 334 and 335) swap each other inside the module: this checks the wiring of the
// module with a stand-in for the Signal page, which has its own tests (`fieldSignal.test.tsx`).
vi.mock('./SignalPage', () => ({
  SignalPage: ({ initialField, onOpenPoint }: { initialField?: boolean; onOpenPoint?: () => void }) => (
    <div data-testid="signal-page" data-field={String(initialField === true)}>
      <button type="button" onClick={onOpenPoint}>
        to point
      </button>
    </div>
  ),
}));

const api = {
  getConfig: vi.fn(() => new Promise(() => undefined)),
  getSatellites: vi.fn(() => new Promise(() => undefined)),
  getPointing: vi.fn(() => new Promise(() => undefined)),
  getOrbital: vi.fn(() => new Promise(() => undefined)),
} as unknown as PhoneApi;

function renderModule() {
  return render(
    <TestProviders>
      <AntennaAlignmentPage phoneServices={api} pointingServices={api} location={null} phoneDevice={{ orientation: null, position: null, wake: null, store: null }} />
    </TestProviders>,
  );
}

beforeEach(() => {
  window.history.replaceState(null, '', '/');
});
afterEach(() => {
  vi.restoreAllMocks();
});

describe('the full-screen views inside the module', () => {
  it('goes from Point to the Signal field mode and back, and the X returns to the tab it came from', async () => {
    renderModule();
    fireEvent.click(screen.getByRole('tab', { name: 'Phone' }));
    // The Phone tab opens the Point view only when its page is ready; the Signal tab opens the Point view from its own button.
    fireEvent.click(screen.getByRole('tab', { name: 'Signal' }));
    expect(screen.getByTestId('signal-page')).toHaveAttribute('data-field', 'false');
    fireEvent.click(screen.getByRole('button', { name: 'to point' }));
    expect(await screen.findByTestId('field-view')).toBeInTheDocument();
    expect(screen.getByTestId('field-view-mode-point')).toHaveAttribute('aria-pressed', 'true');
    expect(screen.queryByRole('tab')).toBeNull();
    // Signal mode of the control: the Signal tab opens in its field mode.
    fireEvent.click(screen.getByTestId('field-view-mode-signal'));
    expect(screen.queryByTestId('field-view')).toBeNull();
    expect(screen.getByRole('tab', { name: 'Signal', selected: true })).toBeInTheDocument();
    expect(screen.getByTestId('signal-page')).toHaveAttribute('data-field', 'true');
    // From the Signal field mode back to Point, and out with the X: the Signal tab comes back in its full page.
    fireEvent.click(screen.getByRole('button', { name: 'to point' }));
    expect(await screen.findByTestId('field-view')).toBeInTheDocument();
    fireEvent.click(screen.getByTestId('field-view-exit'));
    expect(screen.queryByTestId('field-view')).toBeNull();
    expect(screen.getByRole('tab', { name: 'Signal', selected: true })).toBeInTheDocument();
    expect(screen.getByTestId('signal-page')).toHaveAttribute('data-field', 'false');
  });
});
