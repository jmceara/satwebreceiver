// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import type { RetentionPolicy } from '../../api/retention';
import type { ConfigDocument } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useI18n } from '../../i18n/useI18n';
import { thumbnailUrl } from '../../components/ThumbnailCard';
import { imagesWith, PICTURE_TYPES, shownTypes, type PictureType, type PictureTypeId } from '../pictureTypes';
import { SimpleSheet } from '../SimpleSheet';
import { useStation } from '../useStation';
import { keepPictures, keptDays } from './pictureTime';
import { saveSections, sectionOf } from './stationDocument';
import { FailureNote, useSaving } from './useSaving';

/** Which types of picture *Images* shows. At least one stays on; without the permission the choice is only read. */
export function TypesSheet({
  document,
  policies,
  canChange,
  onClose,
  onSaved,
}: {
  readonly document: ConfigDocument;
  readonly policies: readonly RetentionPolicy[];
  readonly canChange: boolean;
  readonly onClose: () => void;
  readonly onSaved: () => void;
}) {
  const { t, formatNumber } = useI18n();
  const { services } = useStation();
  const [chosen, setChosen] = useState<ReadonlySet<PictureTypeId>>(() => new Set(shownTypes(document).map((type) => type.id)));
  const saving = useSaving(onSaved);
  const days = keptDays(policies) ?? 2;
  const space = PICTURE_TYPES.reduce((sum, type) => sum + (chosen.has(type.id) ? type.gigabytesPerDay : 0), 0) * days;

  const toggle = (id: PictureTypeId) => {
    const next = new Set(chosen);
    if (!next.delete(id)) next.add(id);
    setChosen(next);
  };
  const save = () =>
    saving.run(async () => {
      await saveSections(services.api, document, [['images', imagesWith(sectionOf(document, 'images'), chosen)]]);
      // A type that now appears is kept as long as the others; one the station keeps already is left as it is.
      const added = PICTURE_TYPES.filter((type) => chosen.has(type.id)).flatMap((type) => type.rules);
      const kept = keptDays(policies);
      if (kept !== null) await keepPictures(services.retention, policies, kept, added.filter((rule) => !policies.some((policy) => policy.rule === rule)));
    });

  return (
    <SimpleSheet
      title={t('simpleApp.types.title')}
      onClose={onClose}
      footer={
        canChange ? (
          <button type="button" className="sm-btn sm-primary" disabled={saving.busy} onClick={() => void save()}>
            {t('common.save')}
          </button>
        ) : undefined
      }
    >
      <p>{t('simpleApp.types.intro')}</p>
      <div className="sm-group">
        {PICTURE_TYPES.map((type) => {
          const on = chosen.has(type.id);
          const only = on && chosen.size === 1;
          return (
            <button
              key={type.id}
              type="button"
              className="sm-type"
              role="switch"
              aria-checked={on}
              disabled={only || !canChange}
              onClick={() => {
                toggle(type.id);
              }}
            >
              <Example type={type} />
              <span>
                <b>{t(`simpleApp.types.name.${type.id}`)}</b>
                <span className="sm-muted">{t(`simpleApp.types.help.${type.id}`)}</span>
                {only && <span className="sm-muted">{t('simpleApp.types.last')}</span>}
              </span>
              <span className="sm-track" />
            </button>
          );
        })}
      </div>
      <p className="sm-muted">{t('simpleApp.types.space', { size: formatNumber(space, { maximumFractionDigits: 1 }), days: formatNumber(days) })}</p>
      <FailureNote failure={saving.failure} />
    </SimpleSheet>
  );
}

/** The newest picture of this type the station has; an empty disc while it has none. */
function Example({ type }: { readonly type: PictureType }) {
  const { services } = useStation();
  const { api } = services;
  const { data } = useRequest(
    useCallback(
      async (signal: AbortSignal) =>
        (await api.getProducts({ rule: [...type.rules], media: 'image', sort: 'time', order: 'desc', limit: 1, offset: 0 }, { signal })).items[0] ?? null,
      [api, type],
    ),
  );
  return data === null ? <span className="sm-type-none" aria-hidden="true" /> : <img src={thumbnailUrl(data.id)} alt="" />;
}
