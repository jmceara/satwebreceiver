// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useId, useState } from 'react';

import type { RetentionPolicy } from '../../api/retention';
import { useRequest } from '../../api/useRequest';
import { useI18n } from '../../i18n/useI18n';
import { SimpleSheet } from '../SimpleSheet';
import { useStation } from '../useStation';
import { bytesPerDay, gigabytes, KEEP_DAYS, keepPictures, keptDays, lastPictures } from './pictureTime';
import { useKeptTime } from './texts';
import { FailureNote, useSaving } from './useSaving';

/** How long the pictures stay: three choices, each with the space it takes, about. */
export function KeepSheet({
  policies,
  rules,
  onClose,
  onSaved,
}: {
  readonly policies: readonly RetentionPolicy[];
  /** The rules of every type of picture shown: all of them are kept for the time chosen. */
  readonly rules: readonly string[];
  readonly onClose: () => void;
  readonly onSaved: () => void;
}) {
  const { t } = useI18n();
  const { services } = useStation();
  const time = useKeptTime();
  const group = useId();
  const [chosen, setChosen] = useState<number | null>(() => keptDays(policies));
  const load = useCallback((signal: AbortSignal) => lastPictures(services.api, signal), [services.api]);
  const pictures = useRequest(load);
  const perDay = bytesPerDay(pictures.data ?? []);
  const saving = useSaving(onSaved);
  const days = KEEP_DAYS.find((option) => option === chosen);

  return (
    <SimpleSheet
      title={t('simpleApp.keep.title')}
      onClose={onClose}
      footer={
        <button
          type="button"
          className="sm-btn sm-primary"
          disabled={days === undefined || saving.busy}
          onClick={() => {
            if (days !== undefined) void saving.run(() => keepPictures(services.retention, policies, days, rules));
          }}
        >
          {t('common.save')}
        </button>
      }
    >
      <fieldset className="sm-group">
        <legend className="visually-hidden">{t('simpleApp.keep.time')}</legend>
        {KEEP_DAYS.map((option) => (
          <label key={option} className="sm-choice">
            <input
              type="radio"
              name={group}
              value={option}
              checked={chosen === option}
              onChange={() => {
                setChosen(option);
              }}
            />
            <div>
              <b>{time(option)}</b>
              <p>{t('simpleApp.keep.size', { size: gigabytes(option, perDay) })}</p>
            </div>
          </label>
        ))}
      </fieldset>
      <p className="sm-muted">{t('simpleApp.keep.warning')}</p>
      <FailureNote failure={saving.failure} />
    </SimpleSheet>
  );
}
