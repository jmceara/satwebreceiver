// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import { useCan } from '../../app/permissions';
import { useI18n } from '../../i18n/useI18n';
import { useRequest } from '../../api/useRequest';
import type { SimpleSignal } from '../reception';
import { SimpleNote } from '../pieces';
import { sectionOf } from '../settings/stationDocument';
import { FailureNote, useSaving } from '../settings/useSaving';
import { useStation } from '../useStation';
import { FULL_DISK, hasBothParts, type Stage } from './pictures';

/** Enough of the last files to hold both parts of one scan. */
const LAST_FILES = 30;

/** Which step the station is at; asked again with each look for a picture. */
export function useStage(signal: SimpleSignal, look: number): Stage {
  const { services } = useStation();
  const { api } = services;
  const { data } = useRequest(
    useCallback(
      async (abort: AbortSignal) => {
        const list = await api.getProducts({ region: [...FULL_DISK], media: 'image', sort: 'time', order: 'desc', limit: LAST_FILES, offset: 0 }, { signal: abort });
        return { look, both: hasBothParts(list.items) };
      },
      [api, look],
    ),
  );
  if (data?.both === true) return 'making';
  return signal === 'good' || signal === 'weak' ? 'receiving' : 'searching';
}

/** A station that does not colour its pictures never shows one here: says so, with the way to change it. */
export function ColourNote() {
  const { t } = useI18n();
  const { services } = useStation();
  const { api } = services;
  const seesStation = useCan('config.view');
  const canChange = useCan('config.change');
  const [on, setOn] = useState(false);
  const document = useRequest(useCallback((signal: AbortSignal) => (seesStation ? api.getConfig({ signal }) : Promise.resolve(null)), [api, seesStation]));
  const saving = useSaving(() => {
    setOn(true);
  });
  if (on || document.data === null || sectionOf(document.data, 'images')['enhancedProducts'] === true) return null;
  const { data } = document;
  return (
    <>
      <FailureNote failure={saving.failure} />
      <SimpleNote
        tone="warn"
        icon="images"
        title={t('simpleApp.pictures.colourOffTitle')}
        action={
          canChange ? (
            <button
              type="button"
              className="sm-btn"
              disabled={saving.busy}
              onClick={() =>
                void saving.run(async () => {
                  await api.saveConfigSection('images', { ...sectionOf(data, 'images'), enhancedProducts: true }, data.revision);
                })
              }
            >
              {t('simpleApp.pictures.colourOn')}
            </button>
          ) : undefined
        }
      >
        {t('simpleApp.pictures.colourOffText')}
      </SimpleNote>
    </>
  );
}
