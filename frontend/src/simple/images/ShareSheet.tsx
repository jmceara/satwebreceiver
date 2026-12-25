// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import { previewUrl } from '../../api/products';
import type { ProductItem } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useI18n } from '../../i18n/useI18n';
import { SimpleIcon } from '../icons';
import { useSimpleLayer } from '../layerContext';
import { SimpleNote } from '../pieces';
import { SimpleSheet } from '../SimpleSheet';
import { DownloadLink, OriginalNote, useDownload } from './DownloadPicture';
import { Earth } from './Earth';
import { pictureName, pictureToSend, sharingOf } from './sharePicture';

/** Sends a picture with the menu of the device, or copies it; downloads it where the browser has neither. */
export function ShareSheet({ picture, onClose }: { readonly picture: ProductItem; readonly onClose: () => void }) {
  const { t } = useI18n();
  const { say } = useSimpleLayer();
  const [can] = useState(sharingOf);
  const download = useDownload(picture);
  const [failed, setFailed] = useState(false);
  // Made before the press: a browser opens its menu only right after one.
  const file = useRequest(
    useCallback(
      async (signal: AbortSignal) =>
        can.send ? new File([await pictureToSend(picture.id, 'image/jpeg', signal)], pictureName(picture.time), { type: 'image/jpeg' }) : null,
      [can.send, picture.id, picture.time],
    ),
  );
  const send = async () => {
    if (file.data === null) return;
    try {
      await navigator.share({ files: [file.data] });
      onClose();
    } catch (error) {
      // The person closed the menu of the device: nothing to say.
      if (!(error instanceof DOMException && error.name === 'AbortError')) setFailed(true);
    }
  };
  const copy = async () => {
    try {
      await navigator.clipboard.write([new ClipboardItem({ 'image/png': pictureToSend(picture.id, 'image/png') })]);
      say(t('simpleApp.pictures.copied'));
      onClose();
    } catch {
      setFailed(true);
    }
  };
  return (
    <SimpleSheet
      title={t('simpleApp.pictures.shareTitle')}
      onClose={onClose}
      footer={
        <>
          {can.send && (
            <button type="button" className="sm-btn sm-primary" disabled={file.data === null} onClick={() => void send()}>
              <SimpleIcon name="share" />
              <span>{t('simpleApp.pictures.choose')}</span>
            </button>
          )}
          {can.copy && (
            <button type="button" className="sm-btn" onClick={() => void copy()}>
              {t('simpleApp.pictures.copy')}
            </button>
          )}
          {!can.send && (
            <DownloadLink className={`sm-btn${can.copy ? '' : ' sm-primary'}`} download={download}>
              <SimpleIcon name="download" />
              <span>{t('simpleApp.pictures.download')}</span>
            </DownloadLink>
          )}
        </>
      }
    >
      <div className="sm-share-earth">
        <Earth src={previewUrl(picture.id)} />
      </div>
      <p className="sm-centred">{t(can.send || can.copy ? 'simpleApp.pictures.onlyPicture' : 'simpleApp.pictures.cannotShare')}</p>
      {!can.send && <OriginalNote className="sm-original" download={download} />}
      {(failed || file.status === 'error') && <SimpleNote tone="warn" icon="warning" title={t('simpleApp.pictures.shareFailed')} alert />}
    </SimpleSheet>
  );
}
