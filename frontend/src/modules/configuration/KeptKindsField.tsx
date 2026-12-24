// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleAlert } from 'lucide-react';
import { Fragment, useId } from 'react';

import type { ConfigField } from '../../api/types';
import { Icon } from '../../components/Icon';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';

/**
 * The kinds of product the Advanced mode chooses one by one (task 255), in the order of the list.
 * `storage.keepOnlyImages` (the simple switch) wins over all of them.
 */
export const KEPT_KIND_KEYS = [
  'storage.keepOriginalImageFiles',
  'storage.keepEmwinText',
  'storage.keepEmwinGraphics',
  'storage.keepTextMessages',
  'storage.keepDcsFiles',
  'storage.keepOtherFiles',
] as const;

export const KEEP_ONLY_IMAGES_KEY = 'storage.keepOnlyImages';

export function isKeptKind(key: string): boolean {
  return (KEPT_KIND_KEYS as readonly string[]).includes(key);
}

interface KeptKindsFieldProps {
  /** The kind options the form shows, in the order of the server. */
  readonly fields: readonly ConfigField[];
  readonly checked: (key: string) => boolean;
  readonly onChange: (key: string, value: boolean) => void;
  /** `storage.keepOnlyImages` is on in the form: the list says so and cannot be changed. */
  readonly imagesOnly: boolean;
  /** The problem of one kind, shown under its checkbox. */
  readonly errorOf: (key: string) => string | undefined;
}

/**
 * The list of the kinds stored: satellite images always (shown checked, not removable), then a
 * checkbox per kind. Each checkbox edits one boolean option of the section, saved with it.
 */
export function KeptKindsField({ fields, checked, onChange, imagesOnly, errorOf }: KeptKindsFieldProps) {
  const { t } = useI18n();
  const helpId = useId();
  return (
    <fieldset className="field field-full kind-list" aria-describedby={helpId}>
      <legend className="field-label">{t('configuration.keptKinds.title')}</legend>
      <p className="field-help" id={helpId}>
        {imagesOnly ? t('configuration.keptKinds.imagesOnly') : t('configuration.keptKinds.help')}
      </p>
      <label className="kind-option">
        <input type="checkbox" checked disabled />
        <span>{t('configuration.keptKinds.images')}</span>
      </label>
      {fields.map((field) => {
        const error = errorOf(field.key);
        const errorId = `${helpId}-${field.key}`;
        return (
          <Fragment key={field.key}>
            <label className="kind-option">
              <input
                type="checkbox"
                checked={!imagesOnly && checked(field.key)}
                disabled={imagesOnly}
                aria-invalid={error !== undefined ? true : undefined}
                aria-describedby={error !== undefined ? errorId : undefined}
                onChange={(event) => {
                  onChange(field.key, event.target.checked);
                }}
              />
              <span>
                {t(`configLabel.${field.key}` as TranslationKey)}
                <span className="field-help kind-help">{t(field.descriptionKey as TranslationKey)}</span>
              </span>
            </label>
            {error !== undefined && (
              <p className="field-error" id={errorId}>
                <Icon icon={CircleAlert} />
                {error}
              </p>
            )}
          </Fragment>
        );
      })}
    </fieldset>
  );
}
