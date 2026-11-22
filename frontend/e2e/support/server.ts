// SPDX-License-Identifier: GPL-3.0-or-later

import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';

/**
 * Starts the real application binary for the end-to-end tests: a free local port, a temporary data
 * directory (deleted at the end) and the web interface embedded in the binary. Nothing is mocked.
 *
 * The binary must have been built after the interface (`npm run build`, then `cargo build`): the
 * interface is embedded at build time. `SWR_E2E_BINARY` selects another binary.
 */

export interface RunningServer {
  /** Origin of the interface, for example `http://127.0.0.1:49152`. */
  readonly url: string;
  /** The temporary data directory of the server (the products are written under it). */
  readonly dataDir: string;
  stop: () => Promise<void>;
  /** Stops the binary and starts it again on the same port and data directory (a restart of the application). */
  restart: () => Promise<void>;
}

const READY_TIMEOUT_MS = 30_000;

function defaultBinary(): string {
  const name = process.platform === 'win32' ? 'satwebreceiver.exe' : 'satwebreceiver';
  const root = resolve(import.meta.dirname, '..', '..', '..', 'target');
  const candidates = [join(root, 'debug', name), join(root, 'release', name)];
  const found = candidates.find((candidate) => existsSync(candidate));
  if (found === undefined) {
    throw new Error(
      `The application binary was not found (${candidates.join(', ')}). ` +
        'Build the interface (npm run build) and then the binary (cargo build), or set SWR_E2E_BINARY.',
    );
  }
  return found;
}

/** Asks the operating system for a free port on the loopback address. */
function freePort(): Promise<number> {
  return new Promise((resolvePort, reject) => {
    const probe = createServer();
    probe.unref();
    probe.once('error', reject);
    probe.listen(0, '127.0.0.1', () => {
      const address = probe.address();
      probe.close(() => {
        if (address !== null && typeof address === 'object') resolvePort(address.port);
        else reject(new Error('No port was assigned'));
      });
    });
  });
}

async function waitUntilReady(url: string, process: ChildProcess): Promise<void> {
  const deadline = Date.now() + READY_TIMEOUT_MS;
  while (Date.now() < deadline) {
    if (process.exitCode !== null) {
      throw new Error(`The application stopped during startup (exit code ${String(process.exitCode)})`);
    }
    try {
      const response = await fetch(`${url}/api/v1/system/info`);
      if (response.ok) return;
    } catch {
      // Not listening yet.
    }
    await new Promise((done) => setTimeout(done, 200));
  }
  throw new Error(`The application did not answer within ${String(READY_TIMEOUT_MS)} ms`);
}

/**
 * Starts the binary. `config` is written as the configuration file of the temporary data directory
 * (for example `{ schemaVersion: 1, sdr: { simulatedDevicesEnabled: true } }` to list the simulated receiver).
 */
export async function startServer(
  config?: Record<string, unknown>,
  files?: Readonly<Record<string, Buffer>>,
  tag = '',
): Promise<RunningServer> {
  const binary = process.env['SWR_E2E_BINARY'] ?? defaultBinary();
  const dataDir = mkdtempSync(join(tmpdir(), tag === '' ? 'swr-e2e-' : `swr-e2e-${tag}-`));
  const port = await freePort();
  const url = `http://127.0.0.1:${String(port)}`;
  if (config !== undefined) {
    writeFileSync(join(dataDir, 'satwebreceiver.json'), JSON.stringify(config));
  }
  // Files the configuration refers to (an IQ file to play back), written before the binary starts.
  for (const [name, content] of Object.entries(files ?? {})) {
    const target = join(dataDir, name);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, content);
  }

  const launch = (): ChildProcess =>
    spawn(binary, [], {
      cwd: dataDir,
      stdio: 'ignore',
      env: {
        ...process.env,
        SATWEBRECEIVER_DATA_DIR: dataDir,
        SATWEBRECEIVER_NETWORK_PORT: String(port),
      },
    });
  let child = launch();

  const halt = async (): Promise<void> => {
    if (child.exitCode === null) {
      const exited = new Promise<void>((done) => child.once('exit', () => { done(); }));
      child.kill();
      await exited;
    }
  };
  const stop = async (): Promise<void> => {
    await halt();
    rmSync(dataDir, { recursive: true, force: true });
  };
  const restart = async (): Promise<void> => {
    await halt();
    child = launch();
    await waitUntilReady(url, child);
  };

  try {
    await waitUntilReady(url, child);
  } catch (error) {
    await stop();
    throw error;
  }
  return { url, dataDir, stop, restart };
}
