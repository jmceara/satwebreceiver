// SPDX-License-Identifier: GPL-3.0-or-later

import { Component, type ErrorInfo, type ReactNode } from 'react';

import { reportInterfaceError } from '../api/reportError';
import { useI18n } from '../i18n/useI18n';
import { Alert } from './Alert';
import { Button } from './Button';

function Fallback({ onRecover }: { readonly onRecover: () => void }) {
  const { t } = useI18n();
  return (
    <Alert tone="error" title={t('boundary.title')}>
      <p>{t('boundary.text')}</p>
      <Button size="small" onClick={onRecover}>
        {t('boundary.recover')}
      </Button>
    </Alert>
  );
}

interface ErrorBoundaryProps {
  readonly children: ReactNode;
  /** Changing this value (for example the path) clears a previous failure. */
  readonly resetKey?: string | undefined;
}

interface ErrorBoundaryState {
  readonly failed: boolean;
  readonly resetKey: string | undefined;
}

/**
 * Catches an unexpected rendering failure of a screen and offers to render it again, so the shell
 * (menu, top bar) stays usable. The failure goes to the browser console and to the server log
 * (the `Frontend` category), never to the screen.
 */
export class ErrorBoundary extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  override state: ErrorBoundaryState = { failed: false, resetKey: this.props.resetKey };

  static getDerivedStateFromError(): Partial<ErrorBoundaryState> {
    return { failed: true };
  }

  static getDerivedStateFromProps(
    props: ErrorBoundaryProps,
    state: ErrorBoundaryState,
  ): Partial<ErrorBoundaryState> | null {
    return props.resetKey === state.resetKey ? null : { failed: false, resetKey: props.resetKey };
  }

  override componentDidCatch(error: Error, info: ErrorInfo): void {
    console.error('A screen failed to render', error, info.componentStack);
    reportInterfaceError(error, 'ErrorBoundary');
  }

  override render(): ReactNode {
    if (this.state.failed) {
      return (
        <Fallback
          onRecover={() => {
            this.setState({ failed: false });
          }}
        />
      );
    }
    return this.props.children;
  }
}
