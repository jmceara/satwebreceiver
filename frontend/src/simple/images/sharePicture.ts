// SPDX-License-Identifier: GPL-3.0-or-later

import { imageUrl } from '../../api/products';

/** The side of the picture that is sent: sharp on a phone, light enough for a message. */
const SENT_SIDE = 2048;

/** What this browser can do with a picture. Browsers share and copy pictures only by HTTPS or on the computer itself. */
export function sharingOf(): { readonly send: boolean; readonly copy: boolean } {
  const probe = new File([], 'picture.jpg', { type: 'image/jpeg' });
  return {
    send: typeof navigator.canShare === 'function' && typeof navigator.share === 'function' && navigator.canShare({ files: [probe] }),
    copy: typeof ClipboardItem === 'function' && 'clipboard' in navigator,
  };
}

/** The picture drawn again: only its pixels are sent, nothing that the file of the station says about it. */
export async function pictureToSend(id: string, type: 'image/jpeg' | 'image/png', signal?: AbortSignal): Promise<Blob> {
  const response = await fetch(imageUrl(id, SENT_SIDE), signal === undefined ? {} : { signal });
  if (!response.ok) throw new Error(`The picture was refused: ${String(response.status)}`);
  const bitmap = await createImageBitmap(await response.blob());
  try {
    const canvas = document.createElement('canvas');
    canvas.width = bitmap.width;
    canvas.height = bitmap.height;
    canvas.getContext('2d')?.drawImage(bitmap, 0, 0);
    return await new Promise<Blob>((resolve, reject) => {
      canvas.toBlob(
        (blob) => {
          if (blob === null) reject(new Error('The picture could not be drawn.'));
          else resolve(blob);
        },
        type,
        0.92,
      );
    });
  } finally {
    bitmap.close();
  }
}

/** `earth-2026-12-24-1400.jpg`, by the clock of the viewer. */
export function pictureName(time: string): string {
  const at = new Date(time);
  const two = (value: number) => String(value).padStart(2, '0');
  return `earth-${String(at.getFullYear())}-${two(at.getMonth() + 1)}-${two(at.getDate())}-${two(at.getHours())}${two(at.getMinutes())}.jpg`;
}
