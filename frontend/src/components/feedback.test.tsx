// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Inbox } from 'lucide-react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../api/errors';
import { STANDARD_STATE_NAMES, type StandardStateName } from '../api/types';
import { TestProviders } from '../test/providers';
import { expectAccessibleInBothThemes } from '../test/themes';
import { EmptyState } from './EmptyState';
import { ErrorBlock } from './ErrorBlock';
import { ErrorBoundary } from './ErrorBoundary';
import { LOADING_DELAY_MS, LoadingIndicator } from './LoadingIndicator';
import { StateBadge } from './StateBadge';
import { MAX_VISIBLE_TOASTS, TOAST_DURATION_MS } from './ToastProvider';
import { useToast, type ToastRole } from './toastContext';
import { Value } from './Value';

function Notifier({ role = 'success', message = 'Saved' }: { role?: ToastRole; message?: string }) {
  const { notify } = useToast();
  return (
    <button
      type="button"
      onClick={() => {
        notify({ role, message });
      }}
    >
      notify
    </button>
  );
}

describe('Toast', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it.each<ToastRole>(['info', 'success', 'attention', 'error'])('shows a %s toast with its role', (role) => {
    render(
      <TestProviders>
        <Notifier role={role} message="Result" />
      </TestProviders>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'notify' }));
    expect(screen.getByText('Result').closest('.toast')).toHaveClass(role);
  });

  it('announces results politely and errors assertively, in regions that exist before any toast', () => {
    render(
      <TestProviders>
        <Notifier role="error" message="Failed" />
        <Notifier role="success" message="Done" />
      </TestProviders>,
    );
    const polite = screen.getByRole('status');
    const assertive = screen.getByRole('alert');
    expect(polite).toHaveAttribute('aria-live', 'polite');
    expect(assertive).toHaveAttribute('aria-live', 'assertive');
    const [errorButton, successButton] = screen.getAllByRole('button', { name: 'notify' });
    fireEvent.click(errorButton as HTMLElement);
    fireEvent.click(successButton as HTMLElement);
    expect(assertive).toHaveTextContent('Failed');
    expect(polite).toHaveTextContent('Done');
  });

  it('dismisses a result by itself, but an error stays until dismissed', () => {
    render(
      <TestProviders>
        <Notifier role="success" message="Done" />
        <Notifier role="error" message="Failed" />
      </TestProviders>,
    );
    for (const button of screen.getAllByRole('button', { name: 'notify' })) fireEvent.click(button);
    expect(screen.getByText('Done')).toBeInTheDocument();
    act(() => {
      vi.advanceTimersByTime(TOAST_DURATION_MS + 1);
    });
    expect(screen.queryByText('Done')).not.toBeInTheDocument();
    expect(screen.getByText('Failed')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss notification' }));
    expect(screen.queryByText('Failed')).not.toBeInTheDocument();
  });

  it('limits the number of toasts shown, dropping the oldest', () => {
    render(
      <TestProviders>
        <Notifier role="error" message="Error toast" />
      </TestProviders>,
    );
    const button = screen.getByRole('button', { name: 'notify' });
    for (let i = 0; i < MAX_VISIBLE_TOASTS + 2; i += 1) fireEvent.click(button);
    expect(screen.getAllByText('Error toast')).toHaveLength(MAX_VISIBLE_TOASTS);
  });

  it('dismisses with the keyboard (Esc and the close button) and never takes focus', async () => {
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    render(
      <TestProviders>
        <Notifier role="error" message="Failed" />
      </TestProviders>,
    );
    const trigger = screen.getByRole('button', { name: 'notify' });
    trigger.focus();
    await user.keyboard('{Enter}');
    expect(screen.getByText('Failed')).toBeInTheDocument();
    expect(trigger).toHaveFocus();

    await user.tab();
    expect(screen.getByRole('button', { name: 'Dismiss notification' })).toHaveFocus();
    await user.keyboard('{Escape}');
    expect(screen.queryByText('Failed')).not.toBeInTheDocument();

    await user.click(trigger);
    screen.getByRole('button', { name: 'Dismiss notification' }).focus();
    await user.keyboard('{Enter}');
    expect(screen.queryByText('Failed')).not.toBeInTheDocument();
  });

  it('holds the automatic dismissal while it has focus', () => {
    render(
      <TestProviders>
        <Notifier role="info" message="Info" />
      </TestProviders>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'notify' }));
    const close = screen.getByRole('button', { name: 'Dismiss notification' });
    act(() => {
      close.focus();
    });
    act(() => {
      vi.advanceTimersByTime(TOAST_DURATION_MS * 3);
    });
    expect(screen.getByText('Info')).toBeInTheDocument();
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <Notifier role="error" message="Failed" />
      </TestProviders>,
    );
  });
});

