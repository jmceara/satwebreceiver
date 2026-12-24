// SPDX-License-Identifier: GPL-3.0-or-later

import { useId } from 'react';

import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { cx } from '../../components/cx';
import type { Meaning } from './meaning';

interface ImageMeaningProps {
  readonly meaning: Meaning | null;
  /** What the catalog says of the channel of the image: the text of an image coloured by a table that is not built in. */
  readonly channel?: { readonly name: string; readonly shows: string; readonly uses: string } | null | undefined;
  readonly className?: string | undefined;
}

/**
 * The text right below a coloured image (task 449), for a person who does not know it: what it shows, what the colours
 * say and what it is for. Draws nothing when there is nothing true to say.
 */
export function ImageMeaning({ meaning, channel = null, className }: ImageMeaningProps) {
  const { t } = useI18n();
  const id = useId();
  if (meaning === null || (meaning.kind === 'channel' && channel === null)) return null;
  const lines: { readonly key: string; readonly label: string; readonly text: string }[] = [];
  let title: string;
  if (meaning.kind === 'known') {
    const text = (part: string) => t(`imageMeaning.${meaning.id}.${part}` as TranslationKey);
    title = text('title');
    lines.push(
      { key: 'what', label: t('imageMeaning.what'), text: text('what') },
      { key: 'colours', label: t('imageMeaning.colours'), text: meaning.otherTable === true ? t('imageMeaning.otherTable') : text('colours') },
      { key: 'use', label: t('imageMeaning.use'), text: text('use') },
    );
  } else if (meaning.kind === 'channel' && channel !== null) {
    title = channel.name;
    lines.push(
      { key: 'what', label: t('imageMeaning.what'), text: channel.shows },
      { key: 'colours', label: t('imageMeaning.colours'), text: t('imageMeaning.otherTable') },
      { key: 'use', label: t('imageMeaning.use'), text: channel.uses },
    );
  } else {
    title = t('imageMeaning.composition.title');
    lines.push(
      { key: 'what', label: t('imageMeaning.what'), text: t('imageMeaning.composition.what') },
      { key: 'colours', label: t('imageMeaning.colours'), text: t('imageMeaning.composition.colours') },
    );
  }
  return (
    <section className={cx('image-meaning', className)} aria-labelledby={id}>
      <h2 id={id}>{title}</h2>
      <dl>
        {lines.map((line) => (
          <div key={line.key} data-part={line.key}>
            <dt>{line.label}</dt>
            <dd>{line.text}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}
