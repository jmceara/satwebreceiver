// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect } from 'react';
import { Link, useInRouterContext } from 'react-router';

import { api as applicationApi } from '../../api';
import { enhancedProductsApi, type EnhancedProductsApi, type EnhancedProductsState } from '../../api/enhancedProducts';
import { isApiClientError } from '../../api/errors';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { useInterfaceMode } from '../../shared/interfaceMode';
import { ENHANCEMENT_PATH } from '../image-enhancement/address';
import { BackfillProgress } from '../enhanced-product-rules/RuleDialogs';
import { BACKFILL_REFRESH_MS } from '../enhanced-product-rules/ruleModel';

/** One instance for the application: a new one at each render would reload the panel forever. */
const APPLICATION_PRODUCTS = enhancedProductsApi(applicationApi);

/** The address of the screen of the rules (task 340). */
export const RULES_PATH = '/enhanced-product-rules';

/**
 * The automatic enhanced products under Configuration → Images (task 249): what the master switch
 * does now, the counters of the runner and the progress of a back-fill (one at a time for the
 * station). The master switch itself is the *Colour images like Goestools* field of the form above.
 * The rules are a collection screen of their own since task 340 (ADR-038 decision 8): where they
 * were, one sentence and a link.
 */
export function EnhancedProductsPanel({ api = APPLICATION_PRODUCTS }: { readonly api?: EnhancedProductsApi | undefined }) {
  const { t, formatNumber } = useI18n();
  const toasts = useToast();
  const { mode } = useInterfaceMode();
  const canProcess = useCan('images.process');
  // The page is always inside the router of the application; a plain address serves where it is shown alone.
  const routed = useInRouterContext();
  const load = useCallback((signal: AbortSignal) => api.getState({ signal }), [api]);
  const state = useRequest(load);
  const data: EnhancedProductsState | null = state.data;
  const running = data?.backfill?.running === true;
  const { reload } = state;
  useEffect(() => {
    if (!running) return undefined;
    const timer = window.setInterval(reload, BACKFILL_REFRESH_MS);
    return () => {
      window.clearInterval(timer);
    };
  }, [running, reload]);

  const cancelBackfill = async () => {
    try {
      await api.cancelBackfill();
      reload();
    } catch (error) {
      toasts.notify({ role: 'error', message: isApiClientError(error) ? error.message : t('enhancedProducts.failed') });
    }
  };
  const link = (to: string, text: string) => (routed ? <Link to={to}>{text}</Link> : <a href={to}>{text}</a>);

  return (
    <section className="enhanced-products" aria-labelledby="enhanced-products-title">
      <h3 id="enhanced-products-title">{t('enhancedProducts.title')}</h3>
      <p>{t('enhancedProducts.intro')}</p>
      {state.status === 'error' && data === null && (
        <Alert tone="error" title={t('enhancedProducts.unavailable')}>
          {isApiClientError(state.error) ? state.error.message : t('enhancedProducts.failed')}
        </Alert>
      )}
      {data === null && state.status !== 'error' && <LoadingIndicator />}
      {data !== null && (
        <>
          <p role="status" data-testid="enhanced-products-state">
            <Badge tone={data.enabled ? 'success' : undefined}>{data.enabled ? t('enhancedProducts.badgeOn') : t('enhancedProducts.badgeOff')}</Badge>{' '}
            {data.enabled
              ? t('enhancedProducts.on', { count: formatNumber(data.rules.filter((rule) => rule.enabled && rule.problem === null).length) })
              : t('enhancedProducts.off')}
          </p>
          <Alert tone="info">{t('enhancedProducts.notMeasurement')}</Alert>
          <p className="field-help">{t('enhancedProducts.format')}</p>
          <p className="field-help">{t('enhancedProducts.credit')}</p>

          <h4>{t('enhancedProducts.counters')}</h4>
          {data.counters === null ? (
            <p className="field-help">{t('enhancedProducts.notRunning')}</p>
          ) : (
            <dl className="key-values" data-testid="enhanced-products-counters">
              {(['done', 'skipped', 'waiting', 'givenUp', 'failed', 'dropped'] as const).map((key) => (
                <div key={key}>
                  <dt>{t(`enhancedProducts.counter.${key}`)}</dt>
                  <dd>{formatNumber(data.counters?.[key] ?? 0)}</dd>
                </div>
              ))}
            </dl>
          )}

          {data.backfill !== null && (
            <BackfillProgress backfill={data.backfill} onCancel={mode === 'advanced' && canProcess ? () => void cancelBackfill() : undefined} />
          )}

          <h4>{t('enhancedProducts.rules')}</h4>
          <p data-testid="enhanced-products-moved">
            {t('enhancedProductRules.moved', { count: formatNumber(data.rules.length) })} {link(RULES_PATH, t('enhancedProductRules.movedLink'))}
          </p>
          <p>{link(ENHANCEMENT_PATH, t('enhancedProducts.manual'))}</p>
        </>
      )}
    </section>
  );
}
