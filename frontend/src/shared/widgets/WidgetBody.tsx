// SPDX-License-Identifier: GPL-3.0-or-later

import { Ban, Construction, TriangleAlert } from 'lucide-react';
import { Component, lazy, Suspense, type ComponentType, type ErrorInfo, type LazyExoticComponent, type ReactNode } from 'react';

import { reportInterfaceError } from '../../api/reportError';
import { Button } from '../../components/Button';
import { EmptyState } from '../../components/EmptyState';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { StateBadge } from '../../components/StateBadge';
import { useI18n } from '../../i18n/useI18n';
import type { WidgetDefinition, WidgetProps } from './types';
import type { WidgetVisibility } from './registry';

type Loaded = LazyExoticComponent<ComponentType<WidgetProps<never>>>;

const LOADED = new WeakMap<WidgetDefinition<never>, Loaded>();

/** The code of a widget is loaded when it is first drawn and kept (ADR-044, lazy loading of widget code). */
function loadedOf(definition: WidgetDefinition<never>): Loaded {
  let component = LOADED.get(definition);
  if (component === undefined) {
    component = lazy(definition.load);
    LOADED.set(definition, component);
  }
  return component;
}

function Host({ component: Content, props }: { readonly component: Loaded; readonly props: WidgetProps<never> }) {
  return <Content {...props} />;
}

function Failed({ onRetry }: { readonly onRetry: () => void }) {
  const { t } = useI18n();
  return (
    <div className="widget-failed" role="alert">
      <TriangleAlert className="icon" aria-hidden="true" focusable="false" />
      <p className="widget-failed-title">{t('widgets.state.failedTitle')}</p>
      <p>{t('widgets.state.failedText')}</p>
      <Button size="small" onClick={onRetry}>
        {t('widgets.state.retry')}
      </Button>
    </div>
  );
}

interface BoundaryState {
  readonly failed: boolean;
}

/** One failing widget never breaks the page: its own boundary shows the failure and offers to draw it again. */
export class WidgetBoundary extends Component<
  { readonly children: ReactNode; readonly type: string; readonly onRetry?: () => void },
  BoundaryState
> {
  override state: BoundaryState = { failed: false };

  static getDerivedStateFromError(): BoundaryState {
    return { failed: true };
  }

  override componentDidCatch(error: Error, info: ErrorInfo): void {
    console.error(`The widget ${this.props.type} failed to render`, error, info.componentStack);
    reportInterfaceError(error, `Widget:${this.props.type}`);
  }

  override render(): ReactNode {
    if (this.state.failed) {
      return (
        <Failed
          onRetry={() => {
            this.props.onRetry?.();
            this.setState({ failed: false });
          }}
        />
      );
    }
    return this.props.children;
  }
}

/** The standard state of a widget that cannot render (docs/frontend/navigation.md#standard-states). */
export function StandardState({ state }: { readonly state: 'notImplemented' | 'unsupported' }) {
  const { t } = useI18n();
  return (
    <EmptyState
      icon={state === 'notImplemented' ? Construction : Ban}
      title={state === 'notImplemented' ? t('widgets.state.notImplemented') : t('widgets.state.unsupported')}
      badge={<StateBadge state={state === 'notImplemented' ? 'Not Implemented' : 'Unsupported'} />}
    />
  );
}

/** The content of a widget: its component, or the standard state, inside its own boundary. */
export function WidgetBody({
  definition,
  visibility,
  props,
}: {
  readonly definition: WidgetDefinition<never>;
  readonly visibility: WidgetVisibility;
  readonly props: WidgetProps<never>;
}) {
  if (visibility === 'notImplemented' || visibility === 'unsupported') return <StandardState state={visibility} />;
  return (
    <WidgetBoundary
      type={definition.type}
      onRetry={() => {
        // A load that failed is not kept: the next try asks for the code again.
        LOADED.delete(definition);
      }}
    >
      <Suspense fallback={<LoadingIndicator />}>
        <Host component={loadedOf(definition)} props={props} />
      </Suspense>
    </WidgetBoundary>
  );
}
