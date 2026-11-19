// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import { annotateStep, type ChainStep, type SavedEnhancement } from '../../api/enhancement';
import { versionDownloadUrl } from '../../api/products';

/** What the download with the legend needs from the API: to store a chain as a derived version (task 096). */
export type SaveApi = (id: string, chain: readonly ChainStep[]) => Promise<SavedEnhancement>;

export type DownloadState = 'idle' | 'busy' | 'failed';

/** Starts the download of an address: a link the browser follows with the name the server gives. */
export function startDownload(url: string): void {
  const link = document.createElement('a');
  link.href = url;
  link.download = '';
  link.rel = 'noopener';
  document.body.append(link);
  link.click();
  link.remove();
}

/**
 * "Download with legend" (task 248): the chain that made the colour version, with the annotation step appended, is stored as a
 * derived version of the original (the same chain is the same version, so asking twice stores nothing twice) and that version is
 * downloaded. The version in view and the original are never changed.
 */
export function useDownloadWithLegend(
  save: SaveApi | undefined,
  original: string | undefined,
  chain: readonly ChainStep[] | null,
  language: string,
  start: (url: string) => void = startDownload,
): { readonly state: DownloadState; readonly run: (() => void) | null } {
  const [state, setState] = useState<DownloadState>('idle');
  const ready = save !== undefined && original !== undefined && chain !== null && chain.length > 0;
  const run = useCallback(() => {
    if (!ready) return;
    setState('busy');
    save(original, [...chain, annotateStep(language)]).then(
      (saved) => {
        setState('idle');
        start(versionDownloadUrl(original, saved.version.id));
      },
      () => {
        setState('failed');
      },
    );
  }, [ready, save, original, chain, language, start]);
  return { state, run: ready ? run : null };
}
