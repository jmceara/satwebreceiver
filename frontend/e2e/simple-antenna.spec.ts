// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { layoutProblems } from './support/layoutAudit';

/**
 * The antenna of the Simple mode (task 441) against the real binary. The sensors of a phone are events given to the page: a
 * computer has none. The station has no reception, so the signal is always missing, as it says.
 */

test.use({
  // Newer browsers ask before they give the sensors of a phone; the person of these tests says yes.
  permissions: ['accelerometer', 'gyroscope', 'magnetometer'],
  serverTag: 'simple-antenna',
  // São Paulo, with the correction of the compass typed by the operator.
  serverConfig: {
    schemaVersion: 1,
    // The test station listens on the network: without this it opens the HTTPS port of the phone, which one test fakes.
    network: { phoneHttpsPort: 0 },
    antenna: { station: { latitude: -23.55, longitude: -46.63 }, pointing: { target: 'goes-19', magneticDeclinationDeg: -22 } },
  },
});

const title = (page: Page) => page.getByRole('heading', { level: 1 });

/**
 * The sensors of these tests are events given to the page. A browser whose computer has no sensor sends an empty event of
 * its own once they are allowed, which would be read as a phone without a compass: the page does not hear it.
 */
test.beforeEach(async ({ context }) => {
  await context.addInitScript(() => {
    // The heading says it is reading before the program listens: `hold` waits for the listener.
    const add = window.addEventListener.bind(window);
    for (const type of ['deviceorientation', 'deviceorientationabsolute'])
      add(type, (event) => {
        if (event.isTrusted) event.stopImmediatePropagation();
      });
    window.addEventListener = (type: string, listener: EventListenerOrEventListenerObject, options?: boolean | AddEventListenerOptions) => {
      if (type === 'deviceorientationabsolute') Object.assign(window, { listening: true });
      add(type, listener, options);
    };
  });
});

/** Holds the phone at a bearing of its compass and at a height, until the smoothed reading settles. */
async function hold(page: Page, compass: number, tilt: number) {
  await page.waitForFunction(() => (window as unknown as { listening?: boolean }).listening === true);
  await page.evaluate(
    ([bearing, height]) => {
      // The clock of the page only goes forward, 16 seconds a time.
      const page = window as unknown as { ahead?: number };
      const now = Date.now;
      page.ahead ??= 0;
      for (let index = 0; index < 80; index += 1) {
        page.ahead += 200;
        const time = now() + page.ahead;
        Date.now = () => time;
        window.dispatchEvent(Object.assign(new Event('deviceorientationabsolute'), { alpha: (720 - bearing) % 360, beta: height, gamma: 0 }));
      }
      Date.now = now;
    },
    [compass, tilt] as const,
  );
}

