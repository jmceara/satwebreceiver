// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import type { ConfigDocument } from '../../api/types';
import { useI18n } from '../../i18n/useI18n';
import { PlaceFields, type ChosenPlace } from '../first-run/PlaceFields';
import { SimpleSheet } from '../SimpleSheet';
import { useStation } from '../useStation';
import { placeOf, savePlace } from './stationDocument';
import { FailureNote, useSaving } from './useSaving';

/** The place of the station, asked as in the first run. */
export function PlaceSheet({ document, onClose, onSaved }: { readonly document: ConfigDocument; readonly onClose: () => void; readonly onSaved: () => void }) {
  const { t } = useI18n();
  const { services } = useStation();
  const stored = placeOf(document);
  const [chosen, setChosen] = useState<ChosenPlace | null>(null);
  const place = chosen ?? (stored === null ? null : { ...stored, altitude: null });
  const saving = useSaving(onSaved);
  return (
    <SimpleSheet
      title={t('simpleApp.place.title')}
      onClose={onClose}
      footer={
        <button
          type="button"
          className="sm-btn sm-primary"
          disabled={place === null || saving.busy}
          onClick={() => {
            if (chosen === null) onClose();
            else void saving.run(() => savePlace(services.api, document, chosen));
          }}
        >
          {t('simpleApp.place.use')}
        </button>
      }
    >
      <PlaceFields place={place} onChange={setChosen} />
      <FailureNote failure={saving.failure} />
    </SimpleSheet>
  );
}