describe('StateBadge', () => {
  const EXPECTED: Record<StandardStateName, string | undefined> = {
    Available: 'info',
    Running: 'success',
    Stopped: undefined,
    Initializing: 'attention',
    Warning: 'attention',
    Error: 'error',
    'Not Implemented': undefined,
    Unsupported: undefined,
  };

  it.each(STANDARD_STATE_NAMES.filter((s) => s !== 'Warning' && s !== 'Error'))(
    'shows the exact name of %s',
    (state) => {
      render(<StateBadge state={state} />);
      const badge = screen.getByText(state);
      expect(badge).toHaveClass('badge');
      const tone = EXPECTED[state];
      if (tone !== undefined) expect(badge).toHaveClass(tone);
      else expect(badge).not.toHaveClass('info', 'success', 'attention', 'error');
    },
  );

  it('shows an activity indicator for Initializing and a dashed border for Not Implemented', () => {
    const { container, rerender } = render(<StateBadge state="Initializing" />);
    expect(container.querySelector('.badge svg')).not.toBeNull();
    rerender(<StateBadge state="Not Implemented" />);
    expect(container.querySelector('.badge svg')).toBeNull();
    expect(screen.getByText('Not Implemented')).toHaveClass('dashed');
  });

  it('shows the reason of Warning and Error', () => {
    render(
      <>
        <StateBadge state="Warning" reason="Sample loss" />
        <StateBadge state="Error" reason="Device removed" />
      </>,
    );
    expect(screen.getByText('Sample loss')).toBeInTheDocument();
    expect(screen.getByText('Device removed')).toBeInTheDocument();
  });

  it('rejects a state outside the list and a missing reason at type level', () => {
    // @ts-expect-error `Paused` is not a standard state.
    const unknown = <StateBadge state="Paused" />;
    // @ts-expect-error `Error` requires a reason.
    const withoutReason = <StateBadge state="Error" />;
    // @ts-expect-error `Running` takes no reason.
    const extraReason = <StateBadge state="Running" reason="x" />;
    expect([unknown, withoutReason, extraReason]).toHaveLength(3);
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <>
        <StateBadge state="Initializing" />
        <StateBadge state="Warning" reason="Sample loss" />
        <StateBadge state="Not Implemented" />
      </>,
    );
  });
});

describe('EmptyState', () => {
  it('shows icon, title, explanation and the action', () => {
    render(
      <EmptyState icon={Inbox} title="No items" action={<button type="button">Add</button>}>
        Nothing was received yet.
      </EmptyState>,
    );
    expect(screen.getByText('No items')).toHaveClass('empty-state-title');
    expect(screen.getByText('Nothing was received yet.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Add' })).toBeInTheDocument();
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <EmptyState icon={Inbox} title="No items">
        Nothing was received yet.
      </EmptyState>,
    );
  });
});

describe('LoadingIndicator', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('shows nothing until the delay has passed, then the text', () => {
    render(
      <TestProviders>
        <LoadingIndicator />
      </TestProviders>,
    );
    const area = screen.getByRole('status', { busy: true });
    expect(area).toHaveClass('loading-area');
    expect(area).toBeEmptyDOMElement();
    act(() => {
      vi.advanceTimersByTime(LOADING_DELAY_MS - 1);
    });
    expect(area).toBeEmptyDOMElement();
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(area).toHaveTextContent('Loading…');
  });
});

describe('LoadingIndicator accessibility', () => {
  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <LoadingIndicator delayMs={0} />
      </TestProviders>,
    );
  });
});

/** The inline error alert; the toast stack has its own regions with the same roles. */
function errorBox(): HTMLElement {
  const box = document.querySelector<HTMLElement>('.alert.error');
  if (box === null) throw new Error('No inline error alert is shown');
  return box;
}