for (const [width, height, theme, language] of [
  [360, 740, 'dark', 'pt-BR'],
  [390, 844, 'light', 'pt-BR'],
  [820, 1180, 'dark', 'en'],
  [1440, 900, 'light', 'en'],
] as const)
  test(`every screen fits and is accessible, ${String(width)} px, ${theme}, ${language}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await page.addInitScript(
      ([chosenTheme, chosenLanguage]) => {
        window.localStorage.setItem('swr.theme', chosenTheme);
        window.localStorage.setItem('swr.language', chosenLanguage);
      },
      [theme, language] as const,
    );
    const check = async (what: string) => {
      // The great figure of the signal has a line lower than its letters, as in the mockup: the boxes of the lines meet, the letters do not.
      const problems = (await layoutProblems(page)).filter((problem) => !problem.startsWith('drawn over each other: div.sm-percent'));
      expect(problems, what).toEqual([]);
      expect((await new AxeBuilder({ page }).analyze()).violations.map(({ id, nodes }) => `${id} ${nodes.map(({ html }) => html.slice(0, 120)).join(' | ')}`), what).toEqual([]);
    };
    await page.goto('/simple/antenna');
    await expect(page.locator('.sm-direction')).toBeVisible();
    await check('antenna');
    await page.goto('/simple/antenna/align');
    await page.locator('.sm-more summary').first().click();
    await expect(page.locator('.sm-alone')).toBeVisible();
    await check('without the phone');
    await page.goto('/simple/antenna/phone');
    const go = page.locator('.sm-phone-foot .sm-btn').first();
    await expect(go).toHaveClass(/sm-primary/);
    await check('start');
    await go.click();
    await expect(title(page)).toHaveText(/Reading|Lendo/);
    await hold(page, 350, 40);
    await expect(page.locator('.sm-dial')).toBeVisible();
    await check('direction');
    await go.click();
    await expect(page.locator('.sm-tilt')).toBeVisible();
    await check('height');
    await go.click();
    await expect(page.locator('.sm-percent')).toBeVisible();
    await check('signal');
  });

test('the phone goes from the direction to the height and to the signal only by its buttons', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/simple/antenna/align');
  await page.getByRole('link', { name: 'Start' }).click();
  await page.getByRole('button', { name: 'Start' }).click();
  await expect(title(page)).toHaveText('Reading the sensors');
  await hold(page, 350, 40);
  await expect(title(page)).toHaveText(/^Turn left \d+°$/);
  // The compass reads 22 degrees more than the map: GOES-19 is at 306.
  await hold(page, 328, 48);
  await expect(title(page)).toHaveText('Direction right');
  await expect(page.locator('[aria-current="step"]')).toHaveText(/Direction/);
  await page.getByRole('button', { name: 'Continue to the height' }).click();
  await expect(title(page)).toHaveText('Height right');
  await hold(page, 320, 48);
  await expect(page.getByText(/^The direction moved: go back \d+° to the right\.$/)).toBeVisible();
  await expect(page.locator('[aria-current="step"]')).toHaveText(/Height/);
  await page.getByRole('button', { name: 'Continue to the signal' }).click();
  await expect(page.getByText('No signal', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Finish anyway' }).click();
  await expect(page).toHaveURL(/\/simple\/antenna$/);
});

test('the computer shows the code at an address the phone can open, and follows the phone', async ({ page, server }) => {
  // A name of the network, answered by the same station.
  await page.route('http://station.test/**', async (route) => {
    const { pathname, search } = new URL(route.request().url());
    await route.fulfill({ response: await route.fetch({ url: server.url + pathname + search, headers: { ...route.request().headers(), host: new URL(server.url).host } }) });
  });
  await page.goto('/simple/antenna/align');
  // A phone of the tests before counts as connected for 12 seconds.
  await expect(page.getByText('The phone cannot open this address')).toBeVisible({ timeout: 25_000 });
  await page.goto('http://station.test/simple/antenna/align');
  await expect(page.getByRole('img', { name: 'QR code' })).toBeVisible();
  // By plain HTTP no phone lets a page read its compass: it is said before the phone is there.
  await expect(page.getByText('At this address the phone works without the compass')).toBeVisible();
  expect(await layoutProblems(page)).toEqual([]);
  expect((await fetch(`${server.url}/api/v1/antenna/alignment/phone`, { method: 'POST', headers: { 'content-type': 'application/json', origin: server.url }, body: '{}' })).status).toBe(204);
  await expect(page.getByText('Phone connected')).toBeVisible();
});

test('by plain HTTP the code leads the phone to the HTTPS port of the station, with the warning explained', async ({ page, server }) => {
  await page.route('http://station.test/**', async (route) => {
    const { pathname, search } = new URL(route.request().url());
    if (pathname === '/api/v1/system/certificate') {
      await route.fulfill({ json: { https: 'off', secure: false, certificate: null, authorityDownload: false, phonePort: 8791 } });
      return;
    }
    await route.fulfill({ response: await route.fetch({ url: server.url + pathname + search, headers: { ...route.request().headers(), host: new URL(server.url).host } }) });
  });
  await page.goto('http://station.test/simple/antenna/align');
  await expect(page.locator('.sm-note', { hasText: 'The phone will show a warning first' }).locator('.sm-address')).toHaveText('station.test:8791');
  await expect(page.getByRole('img', { name: 'QR code' })).toBeVisible();
  await expect(page.getByText('At this address the phone works without the compass')).toHaveCount(0);
  expect(await layoutProblems(page)).toEqual([]);
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
});

/** The station at a name of the network by HTTPS, with the certificate it says it has. The browser never sees the certificate. */
async function byHttps(page: Page, url: string, certificate: 'off' | 'generated') {
  await page.route('https://station.test/**', async (route) => {
    const { pathname, search } = new URL(route.request().url());
    if (pathname === '/api/v1/system/certificate') {
      await route.fulfill({ json: { https: certificate, secure: true, certificate: null, authorityDownload: certificate === 'generated' } });
      return;
    }
    const headers = { ...route.request().headers(), host: new URL(url).host };
    if ('origin' in headers) headers.origin = url;
    await route.fulfill({ response: await route.fetch({ url: url + pathname + search, headers }) });
  });
}

test('the warning of the phone is explained before the code is read, only where one is expected', async ({ page, server }) => {
  await byHttps(page, server.url, 'generated');
  for (const [width, height] of [[820, 1180], [1440, 900]] as const) {
    await page.setViewportSize({ width, height });
    await page.goto('https://station.test/simple/antenna/align');
    const note = page.locator('.sm-note', { hasText: 'The phone will show a warning first' });
    await expect(note).toBeVisible({ timeout: 25_000 });
    await expect(note.locator('.sm-address')).toHaveText('station.test');
    await expect(page.getByText('Did the phone show a security warning?')).toHaveCount(0);
    // It comes before the code, in the order it is read.
    expect(await note.evaluate((element) => element.compareDocumentPosition(document.querySelector('.sm-qr') ?? element))).toBe(4);
    expect(await layoutProblems(page)).toEqual([]);
    expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  }
  await page.unrouteAll();
  // A proxy in front has a certificate of its own: the station announces nothing.
  await byHttps(page, server.url, 'off');
  await page.goto('https://station.test/simple/antenna/align');
  await expect(page.getByRole('img', { name: 'QR code' })).toBeVisible();
  await expect(page.getByText('The phone will show a warning first')).toHaveCount(0);
  await expect(page.getByText('Did the phone show a security warning?')).toBeVisible();
});

test('the phone points the antenna without a WebSocket, which an iPhone may refuse after the warning', async ({ page }) => {
  await page.routeWebSocket(/\/api\/v1\/ws/, async (socket) => {
    await socket.close();
  });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/simple/antenna/phone');
  await page.getByRole('button', { name: 'Start' }).click();
  await expect(title(page)).toHaveText('Reading the sensors');
  await hold(page, 328, 40);
  await expect(title(page)).toHaveText('Direction right');
  await page.getByRole('button', { name: 'Continue to the height' }).click();
  await hold(page, 328, 48);
  await expect(title(page)).toHaveText('Height right');
  await page.getByRole('button', { name: 'Continue to the signal' }).click();
  await expect(page.getByText('No signal', { exact: true })).toBeVisible();
});
