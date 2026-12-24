// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

// The simulated receiver has two tones (docs/modules/swr-sdr-hal.md#simulated-driver): 137.125 MHz
// and 137.9125 MHz. Its data is demonstration data, and the screen says so.
const TONE_HZ = 137_125_000;
const DEVICE = 'simulated:sn:SIM-demo';

test.use({ serverConfig: { schemaVersion: 1, sdr: { simulatedDevicesEnabled: true } } });

interface Measured {
  readonly centerHz: number;
  readonly spanHz: number;
  /** Frequency of the strongest bin of the frame, hertz. */
  readonly toneHz: number;
  readonly bins: number;
  /** Format version of the frame and the noise floor estimate it carries, dBFS. */
  readonly version: number;
  readonly noiseFloorDb: number;
  /** Level code of the strongest bin (the format's 0..255 steps above its floor). */
  readonly peakCode: number;
}

/**
 * Subscribes to the binary spectrum channel from the page, as any client would, and returns the
 * center, the span and the frequency of the strongest bin of the next frame.
 */
async function measureFrame(page: Page): Promise<Measured> {
  return page.evaluate(
    (device) =>
      new Promise<Measured>((resolve, reject) => {
        const socket = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/api/v1/ws`);
        socket.binaryType = 'arraybuffer';
        let binaryId = -1;
        const timer = setTimeout(() => {
          socket.close();
          reject(new Error('no spectrum frame within 8 s'));
        }, 8_000);
        socket.onopen = () => {
          socket.send(JSON.stringify({ type: 'subscribe', id: 'e2e', channel: 'spectrum.frames', params: { device, width: 1024 } }));
        };
        socket.onmessage = (event: MessageEvent) => {
          if (typeof event.data === 'string') {
            const message = JSON.parse(event.data) as { type: string; binaryId?: number };
            if (message.type === 'subscribed' && message.binaryId !== undefined) binaryId = message.binaryId;
            return;
          }
          const view = new DataView(event.data as ArrayBuffer);
          if (view.getUint16(2, true) !== binaryId) return;
          const center = view.getFloat64(20, true);
          const span = view.getFloat64(28, true);
          const count = view.getUint32(52, true);
          const fft = view.getUint32(56, true);
          const bins = new Uint8Array(event.data as ArrayBuffer, 108, count);
          let best = 0;
          for (let i = 1; i < count; i += 1) if ((bins[i] ?? 0) > (bins[best] ?? 0)) best = i;
          const toneHz = center + ((best + 0.5) / count - 0.5) * span - (0.5 * span) / Math.max(fft, count);
          clearTimeout(timer);
          socket.close();
          resolve({
            centerHz: center,
            spanHz: span,
            toneHz,
            bins: count,
            version: view.getUint8(0),
            noiseFloorDb: view.getFloat32(72, true),
            peakCode: bins[best] ?? 0,
          });
        };
      }),
    DEVICE,
  );
}

test.describe('Spectrum Analyzer on the simulated receiver', () => {
  // The tests share one server and its receiver: the first connects and configures it.
  test.describe.configure({ mode: 'serial' });

  test('connects the receiver, shows its spectrum live and moves the tone when the center frequency changes', async ({ page }) => {
    await page.goto('/spectrum-analyzer');
    await expect(page.getByRole('heading', { level: 1, name: 'Spectrum Analyzer' })).toBeVisible();

    // The receiver is detected but not connected: the screen offers to connect it.
    await page.getByRole('button', { name: 'Connect' }).click();
    await expect(page.getByText('First configuration')).toBeVisible();
    await page.getByRole('button', { name: 'Start' }).click();

    // Live, at the center frequency chosen, with the demonstration data identified as such.
    await expect(page.getByRole('img', { name: /Spectrum of Simulated SDR/ })).toBeVisible();
    await expect(page.getByText('Simulated: demonstration data')).toBeVisible();
    const readout = page.locator('.spectrum-readout');
    await expect(readout).toContainText('Live');
    await expect(readout).toContainText('137.500000 MHz');
    await expect(readout).toContainText('2.400 MHz');

    // The first tone is where the axis puts it: 375 kHz below the center.
    const first = await measureFrame(page);
    expect(first.centerHz).toBe(137_500_000);
    expect(first.spanHz).toBe(2_400_000);
    expect(Math.abs(first.toneHz - TONE_HZ)).toBeLessThan(first.spanHz / first.bins);

    // The plot is drawn: the trace layer has colored pixels.
    const traced = await page.locator('.spectrum-canvas-trace').evaluate((canvas: HTMLCanvasElement) => {
      const data = canvas.getContext('2d')?.getImageData(0, 0, canvas.width, canvas.height).data;
      if (data === undefined) return 0;
      let count = 0;
      for (let i = 3; i < data.length; i += 4) if ((data[i] ?? 0) > 0) count += 1;
      return count;
    });
    expect(traced).toBeGreaterThan(500);

    // Tuning moves the tone on the axis: the tone stays at 137.125 MHz and the center follows.
    await page.getByRole('textbox', { name: 'Center frequency' }).fill('137.9125');
    await page.getByRole('button', { name: 'Tune' }).click();
    await expect(readout).toContainText('137.912500 MHz');
    const second = await measureFrame(page);
    expect(second.centerHz).toBe(137_912_500);
    expect(Math.abs(second.toneHz - TONE_HZ)).toBeLessThan(second.spanHz / second.bins);
  });

  test('draws the waterfall from the same frames, with the tone at its frequency', async ({ page }) => {
    await page.goto('/spectrum-analyzer');
    await expect(page.getByRole('img', { name: /Waterfall of Simulated SDR/ })).toBeVisible();
    // One row per frame (task 276): wait for a few, read in the Waterfall tab of the display dialog.
    await page.getByRole('button', { name: 'Display' }).click();
    await page.getByRole('dialog').getByRole('tab', { name: 'Waterfall' }).click();
    await expect(page.locator('.waterfall-readout')).toContainText(/([3-9]|[1-9][0-9]+|[0-9],[0-9]{3}) of 2,048 rows/, { timeout: 15_000 });
    await page.getByRole('dialog').getByRole('button', { name: 'Close' }).click();
    const frame = await measureFrame(page);
    // The tone colours a few points of each row, so the picture needs some rows before it can be judged.
    const read = () =>
      page.locator('.waterfall-image').evaluate((canvas: HTMLCanvasElement) => {
        const context = canvas.getContext('2d');
        if (context === null) return { colored: 0, column: -1, width: canvas.width };
        const data = context.getImageData(0, 0, canvas.width, canvas.height).data;
        const columns = new Float64Array(canvas.width);
        let colored = 0;
        for (let y = 0; y < canvas.height; y += 1) {
          for (let x = 0; x < canvas.width; x += 1) {
            const i = (y * canvas.width + x) * 4;
            // The first color of the map is dark blue-violet; level shows as green and red.
            const level = (data[i + 1] ?? 0) + (data[i] ?? 0);
            columns[x] = (columns[x] ?? 0) + level;
            if (level > 200) colored += 1;
          }
        }
        let best = 0;
        // The receiver has its own line at the centre (the DC offset), as bright as the tone: it is left out.
        const centre = columns.length / 2;
        for (let x = 1; x < columns.length; x += 1) if (Math.abs(x - centre) > 4 && (columns[x] ?? 0) > (columns[best] ?? 0)) best = x;
        return { colored, column: best, width: canvas.width };
      });
    await expect.poll(async () => (await read()).colored, { timeout: 20_000 }).toBeGreaterThan(50);
    const brightest = await read();
    const expected = ((frame.toneHz - (frame.centerHz - frame.spanHz / 2)) / frame.spanHz) * brightest.width;
    expect(Math.abs(brightest.column - expected)).toBeLessThan(brightest.width * 0.03);
  });

  test('averages the spectrum on the receiver and shows the noise floor it estimates', async ({ page }) => {
    await page.goto('/spectrum-analyzer');
    await expect(page.getByRole('img', { name: /Spectrum of Simulated SDR/ })).toBeVisible();
    const plain = await measureFrame(page);
    expect(plain.version).toBe(3);
    expect(plain.noiseFloorDb).toBeLessThan(-40);
    await page.getByRole('button', { name: 'Display' }).click();
    await page.getByRole('dialog').getByRole('tab', { name: 'Analysis' }).click();
    await expect(page.getByText(/Noise floor estimate: -\d+\.\d dBFS/)).toBeVisible();

    await page.getByLabel('Averaging', { exact: true }).selectOption('block');
    await page.getByLabel('Spectra per block').selectOption('4');
    await expect(page.getByText('Average of 4 spectra')).toBeVisible();
    // The tone still stands where it was, and the estimate is a level, not a trace of the tone.
    const averaged = await measureFrame(page);
    expect(Math.abs(averaged.toneHz - plain.toneHz)).toBeLessThan(averaged.spanHz / averaged.bins);
    expect(averaged.noiseFloorDb).toBeLessThan(-40);
    expect(Math.abs(averaged.noiseFloorDb - plain.noiseFloorDb)).toBeLessThan(6);

    await page.getByLabel('Averaging', { exact: true }).selectOption('off');
    await expect(page.getByText('Average of 4 spectra')).toBeHidden();
  });

  test('measures the signal quality of a band around the tone and labels it a calculated estimate', async ({ page }) => {
    await page.goto('/spectrum-analyzer');
    await expect(page.getByRole('img', { name: /Spectrum of Simulated SDR/ })).toBeVisible();
    await expect(page.getByText('Calculated estimate')).toBeVisible();
    await page.getByLabel('Band', { exact: true }).selectOption('custom');
    await page.getByLabel('Center frequency (MHz)').fill('137.125');
    await page.getByLabel('Width (kHz)').fill('20');
    await page.getByRole('button', { name: 'Measure this band' }).click();
    await expect(page.getByText(/Measuring 137\.1250 MHz/)).toBeVisible();
    const values = page.getByLabel('Signal quality of the band');
    await expect(values).toBeVisible();
    // The simulated tone is far above its noise: the indicator is good and the SNR is large.
    await expect(values).toContainText('Good');
    const snr = await values.locator('div', { hasText: 'SNR' }).first().locator('dd').innerText();
    expect(Number.parseFloat(snr)).toBeGreaterThan(15);
    await page.getByRole('button', { name: 'Stop measuring' }).click();
    await expect(values).toBeHidden();
  });

  test('shows the constellation panel empty while no pipeline runs, and the server offers its channel', async ({ page }) => {
    await page.goto('/spectrum-analyzer');
    await expect(page.getByRole('heading', { name: 'Constellation' })).toBeVisible();
    await expect(page.getByText('No pipeline running')).toBeVisible();
    // The channel exists and accepts a subscription; with no pipeline nothing is sent.
    const answer = await page.evaluate(
      () =>
        new Promise<unknown>((resolve, reject) => {
          const ws = new WebSocket(`ws://${location.host}/api/v1/ws`);
          ws.onopen = () => {
            ws.send(JSON.stringify({ type: 'subscribe', id: 'c', channel: 'pipelines.constellation' }));
          };
          ws.onmessage = (event) => {
            ws.close();
            resolve(JSON.parse(String(event.data)));
          };
          ws.onerror = () => {
            reject(new Error('websocket error'));
          };
        }),
    );
    expect(answer).toEqual({ type: 'subscribed', id: 'c', channel: 'pipelines.constellation' });
  });

  test('places markers by click, jumps to the tone, and reads the frequency and level', async ({ page }) => {
    await page.goto('/spectrum-analyzer');
    await expect(page.getByRole('img', { name: /Spectrum of Simulated SDR/ })).toBeVisible();
    await expect(page.locator('.spectrum-readout')).toContainText('Live');
    // A click on the spectrum places marker A; the strongest peak of the frame is the tone.
    await page.locator('.marker-area').first().click({ position: { x: 20, y: 20 } });
    const table = page.getByRole('table', { name: 'Markers' });
    await expect(table).toBeVisible();
    await page.getByRole('button', { name: 'Strongest peak for marker A' }).click();
    const frequency = await table.getByRole('row').nth(1).getByRole('cell').first().innerText();
    expect(Math.abs(Number.parseFloat(frequency) * 1e6 - TONE_HZ)).toBeLessThan(25_000);
    await expect(table.getByRole('row').nth(1)).toContainText(/-\d+\.\d dBFS/);
    // The waterfall shows the same marker.
    await expect(page.getByRole('button', { name: /^Marker A at/ })).toHaveCount(2);
  });

  test('changes the gain from the spectrum screen and the level of the spectrum follows', async ({ page }) => {
    await page.goto('/spectrum-analyzer');
    await page.getByRole('button', { name: 'Receiver', exact: true }).click();
    const slider = page.getByRole('slider', { name: 'Overall gain' });
    await expect(slider).toBeVisible();
    const before = await measureFrame(page);
    const start = Number(await slider.inputValue());
    const max = Number(await slider.getAttribute('max'));
    const target = start + 10 <= max ? start + 10 : start - 10;
    await slider.fill(String(target));
    // The command is sent once the control rests; the value is read back from the device.
    await expect.poll(async () => (await measureFrame(page)).peakCode, { timeout: 15_000 }).not.toBe(before.peakCode);
    const after = await measureFrame(page);
    expect(target > start ? after.peakCode > before.peakCode : after.peakCode < before.peakCode).toBe(true);
    await expect(slider).toHaveValue(String(target));
    await expect(page.locator('.alert').filter({ hasText: 'The gain was not changed' })).toHaveCount(0);
  });

  test('pauses and resumes', async ({ page }) => {
    await page.goto('/spectrum-analyzer');
    await expect(page.getByRole('img', { name: /Spectrum of Simulated SDR/ })).toBeVisible();
    await page.getByRole('button', { name: 'Pause' }).click();
    await expect(page.locator('.spectrum-readout')).toContainText('Paused');
    await page.getByRole('button', { name: 'Resume' }).click();
    await expect(page.locator('.spectrum-readout')).toContainText('Live');
  });

  test('has no accessibility violations and does not overflow a phone screen', async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 812 });
    await page.goto('/spectrum-analyzer');
    await expect(page.getByRole('img', { name: /Spectrum of Simulated SDR/ })).toBeVisible();
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow).toBeLessThanOrEqual(0);
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  });
});