describe('ErrorBlock', () => {
  it('shows the message, the request identifier and a retry that calls back', async () => {
    const onRetry = vi.fn();
    const error = new ApiClientError({
      kind: 'api',
      code: 'api.not_found',
      message: 'internal english text',
      status: 404,
      errorClass: 'not_found',
      requestId: '01JC9W4M7Q2V8X1N3K5T6Y0ZAB',
    });
    render(
      <TestProviders>
        <ErrorBlock error={error} onRetry={onRetry} />
      </TestProviders>,
    );
    expect(errorBox()).toHaveTextContent('The requested item was not found.');
    expect(screen.getByText('Request ID: 01JC9W4M7Q2V8X1N3K5T6Y0ZAB')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(onRetry).toHaveBeenCalledOnce();
  });

  it('shows neither a retry button without a callback nor any detail of an unexpected exception', () => {
    render(
      <TestProviders>
        <ErrorBlock error={new TypeError('secret internal detail at /srv/app.js:10')} />
      </TestProviders>,
    );
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
    expect(errorBox()).toHaveTextContent('Something went wrong. Try again.');
    expect(errorBox()).not.toHaveTextContent('secret');
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <ErrorBlock error={new Error('x')} onRetry={() => undefined} />
      </TestProviders>,
    );
  });
});

describe('ErrorBoundary', () => {
  let shouldThrow = true;
  function Broken() {
    if (shouldThrow) throw new Error('rendering failure');
    return <p>Recovered content</p>;
  }

  beforeEach(() => {
    shouldThrow = true;
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('shows a recovery message without the failure detail and recovers on request', async () => {
    render(
      <TestProviders>
        <nav>Menu</nav>
        <ErrorBoundary>
          <Broken />
        </ErrorBoundary>
      </TestProviders>,
    );
    expect(screen.getByText('Menu')).toBeInTheDocument();
    expect(errorBox()).toHaveTextContent('This screen stopped working');
    expect(errorBox()).not.toHaveTextContent('rendering failure');
    shouldThrow = false;
    await userEvent.click(screen.getByRole('button', { name: 'Reload this screen' }));
    expect(screen.getByText('Recovered content')).toBeInTheDocument();
  });

  it('clears the failure when the reset key changes', () => {
    const { rerender } = render(
      <TestProviders>
        <ErrorBoundary resetKey="/a">
          <Broken />
        </ErrorBoundary>
      </TestProviders>,
    );
    expect(errorBox()).toBeInTheDocument();
    shouldThrow = false;
    rerender(
      <TestProviders>
        <ErrorBoundary resetKey="/b">
          <Broken />
        </ErrorBoundary>
      </TestProviders>,
    );
    expect(screen.getByText('Recovered content')).toBeInTheDocument();
  });
});

describe('Value', () => {
  it('shows "—" for a missing value and never zero', () => {
    const { rerender } = render(
      <TestProviders>
        <Value value={null} unit="MHz" />
      </TestProviders>,
    );
    expect(screen.getByRole('img', { name: 'No value available' })).toHaveTextContent('—');
    expect(screen.queryByText('MHz')).not.toBeInTheDocument();
    rerender(
      <TestProviders>
        <Value value={undefined} />
      </TestProviders>,
    );
    expect(screen.getByRole('img', { name: 'No value available' })).toHaveTextContent('—');
  });

  it('shows zero as zero, with its unit', () => {
    render(
      <TestProviders>
        <Value value={0} unit="dB" />
      </TestProviders>,
    );
    expect(screen.getByText('0')).toBeInTheDocument();
    expect(screen.getByText('dB')).toHaveClass('value-unit');
    expect(screen.queryByText('—')).not.toBeInTheDocument();
  });

  it('formats numbers for the language', () => {
    render(
      <TestProviders language="pt-BR">
        <Value value={1234.5} unit="MHz" />
      </TestProviders>,
    );
    expect(screen.getByText(/1\.234,5/)).toBeInTheDocument();
  });

  it('marks estimated, demonstration and stale values', () => {
    render(
      <TestProviders>
        <Value value="12" estimated demo stale />
      </TestProviders>,
    );
    expect(screen.getByText('estimated')).toBeInTheDocument();
    expect(screen.getByText('demonstration')).toBeInTheDocument();
    expect(screen.getByText('outdated')).toBeInTheDocument();
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <Value value={null} />
        <Value value={3} unit="dB" estimated stale />
      </TestProviders>,
    );
  });
});
