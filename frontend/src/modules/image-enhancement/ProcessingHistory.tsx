// SPDX-License-Identifier: GPL-3.0-or-later

import { History, Repeat, Trash2 } from 'lucide-react';
import { useCallback, useState } from 'react';
import { Link, type To } from 'react-router';

import type { OperationList, SavedEnhancement } from '../../api/enhancement';
import type { ProcessingEntry, ProcessingHistory as History_ } from '../../api/processing';
import type { ProductItem } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import { ImagePicker, type PickerApi, type PickerBase } from '../image-comparison/ImagePicker';
import { useRoleLabel } from './CompositionRoles';
import { useSlotLabel } from './compositeText';
import { StepSummary } from './SavedVersions';
import { useNames } from './useNames';

/** What the panel needs from the application. */
export interface ProcessingHistoryApi {
  readonly getProcessingHistory: (id: string, options?: { readonly signal?: AbortSignal }) => Promise<History_>;
  readonly reapplyProcessing: (id: string, version: string) => Promise<SavedEnhancement>;
  readonly deleteDerivedVersion: (id: string, version: string) => Promise<null>;
  /** The descriptors of the operations, to show a parameter in its unit; without them the stored value is shown as it is. */
  readonly getImageOperations?: ((options?: { readonly signal?: AbortSignal }) => Promise<OperationList>) | undefined;
}

interface ProcessingHistoryProps {
  /** The original whose history is shown. */
  readonly productId: string;
  readonly api: ProcessingHistoryApi;
  /** Shows only this version (the viewer of a derived version); its history is the one of its original. */
  readonly only?: string | undefined;
  /** Lets a chain be applied again to another image: the list the other image is chosen from. */
  readonly pickerApi?: PickerApi | undefined;
  readonly base?: PickerBase | undefined;
  readonly viewerTo: (id: string) => To;
  /** Called after a version was added or deleted, so the lists around the panel are read again. */
  readonly onChanged?: (() => void) | undefined;
  /** Called after a version was deleted (the viewer of that version leaves it). */
  readonly onDeleted?: ((version: string) => void) | undefined;
}

type Outcome =
  | { readonly status: 'idle' }
  | { readonly status: 'working' }
  | { readonly status: 'applied'; readonly target: string; readonly version: string; readonly created: boolean }
  | { readonly status: 'deleted' }
  | { readonly status: 'error'; readonly error: unknown };

