// SPDX-License-Identifier: GPL-3.0-or-later

import { createServer, type Server, type Socket } from 'node:net';

import { expect, test } from './fixtures';

// A remote SDR source, from the browser (task 283, ADR-034): an administrator adds a source that points at an
// rtl_tcp server, tests it, connects it, and the station follows the server through a stop and a restart without
// anyone pressing a button. The "server" is a few lines of Node that speak the rtl_tcp greeting and then stream
// bytes; the station connects to it on the loopback address only.

/** The greeting of an rtl_tcp server: `RTL0`, the tuner type (R820T) and its gain count, big-endian. */
const GREETING = Buffer.concat([Buffer.from('RTL0'), Buffer.from([0, 0, 0, 5]), Buffer.from([0, 0, 0, 29])]);

/** A rtl_tcp stand-in: greets each client and streams bytes until it is stopped. */
class FakeRtlTcp {
  private server: Server | null = null;
  private readonly sockets = new Set<Socket>();
  private timer: NodeJS.Timeout | null = null;
  port = 0;

  async start(port = 0): Promise<void> {
    const server = createServer((socket) => {
      this.sockets.add(socket);
      socket.on('close', () => this.sockets.delete(socket));
      socket.on('error', () => undefined);
      // The commands of the client are not needed: they are read and dropped.
      socket.on('data', () => undefined);
      socket.write(GREETING);
    });
    await new Promise<void>((done, fail) => {
      server.once('error', fail);
      server.listen(port, '127.0.0.1', () => {
        done();
      });
    });
    const address = server.address();
    if (address === null || typeof address === 'string') throw new Error('No port was assigned');
    this.port = address.port;
    this.server = server;
    const chunk = Buffer.alloc(4096, 0x7f);
    this.timer = setInterval(() => {
      for (const socket of this.sockets) socket.write(chunk);
    }, 10);
  }

  async stop(): Promise<void> {
    if (this.timer !== null) clearInterval(this.timer);
    this.timer = null;
    for (const socket of this.sockets) socket.destroy();
    const server = this.server;
    this.server = null;
    if (server !== null) await new Promise<void>((done) => server.close(() => { done(); }));
  }
}

test.use({ serverConfig: { schemaVersion: 1 } });

test('adds, tests and connects a remote source, then follows the server through a stop and a restart', async ({ page }) => {
  test.setTimeout(90_000);
  await page.addInitScript(() => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
  });
  const fake = new FakeRtlTcp();
  await fake.start();
  try {
    // The receivers are edited in the SDR Manager (task 328); Configuration → SDR has no sentence that only points there.
    await page.goto('/configuration?section=sdr');
    await expect(page.getByRole('link', { name: 'Open the SDR Manager' })).toHaveCount(0);
    await page.goto('/sdr-manager');
    await expect(page).toHaveURL(/\/sdr-manager$/);
    // The receiver is added in its own dialog (task 295, ADR-035), saved from there.
    await page.getByRole('button', { name: 'Add a remote receiver' }).click();
    const dialog = page.getByRole('dialog', { name: 'New remote receiver' });
    await dialog.getByLabel(/^Name/).fill('Shed receiver');
    await dialog.getByLabel(/^Identifier/).fill('shed');
    await dialog.getByLabel(/^Host/).fill('127.0.0.1');
    await dialog.getByLabel(/^Port/).fill(String(fake.port));
    // A short first wait, so the test does not wait for the default two seconds twice.
    await dialog.getByText('More connection options').click();
    await dialog.getByLabel(/^First wait between attempts/).fill('0.5');
    // A source is tested once saved: there is no test button for it yet.
    await expect(page.getByRole('button', { name: 'Test connection' })).toHaveCount(0);
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await page.getByRole('button', { name: 'Save the change' }).click();
    await expect(dialog).toBeHidden();
    await expect(page.getByText('Configuration saved.').first()).toBeVisible();

    // Tests the saved source from its item: the server greets with its tuner.
    await page.getByRole('list', { name: 'SDR Manager' }).getByRole('button', { name: /Shed receiver/ }).click();
    await page.getByRole('button', { name: 'Test connection' }).click();
    await expect(page.getByText(/The server answered in \d+ ms/)).toBeVisible();
    await expect(page.getByText(/Receiver: .*R820T/)).toBeVisible();

    // Connects it from the SDR Manager: it is listed as a remote source, by its name and address.
    await expect(page.getByRole('heading', { level: 2, name: 'Shed receiver' })).toBeVisible();
    await expect(page.getByText(`127.0.0.1:${String(fake.port)}`, { exact: true })).toBeVisible();
    await expect(page.getByText('Remote · rtl_tcp').first()).toBeVisible();
    await page.getByRole('button', { name: 'Connect', exact: true }).click();
    await expect(page.getByText('Connected.', { exact: true })).toBeVisible();

    // The server stops: the station says it is reconnecting, why, and when it tries again.
    await fake.stop();
    await expect(page.getByText(/Reconnecting: attempt \d+/).first()).toBeVisible({ timeout: 20_000 });
    await expect(page.getByText(/^Last failure: /)).toBeVisible();

    // The server returns on the same port: the source is connected again without a click.
    await fake.start(fake.port);
    await expect(page.getByText('Connected.', { exact: true })).toBeVisible({ timeout: 30_000 });
    await expect(page.getByRole('button', { name: 'Disconnect', exact: true })).toBeVisible();

    // Disconnects it.
    await page.getByRole('button', { name: 'Disconnect', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Connect', exact: true })).toBeVisible();
  } finally {
    await fake.stop();
  }
});
