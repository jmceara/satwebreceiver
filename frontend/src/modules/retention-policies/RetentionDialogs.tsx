// SPDX-License-Identifier: GPL-3.0-or-later

import type { RetentionPolicy, RetentionPreview } from '../../api/retention';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Modal } from '../../components/Modal';
import { formatBytes } from '../../components/bytes';
import { useI18n } from '../../i18n/useI18n';
import { RetentionPolicyForm } from '../configuration/RetentionPolicyForm';
import type { PolicyForm } from '../configuration/retentionModel';
import type { RetentionChoices } from '../configuration/useRetentionChoices';

/** What the preview dialog confirms. */
export type Confirming = { readonly kind: 'enable' | 'run'; readonly policy: RetentionPolicy };

/**
 * Enabling or running a policy (task 171): the files it would act on now, oldest first, and the
 * confirmation, which sends the digest of this preview. Nothing can be confirmed before the preview
 * is there, nor after it failed.
 */
export function PreviewDialog({
  confirming,
  preview,
  error,
  busy,
  onCancel,
  onConfirm,
}: {
  readonly confirming: Confirming | null;
  readonly preview: RetentionPreview | null;
  readonly error: string | null;
  readonly busy: boolean;
  readonly onCancel: () => void;
  readonly onConfirm: () => void;
}) {
  const { t, formatNumber, formatDateTime } = useI18n();
  const bytes = (value: number) => formatBytes(value, formatNumber);
  const time = (value: string) => formatDateTime(new Date(value), 'utc');
  return (
    <Modal
      open={confirming !== null}
      size="large"
      title={
        confirming?.kind === 'run'
          ? t('retention.preview.runTitle', { name: confirming.policy.name })
          : t('retention.preview.enableTitle', { name: confirming?.policy.name ?? '' })
      }
      closeLabel={t('common.close')}
      onClose={onCancel}
      footer={
        <>
          <Button onClick={onCancel}>{t('common.cancel')}</Button>
          <Button
            variant={confirming?.policy.action === 'compactLossless' ? 'primary' : 'danger'}
            disabled={busy || preview === null}
            onClick={onConfirm}
          >
            {confirming?.kind !== 'run'
              ? t('retention.preview.confirmEnable')
              : confirming.policy.action === 'compactLossless'
                ? t('retention.preview.confirmCompact')
                : t('retention.preview.confirmRun')}
          </Button>
        </>
      }
    >
      {error !== null && (
        <Alert tone="error" title={t('retention.preview.failed')}>
          {error}
        </Alert>
      )}
      {preview === null && error === null && <LoadingIndicator />}
      {preview !== null && (
        <>
          {confirming?.policy.action === 'compactLossless' ? (
            <>
              <Alert tone="attention" title={t('retention.preview.compactTitle')}>
                {t('retention.preview.compactSummary', { count: formatNumber(preview.count), size: bytes(preview.totalBytes) })}
              </Alert>
              <p className="field-help">{t('retention.preview.compactNote')}</p>
              {preview.count > 0 &&
                (preview.estimate === null ? (
                  <p className="field-help">{t('retention.preview.noEstimate')}</p>
                ) : (
                  <p>
                    {t('retention.preview.estimate', {
                      saving: bytes(preview.estimate.savingBytes),
                      samples: formatNumber(preview.estimate.samples),
                    })}
                  </p>
                ))}
            </>
          ) : (
            <Alert tone="attention" title={t('retention.preview.irreversible')}>
              {t('retention.preview.summary', { count: formatNumber(preview.count), size: bytes(preview.totalBytes) })}
            </Alert>
          )}
          {confirming?.kind === 'enable' && (
            <p className="field-help">
              {confirming.policy.action === 'compactLossless' ? t('retention.preview.enableNoteCompact') : t('retention.preview.enableNote')}
            </p>
          )}
          {preview.items.length > 0 && (
            <div className="playback-scroll">
              <table className="playback-table">
                <caption className="visually-hidden">{t('retention.preview.caption')}</caption>
                <thead>
                  <tr>
                    <th scope="col">{t('retention.preview.file')}</th>
                    <th scope="col">{t('retention.preview.productTime')}</th>
                    <th scope="col">{t('retention.preview.size')}</th>
                    <th scope="col">{t('retention.preview.onDisk')}</th>
                  </tr>
                </thead>
                <tbody>
                  {preview.items.map((item) => (
                    <tr key={item.id}>
                      <th scope="row" className="playback-path">
                        {item.area}/{item.path}
                        {item.dependants > 0 && (
                          <span className="field-help"> {t('retention.preview.dependants', { count: formatNumber(item.dependants) })}</span>
                        )}
                      </th>
                      <td>{time(item.productTime)}</td>
                      <td>{bytes(item.sizeBytes)}</td>
                      <td>{item.sizeOnDiskBytes === null ? t('retention.preview.missing') : bytes(item.sizeOnDiskBytes)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {preview.count > preview.items.length && (
            <p className="field-help">
              {t('retention.preview.more', { shown: formatNumber(preview.items.length), count: formatNumber(preview.count) })}
            </p>
          )}
        </>
      )}
    </Modal>
  );
}

/** *New policy* (ADR-035: adding an item keeps its dialog): the editor of task 257; the policy is saved disabled. */
export function NewPolicyDialog({
  form,
  errors,
  busy,
  choices,
  onChange,
  onCancel,
  onSave,
}: {
  readonly form: PolicyForm | null;
  readonly errors: Readonly<Record<string, string>>;
  readonly busy: boolean;
  readonly choices: RetentionChoices;
  readonly onChange: (change: Partial<PolicyForm>) => void;
  readonly onCancel: () => void;
  readonly onSave: () => void;
}) {
  const { t } = useI18n();
  return (
    <Modal
      open={form !== null}
      title={t('retention.form.newTitle')}
      closeLabel={t('common.close')}
      onClose={onCancel}
      footer={
        <>
          <Button onClick={onCancel}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={busy} onClick={onSave}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      {form !== null && (
        <>
          <p className="field-help">{t('retention.form.savedDisabled')}</p>
          <RetentionPolicyForm
            form={form}
            isNew
            errors={errors}
            onChange={onChange}
            satellites={choices.satellites}
            types={choices.types}
            rules={choices.rules}
            choicesFailed={choices.failed}
          />
        </>
      )}
    </Modal>
  );
}
