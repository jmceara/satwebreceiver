// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import { api as applicationApi } from '../../api';
import { enhancedProductsApi, type EnhancedProductsApi } from '../../api/enhancedProducts';
import { isApiClientError } from '../../api/errors';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';

/** One instance for the application: a new one at each render would reload the notice forever. */
const APPLICATION_PRODUCTS = enhancedProductsApi(applicationApi);

/**
 * The notice of Configuration → Images when built-in automatic rules are missing on this station (task 398), in both
 * interface modes: how many, and the *Add missing built-in rules* action. The count is the list the server returns
 * (`GET /api/v1/images/enhanced-products`, `missingBuiltIn`); the action is `POST .../add-missing`. With no rule
 * missing, or while the list is not read, it shows nothing.
 */
export function MissingBuiltInRules({ api = APPLICATION_PRODUCTS }: { readonly api?: EnhancedProductsApi | undefined }) {
  const { t, formatNumber } = useI18n();
  const toasts = useToast();
  const canProcess = useCan('images.process');
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const load = useCallback((signal: AbortSignal) => api.getState({ signal }), [api]);
  const state = useRequest(load);
  const missing = state.data?.missingBuiltIn ?? [];
  if (missing.length === 0) return null;

  const add = async () => {
    setConfirming(false);
    setBusy(true);
    try {
      const result = await api.addMissing(false);
      toasts.notify({
        role: 'success',
        message:
          result.added.length === 0
            ? t('enhancedProducts.addMissingNothing')
            : t('enhancedProducts.addMissingDone', { names: result.added.map((rule) => rule.name).join(', ') }),
      });
      state.reload();
    } catch (error) {
      toasts.notify({ role: 'error', message: isApiClientError(error) ? error.message : t('enhancedProducts.failed') });
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <Alert tone="attention" title={t('enhancedProducts.missingNoticeTitle')}>
        <p data-testid="missing-built-in-notice">
          {t('enhancedProducts.missingNotice', { count: missing.length })}
        </p>
        <p className="field-help">{t('enhancedProducts.missingNoticeHelp')}</p>
        {canProcess ? (
          <Button
            variant="secondary"
            disabled={busy}
            onClick={() => {
              setConfirming(true);
            }}
          >
            {missing.length === 1
              ? t('enhancedProducts.addMissingOne')
              : t('enhancedProducts.addMissing', { count: formatNumber(missing.length) })}
          </Button>
        ) : (
          <p className="field-help">{t('enhancedProducts.missingNoPermission')}</p>
        )}
      </Alert>
      <ConfirmDialog
        open={confirming}
        title={t('enhancedProducts.addMissingTitle')}
        message={
          <>
            <p>{t('enhancedProducts.addMissingText')}</p>
            <ul data-testid="add-missing-names">
              {missing.map((rule) => (
                <li key={rule.id}>{rule.name}</li>
              ))}
            </ul>
            <p>{t('enhancedProducts.addMissingAnimation')}</p>
          </>
        }
        confirmLabel={t('enhancedProducts.addMissingConfirm')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setConfirming(false);
        }}
        onConfirm={() => void add()}
      />
    </>
  );
}
