// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../i18n/useI18n';

/** Where each version and its notes are published. Opened only on a click: the interface never asks it for updates. */
export const RELEASE_NOTES_URL = 'https://github.com/jmceara/satwebreceiver/releases';

/** The version that is running, which opens the notes of the versions in another tab. */
export function VersionLink({ version }: { readonly version: string }) {
  const { t } = useI18n();
  return (
    <a className="version-link" href={RELEASE_NOTES_URL} target="_blank" rel="noopener noreferrer" title={t('layout.releaseNotes')}>
      {version}
      <span className="visually-hidden"> ({t('layout.releaseNotes')})</span>
    </a>
  );
}
