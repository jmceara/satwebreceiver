// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import type { ConfigDocument } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { thumbnailUrl } from '../../components/ThumbnailCard';
import { useI18n } from '../../i18n/useI18n';
import { SimpleNote, SimplePill, SimpleSwitch } from '../pieces';
import { PICTURE_TYPES } from '../pictureTypes';
import { SimpleSheet } from '../SimpleSheet';
import { useStation } from '../useStation';
import { CORNERS, markedWith, markLines, readMark, SIZES, type Size } from '../watermark';
import { saveSections, sectionOf } from './stationDocument';
import { FailureNote, useSaving } from './useSaving';

/** The watermark as far as the Simple mode goes; without the permission it is only read. */
export function MarkSheet({
  document,
  canChange,
  onClose,
  onSaved,
}: {
  readonly document: ConfigDocument;
  readonly canChange: boolean;
  readonly onClose: () => void;
  readonly onSaved: () => void;
}) {
  const { t, formatDateTime } = useI18n();
  const { services } = useStation();
  const { api } = services;
  const images = sectionOf(document, 'images');
  const [mark, setMark] = useState(() => readMark(images['watermark']));
  const [opened] = useState(() => Date.now());
  const saving = useSaving(onSaved);
  const example = useRequest(
    useCallback(
      async (signal: AbortSignal) =>
        (await api.getProducts({ rule: [...PICTURE_TYPES[0].rules], media: 'image', sort: 'time', order: 'desc', limit: 1, offset: 0 }, { signal })).items[0] ?? null,
      [api],
    ),
  );
  const lines = markLines(mark, formatDateTime(opened, 'local'));
  const save = () => saving.run(() => saveSections(api, document, [['images', { ...images, watermark: markedWith(images['watermark'], mark) }]]));

  return (
    <SimpleSheet
      title={t('simpleApp.mark.title')}
      onClose={onClose}
      footer={
        canChange ? (
          <button type="button" className="sm-btn sm-primary" disabled={saving.busy || (mark.on && !mark.advanced && lines.length === 0)} onClick={() => void save()}>
            {t('common.save')}
          </button>
        ) : undefined
      }
    >
      <SimpleSwitch
        label={t('simpleApp.mark.sign')}
        help={t('simpleApp.mark.where')}
        state={t(mark.on ? 'simpleApp.mark.on' : 'simpleApp.mark.off')}
        on={mark.on}
        disabled={!canChange}
        onPress={() => {
          setMark({ ...mark, on: !mark.on });
        }}
      />
      {mark.on && mark.advanced && (
        <SimpleNote tone="info" icon="info" title={t('simpleApp.mark.advancedTitle')}>
          <p>{t('simpleApp.mark.advancedText')}</p>
        </SimpleNote>
      )}
      {mark.on && !mark.advanced && (
        <>
          <div className="sm-wm">
            {example.data !== null && <img src={thumbnailUrl(example.data.id)} alt="" />}
            <span className={`sm-wm-${mark.corner} sm-wm-${mark.size}`} aria-hidden="true">
              {lines.join('\n')}
            </span>
          </div>
          <div className="sm-field">
            <label htmlFor="sm-mark-name">{t('simpleApp.mark.name')}</label>
            <input
              id="sm-mark-name"
              value={mark.name}
              maxLength={60}
              autoComplete="off"
              disabled={!canChange}
              onChange={(event) => {
                setMark({ ...mark, name: event.target.value });
              }}
            />
          </div>
          <SimpleSwitch
            label={t('simpleApp.mark.when')}
            help=""
            state={t(mark.when ? 'simpleApp.mark.on' : 'simpleApp.mark.off')}
            on={mark.when}
            disabled={!canChange}
            onPress={() => {
              setMark({ ...mark, when: !mark.when });
            }}
          />
          <div className="sm-option">
            <b>{t('simpleApp.mark.place')}</b>
            <SimplePill
              label={t('simpleApp.mark.place')}
              value={mark.corner}
              options={CORNERS.map((value) => ({ value, text: t(`simpleApp.mark.corner.${value}`) }))}
              onChoose={(corner) => {
                setMark({ ...mark, corner });
              }}
            />
          </div>
          <div className="sm-option">
            <b>{t('simpleApp.mark.size')}</b>
            <SimplePill
              label={t('simpleApp.mark.size')}
              value={mark.size}
              options={(Object.keys(SIZES) as Size[]).map((value) => ({ value, text: t(`simpleApp.mark.sizes.${value}`) }))}
              onChoose={(size) => {
                setMark({ ...mark, size });
              }}
            />
          </div>
          <p className="sm-muted">{t('simpleApp.mark.more')}</p>
        </>
      )}
      <FailureNote failure={saving.failure} />
    </SimpleSheet>
  );
}
