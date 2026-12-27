// SPDX-License-Identifier: GPL-3.0-or-later

import type { Page } from '@playwright/test';

/**
 * What is laid out wrong on the screen shown (task 447), in words; empty when nothing is:
 *
 * - content past the side of the screen that no scrolling box holds. The width is the one asked for, never
 *   `window.innerWidth`: a phone browser widens its page to fit what overflows, so the two always agree;
 * - text wider than the button or the badge that draws it;
 * - two texts drawn over each other.
 */
export async function layoutProblems(page: Page): Promise<string[]> {
  const width = page.viewportSize()?.width ?? 0;
  return page.evaluate((screen) => {
    const found = new Set<string>();
    const nameOf = (element: Element) =>
      `${element.tagName.toLowerCase()}${typeof element.className === 'string' && element.className !== '' ? `.${element.className.trim().split(/\s+/).join('.')}` : ''} "${element.textContent.trim().replace(/\s+/g, ' ').slice(0, 40)}"`;
    const shown = (element: Element) =>
      element.checkVisibility({ opacityProperty: true, visibilityProperty: true }) &&
      element.closest('.visually-hidden, .skip-link, [inert], [aria-hidden="true"], svg, canvas') === null;
    /** The box of `element` cut by every box around it that clips or scrolls. */
    const clipped = (element: Element, box: { left: number; right: number; top: number; bottom: number }) => {
      let { left, right, top, bottom } = box;
      // The element itself counts: a line cut with an ellipsis ends where its own box ends.
      for (let parent: Element | null = element; parent !== null && parent !== document.body; parent = parent.parentElement) {
        const style = getComputedStyle(parent);
        if (style.overflowX === 'visible' && style.overflowY === 'visible') continue;
        const around = parent.getBoundingClientRect();
        if (style.overflowX !== 'visible') {
          left = Math.max(left, around.left);
          right = Math.min(right, around.right);
        }
        if (style.overflowY !== 'visible') {
          top = Math.max(top, around.top);
          bottom = Math.min(bottom, around.bottom);
        }
      }
      return { left, right, top, bottom };
    };
    /** Whether something fixed or sticky holds `element`: it is drawn over the page on purpose. */
    const layerOf = (element: Element): Element | null => {
      for (let node: Element | null = element; node !== null; node = node.parentElement) {
        if (/fixed|sticky|absolute/.test(getComputedStyle(node).position)) return node;
      }
      return null;
    };

    if (document.documentElement.scrollWidth > screen) {
      found.add(`the page is ${String(document.documentElement.scrollWidth)} px wide on a screen of ${String(screen)}`);
    }
    for (const element of document.querySelectorAll('button, .button, .badge, .chip')) {
      if (!shown(element) || element.clientWidth === 0) continue;
      if (element.scrollWidth > element.clientWidth + 1) found.add(`text wider than its box: ${nameOf(element)}`);
    }

    const texts: { element: Element; layer: Element | null; left: number; right: number; top: number; bottom: number }[] = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node !== null; node = walker.nextNode()) {
      const element = node.parentElement;
      if (element === null || (node.textContent ?? '').trim() === '' || !shown(element)) continue;
      const range = document.createRange();
      range.selectNodeContents(node);
      for (const rect of range.getClientRects()) {
        const box = clipped(element, rect);
        if (box.right - box.left < 2 || box.bottom - box.top < 2) continue;
        if (box.right > screen + 1 || box.left < -1) found.add(`past the side of the screen: ${nameOf(element)}`);
        texts.push({ element, layer: layerOf(element), ...box });
      }
    }
    for (let i = 0; i < texts.length; i += 1) {
      for (let j = i + 1; j < texts.length; j += 1) {
        const a = texts[i];
        const b = texts[j];
        if (a === undefined || b === undefined || a.element === b.element || a.layer !== b.layer) continue;
        const across = Math.min(a.right, b.right) - Math.max(a.left, b.left);
        const down = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
        // Lines of text touch by a few pixels of their line height; letters over letters share much more.
        if (across > 3 && down > 0.4 * Math.min(a.bottom - a.top, b.bottom - b.top)) {
          found.add(`drawn over each other: ${nameOf(a.element)} and ${nameOf(b.element)}`);
        }
      }
    }
    return [...found];
  }, width);
}
