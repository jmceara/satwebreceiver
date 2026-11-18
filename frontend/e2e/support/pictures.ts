// SPDX-License-Identifier: GPL-3.0-or-later

import type { Locator } from '@playwright/test';
import { expect } from '@playwright/test';

/** Waits until the picture is shown and decoded and returns its natural size. */
export async function loaded(image: Locator): Promise<[number, number]> {
  await expect(image).toBeVisible({ timeout: 20_000 });
  await expect.poll(async () => image.evaluate((element: HTMLImageElement) => element.complete && element.naturalWidth > 0)).toBe(true);
  return image.evaluate((element: HTMLImageElement) => [element.naturalWidth, element.naturalHeight] as [number, number]);
}

/** How many sampled pixels of a loaded image have channels that differ by more than 12 (a gray one has none). */
export async function colouredSamples(image: Locator): Promise<number> {
  return image.evaluate((element: HTMLImageElement) => {
    const canvas = document.createElement('canvas');
    canvas.width = element.naturalWidth;
    canvas.height = element.naturalHeight;
    const context = canvas.getContext('2d');
    if (context === null) return -1;
    context.drawImage(element, 0, 0);
    const data = context.getImageData(0, 0, canvas.width, canvas.height).data;
    let coloured = 0;
    for (let i = 0; i < data.length; i += 4) {
      const [r = 0, g = 0, b = 0] = [data[i], data[i + 1], data[i + 2]];
      if (Math.abs(r - g) > 12 || Math.abs(g - b) > 12) coloured += 1;
    }
    return coloured;
  });
}