function Parents({ entry, viewerTo }: { readonly entry: ProcessingEntry; readonly viewerTo: (id: string) => To }) {
  const { t } = useI18n();
  const roleLabel = useRoleLabel();
  const slotLabel = useSlotLabel();
  const label = (role: string | undefined): string | null => {
    if (role === undefined || role === '') return null;
    return entry.kind === 'composition' ? roleLabel(role as Parameters<typeof roleLabel>[0]) : slotLabel(role);
  };
  return (
    <ul className="composition-parents" aria-label={t('imageEnhancement.history.parents')}>
      {entry.parents.map((parent, index) => {
        const name = label(parent.role);
        return (
          <li key={`${String(index)}:${parent.id}`}>
            {name !== null && <strong>{name}: </strong>}
            {parent.available ? (
              <Link to={viewerTo(parent.id)}>{t('imageEnhancement.history.openOriginal')}</Link>
            ) : (
              <Badge tone="error">{t('imageEnhancement.history.originalRemoved')}</Badge>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/**
 * The processing history of an original (task 106): every derived version made from it, with the chain (the
 * operations, their versions and parameters) or the recipe, the parents, the date and the version of the software that
 * made it. A chain can be applied again to another image, and a derived version deleted; the original is never touched.
 */
export function ProcessingHistory({ productId, api, only, pickerApi, base, viewerTo, onChanged, onDeleted }: ProcessingHistoryProps) {
  const { t, formatDateTime } = useI18n();
  const names = useNames();
  const load = useCallback((signal: AbortSignal) => api.getProcessingHistory(productId, { signal }), [api, productId]);
  const history = useRequest(load);
  const loadOperations = useCallback(
    (signal: AbortSignal) => (api.getImageOperations === undefined ? Promise.resolve(null) : api.getImageOperations({ signal })),
    [api],
  );
  const operations = useRequest(loadOperations);
  const [outcome, setOutcome] = useState<Outcome>({ status: 'idle' });
  const [choosing, setChoosing] = useState<ProcessingEntry | null>(null);
  const [deleting, setDeleting] = useState<ProcessingEntry | null>(null);
  const descriptors = operations.status === 'success' && operations.data !== null ? operations.data.operations : [];

  const apply = (entry: ProcessingEntry, target: ProductItem) => {
    setChoosing(null);
    setOutcome({ status: 'working' });
    api.reapplyProcessing(target.id, entry.id).then(
      (result) => {
        setOutcome({ status: 'applied', target: target.id, version: result.version.id, created: result.created });
        history.reload();
        onChanged?.();
      },
      (error: unknown) => {
        setOutcome({ status: 'error', error });
      },
    );
  };

  const remove = (entry: ProcessingEntry) => {
    setDeleting(null);
    setOutcome({ status: 'working' });
    api.deleteDerivedVersion(productId, entry.id).then(
      () => {
        setOutcome({ status: 'deleted' });
        history.reload();
        onChanged?.();
        onDeleted?.(entry.id);
      },
      (error: unknown) => {
        setOutcome({ status: 'error', error });
      },
    );
  };

  const items = history.data === null ? [] : history.data.items.filter((entry) => only === undefined || entry.id === only);
  let body;
  if (history.status === 'error' && history.data === null) {
    body = <ErrorBlock error={history.error} onRetry={history.reload} />;
  } else if (history.data === null) {
    body = <LoadingIndicator />;
  } else if (items.length === 0) {
    body = (
      <EmptyState icon={History} title={t('imageEnhancement.history.emptyTitle')}>
        {t('imageEnhancement.history.emptyText')}
      </EmptyState>
    );
  } else {
    body = (
      <ol className="enhance-versions" data-testid="processing-history">
        {items.map((entry) => (
          <li className="enhance-version" key={entry.id} data-version={entry.id}>
            <div className="enhance-version-head">
              <time dateTime={entry.createdAt}>{formatDateTime(new Date(entry.createdAt), 'utc')}</time>
              <Badge tone="identity">{t(`imageEnhancement.history.kind.${entry.kind}`)}</Badge>
              <span className="enhance-version-facts">{t('imageEnhancement.history.software', { version: entry.softwareVersion })}</span>
            </div>
            {entry.kind === 'chain' ? (
              <ol className="enhance-summary">
                {entry.chain.map((step, index) => (
                  <li key={`${String(index)}:${step.id}`}>
                    {descriptors.length > 0 ? (
                      <StepSummary step={step} operations={descriptors} names={names} />
                    ) : (
                      <strong>{names.operation(step.id)}</strong>
                    )}{' '}
                    {step.version !== undefined && (
                      <span className="enhance-version-facts">{t('imageEnhancement.history.operationVersion', { version: step.version })}</span>
                    )}
                  </li>
                ))}
              </ol>
            ) : (
              <p className="enhance-version-facts">
                {typeof entry.recipe?.['name'] === 'string'
                  ? t('imageEnhancement.versions.recipe', { name: entry.recipe['name'] })
                  : t('imageEnhancement.versions.noRecipe')}
              </p>
            )}
            <Parents entry={entry} viewerTo={viewerTo} />
            {entry.kind === 'chain' && !entry.reapplicable && (
              <p className="enhance-note">{t('imageEnhancement.history.notReapplicable')}</p>
            )}
            <div className="enhance-version-actions">
              <Link className="button button-secondary button-small" to={viewerTo(entry.id)}>
                {t('imageEnhancement.versions.openViewer')}
              </Link>
              <Can permission="images.process">
              {entry.kind === 'chain' && pickerApi !== undefined && base !== undefined && (
                <Button
                  size="small"
                  variant="secondary"
                  disabled={!entry.reapplicable || outcome.status === 'working'}
                  onClick={() => {
                    setChoosing(entry);
                  }}
                >
                  <Icon icon={Repeat} />
                  {t('imageEnhancement.history.reapply')}
                </Button>
              )}
              <Button
                size="small"
                variant="secondary"
                disabled={outcome.status === 'working'}
                onClick={() => {
                  setDeleting(entry);
                }}
              >
                <Icon icon={Trash2} />
                {t('imageEnhancement.history.delete')}
              </Button>
              </Can>
            </div>
          </li>
        ))}
      </ol>
    );
  }

  return (
    <Card>
      <CardHeader title={t('imageEnhancement.history.title')} subtitle={t('imageEnhancement.history.subtitle')} />
      <CardBody>
        {outcome.status === 'working' && <LoadingIndicator />}
        {outcome.status === 'applied' && (
          <Alert tone="success">
            {t(outcome.created ? 'imageEnhancement.history.applied' : 'imageEnhancement.history.appliedBefore')}{' '}
            <Link to={viewerTo(outcome.version)}>{t('imageEnhancement.history.openApplied')}</Link>
          </Alert>
        )}
        {outcome.status === 'deleted' && <Alert tone="success">{t('imageEnhancement.history.deleted')}</Alert>}
        {outcome.status === 'error' && <ErrorBlock error={outcome.error} />}
        {body}
      </CardBody>
      {pickerApi !== undefined && base !== undefined && (
        <ImagePicker
          open={choosing !== null}
          api={pickerApi}
          base={base}
          title={t('imageEnhancement.history.pickerTitle')}
          intro={t('imageEnhancement.history.pickerIntro')}
          onChoose={(product) => {
            if (choosing !== null) apply(choosing, product);
          }}
          onCancel={() => {
            setChoosing(null);
          }}
        />
      )}
      <ConfirmDialog
        open={deleting !== null}
        title={t('imageEnhancement.history.confirmTitle')}
        message={t('imageEnhancement.history.confirmText')}
        confirmLabel={t('common.delete')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setDeleting(null);
        }}
        onConfirm={() => {
          if (deleting !== null) remove(deleting);
        }}
      />
    </Card>
  );
}
