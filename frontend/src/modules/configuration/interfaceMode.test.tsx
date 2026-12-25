// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { MemoryRouter } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import schemaSample from '../../../../tests/data/api/config-schema.json';
import type { RetentionApi } from '../../api/retention';
import { isConfigSchema } from '../../api/guards';
import type { ConfigDocument, ConfigValidation } from '../../api/types';
import { INTERFACE_MODE_KEY, useInterfaceMode, type InterfaceMode } from '../../shared/interfaceMode';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import type { EnhancedProductsApi, EnhancedProductsState } from '../../api/enhancedProducts';
import { ConfigurationPage, type ConfigurationApi } from './ConfigurationPage';

if (!isConfigSchema(schemaSample)) throw new Error('unexpected sample');
/** The metadata the backend serves (`tests/data/api/config-schema.json`, checked by its contract test). */
const SCHEMA = schemaSample;

beforeEach(() => {
  window.localStorage.clear();
});

const RETENTION_POLICIES = { 'old-images': { enabled: false } };
/** What is stored (task 255), as the server sends it: images only, every kind chosen underneath. */
const KEPT = {
  keepOnlyImages: true,
  keepOriginalImageFiles: true,
  keepEmwinText: true,
  keepEmwinGraphics: true,
  keepTextMessages: true,
  keepDcsFiles: true,
  keepOtherFiles: true,
};
/** The weather bulletin retention (task 212), advanced options the Simple mode hands back unchanged. */
const BULLETINS = {
  bulletinBudgetMib: 256,
  bulletinAlertGraceDays: 3,
  bulletinFollowDays: 30,
  bulletinMaxEventDays: 14,
  bulletinFollow: '',
  bulletinDropClasses: 'other',
  textIndexEnabled: true,
  textIndexFlushSeconds: 60,
  textIndexFlushBatch: 500,
  textIndexBufferRecords: 2000,
  textIndexBufferMib: 16,
  textIndexBulletinDays: 30,
  textIndexDcsDays: 30,
  textIndexMaxMib: 1024,
  textIndexDcsAllPlatforms: true,
  textIndexDcsFilterFile: '',
};

function document(): ConfigDocument {
  return {
    revision: '00ab-1',
    restartPending: [],
    settings: {
      general: { dataDir: 'data', logLevel: 'information' },
      network: { listenAddress: '127.0.0.1', port: 8790, allowedHosts: [], https: 'off', certificateFile: '', privateKeyFile: '', httpRedirectPort: 0, phoneHttpsPort: 8791, trustedProxies: [] },
      interface: { language: 'en' },
      plugins: { goesHritStoreLritFiles: false },
      // Every option of the section at its default, so that the page's Save reaches the server's check.
      database: Object.fromEntries(
        SCHEMA.fields.filter((field) => field.key.startsWith('database.')).map((field) => [field.key.slice('database.'.length), field.default]),
      ),
      storage: { productsDir: 'products', minFreeMib: 512, retentionPolicies: RETENTION_POLICIES, retentionIntervalMinutes: 60, ...KEPT, backupIntervalHours: 24, backupKeep: 7, ...BULLETINS },
      images: {
        thumbnailSize: 256,
        previewMaxSide: 2048,
        tileSize: 256,
        jpegQuality: 85,
        tilesKeepDays: 7,
        animationMaxFrames: 240,
        animationFfmpegPath: '',
        animationMaxExportMib: 200,
        colourFalseColour: true,
        colourInfrared: false,
        colourRegionFd: true,
        colourRegionM1: false,
        colourRegionM2: false,
        colourWaitMinutes: 10,
        discardIncomplete: false,
        minimumCompletePercent: 100,
        enhancedProducts: true,
        enhancementRules: {},
      },
    },
  };
}

const PRODUCTS_STATE: EnhancedProductsState = {
  enabled: true,
  running: true,
  counters: { waiting: 0, done: 3, skipped: 0, givenUp: 0, failed: 0, dropped: 0 },
  backfill: null,
  rules: [],
  compositions: [],
  composites: [],
  maxRules: 32,
  missingBuiltIn: [],
  animationUpgradable: [],
  maxBackfillDays: 31,
};

const PRODUCTS: EnhancedProductsApi = {
  getState: () => Promise.resolve(PRODUCTS_STATE),
  setEnabled: () => Promise.resolve(PRODUCTS_STATE),
  saveRule: () => Promise.reject(new Error('not used')),
  removeRule: () => Promise.resolve(null),
  reset: () => Promise.resolve(PRODUCTS_STATE),
  addMissing: () => Promise.resolve({ added: [], animated: [], state: PRODUCTS_STATE }),
  preview: () => Promise.reject(new Error('not used')),
  countBackfill: () => Promise.resolve({ count: 0, truncated: false }),
  startBackfill: () => Promise.reject(new Error('not used')),
  cancelBackfill: () => Promise.resolve(null),
};

function harness(validation?: ConfigValidation) {
  const save = vi.fn<ConfigurationApi['saveConfigSection']>(() =>
    Promise.resolve({ revision: '00ab-2', changedSections: ['storage'], restartPending: [], warnings: [] }),
  );
  const unused = () => Promise.reject(new Error('not read by this test'));
  const api: ConfigurationApi = {
    getConfig: () => Promise.resolve(document()),
    getConfigSchema: () => Promise.resolve(SCHEMA),
    getMetricsSeries: () => Promise.resolve({ enabled: true, keepDays: 7, flushMinutes: 10, startedAt: '2026-12-24T09:00:00Z', series: [] }),
    getRestartCapability: () => Promise.resolve({ available: false }),
    validateConfigSection: () => Promise.resolve(validation ?? { valid: true, issues: [] }),
    saveConfigSection: save,
    requestRestart: unused,
    getPlatform: unused,
    getSatellites: unused,
    getSdrDevices: unused,
    rescanSdrDevices: unused,
    getSdrCapabilities: unused,
    probeSdrDevice: unused,
    testRemoteSource: () => Promise.reject(new Error('the remote sources are not tested by this test')),
    getPlugins: unused,
    getPlugin: unused,
    getPipelines: unused,
    commandPipeline: unused,
  };
  const getRetention = vi.fn<RetentionApi['getRetention']>(() =>
    Promise.resolve({ state: 'Stopped', reason: null, runningPolicy: null, nextRun: null, intervalMinutes: 60, compactionVerifyFailed: 0, policies: [] }),
  );
  const retention: RetentionApi = {
    getRetention,
    getRetentionRuns: () => Promise.resolve({ items: [], total: 0, nextCursor: null }),
    saveRetentionPolicy: unused,
    removeRetentionPolicy: unused,
    previewRetentionPolicy: unused,
    enableRetentionPolicy: unused,
    disableRetentionPolicy: unused,
    runRetentionPolicy: unused,
    getRetentionProductTypes: () => Promise.resolve({ items: [] }),
    getRetentionSatellites: () => Promise.resolve({ profiles: [] } as never),
    getRetentionRules: () => Promise.resolve({ rules: [] } as never),
  };
  return { api, save, retention, getRetention };
}

type Harness = ReturnType<typeof harness>;

const NO_SOCKET = { subscribe: () => () => undefined };

/** Changes the mode from outside the page, as the switch of the menu does. */
function SimpleModeButton() {
  const { setMode } = useInterfaceMode();
  return (
    <button
      type="button"
      onClick={() => {
        setMode('simple');
      }}
    >
      choose simple
    </button>
  );
}

function page(h: Harness, props: { initialSection?: string; mode?: InterfaceMode } = {}, extra?: ReactNode) {
  return (
    <TestProviders mode={props.mode}>
      {extra}
      <MemoryRouter>
        <ConfigurationPage api={h.api} socket={NO_SOCKET} retention={h.retention} enhancedProducts={PRODUCTS} initialSection={props.initialSection} />
      </MemoryRouter>
    </TestProviders>
  );
}

const settle = () =>
  act(async () => {
    for (let step = 0; step < 12; step += 1) await Promise.resolve();
  });

async function open(h: Harness, props: { initialSection?: string; mode?: InterfaceMode } = {}) {
  render(page(h, props));
  await settle();
}

const go = async (name: string) => {
  fireEvent.click(screen.getByRole('button', { name }));
  await settle();
};

const sections = () =>
  within(screen.getByRole('navigation', { name: 'Configuration sections' }))
    .getAllByRole('button')
    .map((button) => button.textContent);

describe('the Configuration page in the Simple mode', () => {
  it('lists the sections with something simple and opens on General, which holds the only switch of the mode', async () => {
    await open(harness());
    // Processing, Database, Monitoring and Satellite support have advanced options only (owner correction 2026-12-24).
    expect(sections()).toEqual([
      'General',
      'Network',
      'Interface',
      'Security',
      'Reception',
      'SDR',
      'Satellites',
      'Antenna',
      'Storage',
      'Images',
    ]);
    expect(screen.getByRole('heading', { name: 'General' })).toBeInTheDocument();
    const toggle = screen.getByRole('switch', { name: 'Advanced mode' });
    expect(toggle).not.toBeChecked();
    // The layout of list screens (task 323) is listed in this mode too, and only in General.
    expect(screen.getByRole('radiogroup', { name: 'Layout of list screens' })).toBeInTheDocument();
    // Every option of General is advanced: no field and no Save button in the Simple mode.
    expect(screen.queryByRole('textbox', { name: /Data directory/ })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull();
    await go('Interface');
    expect(screen.getByRole('combobox', { name: /Interface language/ })).toBeInTheDocument();
    // The switch is in one place only.
    for (const section of ['Interface', 'Storage', 'Images']) {
      await go(section);
      expect(screen.queryByRole('switch', { name: 'Advanced mode' })).toBeNull();
    }
  });

  it('shows the simple options of Storage, says how many are advanced, and keeps them when saving', async () => {
    const h = harness();
    await open(h);
    await go('Storage');
    expect(screen.getByRole('textbox', { name: /Products directory/ })).toHaveValue('products');
    expect(screen.getByRole('textbox', { name: /Minimum free space/ })).toHaveValue('512');
    expect(screen.queryByRole('textbox', { name: /Retention evaluation interval/ })).toBeNull();
    // Task 255: one switch, on by default, with its sentence; the list of kinds is advanced.
    const keep = screen.getByRole('switch', { name: 'Keep only images' });
    expect(keep).toBeChecked();
    expect(keep).toHaveAccessibleDescription(/Already stored files are not deleted/);
    expect(screen.queryByRole('group', { name: 'Kinds to store' })).toBeNull();
    expect(screen.queryByRole('checkbox', { name: /EMWIN text/ })).toBeNull();
    expect(screen.getByText('24 more options of this section are shown in the Advanced mode (Configuration, General).')).toBeInTheDocument();
    // The retention policy editor is advanced: it is named, not shown. The Simple mode shows its ready choices (task 257).
    expect(screen.getByText(/More retention rules .* are edited in the Advanced mode \(Configuration, General\)\./)).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Cleaning up stored files' })).toBeInTheDocument();
    expect(screen.queryByRole('table', { name: 'Retention policies' })).toBeNull();

    fireEvent.change(screen.getByRole('textbox', { name: /Products directory/ }), { target: { value: 'satellite-images' } });
    await go('Save');
    await settle();
    expect(h.save).toHaveBeenCalledTimes(1);
    const [section, values] = h.save.mock.calls[0] ?? [];
    expect(section).toBe('storage');
    // The hidden options go back unchanged: the server replaces the whole section.
    expect(values).toEqual({
      productsDir: 'satellite-images',
      minFreeMib: 512,
      retentionPolicies: RETENTION_POLICIES,
      retentionIntervalMinutes: 60,
      ...KEPT,
      backupIntervalHours: 24,
      backupKeep: 7,
      ...BULLETINS,
    });
  });

  it('turns Keep only images off and keeps the hidden choices of kinds as they were', async () => {
    const h = harness();
    await open(h);
    await go('Storage');
    fireEvent.click(screen.getByRole('switch', { name: 'Keep only images' }));
    await go('Save');
    await settle();
    const [, values] = h.save.mock.calls[0] ?? [];
    expect(values).toMatchObject({ ...KEPT, keepOnlyImages: false });
  });

  it('shows a hidden option when the server finds a problem in it, so no error is hidden', async () => {
    const h = harness({
      valid: false,
      issues: [{ path: 'storage.retentionIntervalMinutes', code: 'config.out_of_range', params: { min: 5, max: 10080 }, severity: 'error' }],
    });
    await open(h);
    await go('Storage');
    expect(screen.queryByRole('textbox', { name: /Retention evaluation interval/ })).toBeNull();
    await go('Save');
    await settle();
    expect(screen.getByRole('textbox', { name: /Retention evaluation interval/ })).toBeInTheDocument();
    expect(h.save).not.toHaveBeenCalled();
  });

  it('shows the master switch of the enhanced products in Images, not the old switches or the rendition options', async () => {
    await open(harness());
    await go('Images');
    expect(screen.getByRole('switch', { name: 'Colour images like Goestools' })).toBeChecked();
    // The switches of task 252 are compatibility aliases since task 249: kept, never shown.
    expect(screen.queryByRole('switch', { name: 'False colour images (easy mode)' })).toBeNull();
    expect(screen.queryByRole('switch', { name: 'Colour images of mesoscale 1' })).toBeNull();
    expect(screen.queryByRole('textbox', { name: /JPEG quality/ })).toBeNull();
    expect(screen.queryByRole('textbox', { name: /Minutes to wait/ })).toBeNull();
    expect(await screen.findByTestId('enhanced-products-counters')).toBeInTheDocument();
  });

  it('shows the switch to keep only complete images, off, and keeps the hidden percentage when saving (task 256)', async () => {
    const h = harness();
    await open(h);
    await go('Images');
    const keep = screen.getByRole('switch', { name: 'Keep only complete images' });
    expect(keep).not.toBeChecked();
    expect(keep).toHaveAccessibleDescription(/Images already stored are not touched/);
    // The least share of segments is advanced.
    expect(screen.queryByRole('textbox', { name: /Least share of segments/ })).toBeNull();
    fireEvent.click(keep);
    await go('Save');
    await settle();
    expect(h.save).toHaveBeenCalledTimes(1);
    const [section, values] = h.save.mock.calls[0] ?? [];
    expect(section).toBe('images');
    expect(values).toMatchObject({ discardIncomplete: true, minimumCompletePercent: 100, colourWaitMinutes: 10 });
  });

  it('shows the four simple options of Network, says how many are advanced, and keeps them when saving (task 269)', async () => {
    const h = harness();
    await open(h);
    await go('Network');
    expect(screen.queryByText('Advanced screen')).toBeNull();
    expect(screen.getByRole('textbox', { name: /^Listen address/ })).toHaveValue('127.0.0.1');
    expect(screen.getByRole('textbox', { name: /^Port/ })).toHaveValue('8790');
    expect(screen.getByText(/^Allowed host names/)).toBeInTheDocument();
    expect(screen.getByText(/^Trusted reverse proxies/)).toBeInTheDocument();
    // The TLS tuning stays in the Advanced mode.
    expect(screen.queryByRole('textbox', { name: /Certificate file/ })).toBeNull();
    expect(screen.queryByRole('textbox', { name: /Private key file/ })).toBeNull();
    expect(screen.getByText('5 more options of this section are shown in the Advanced mode (Configuration, General).')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('textbox', { name: /^Port/ }), { target: { value: '8800' } });
    await go('Save');
    await settle();
    expect(h.save).toHaveBeenCalledTimes(1);
    const [section, values] = h.save.mock.calls[0] ?? [];
    expect(section).toBe('network');
    expect(values).toEqual({
      listenAddress: '127.0.0.1',
      port: 8800,
      allowedHosts: [],
      https: 'off',
      certificateFile: '',
      privateKeyFile: '',
      httpRedirectPort: 0,
      phoneHttpsPort: 8791,
      trustedProxies: [],
    });
  });

  it('points SDR to the Reception setup, which the button opens (task 293)', async () => {
    const h = harness();
    await open(h);
    await go('SDR');
    expect(screen.getByText('Set up your reception here')).toBeInTheDocument();
    await go('Open the Reception setup');
    await settle();
    expect(screen.getByRole('heading', { name: 'Reception' })).toBeInTheDocument();
    expect(screen.queryByText('Set up your reception here')).toBeNull();
  });

  it.each([
    ['processing', 'Processing'],
    ['database', 'Database'],
    ['monitoring', 'Monitoring'],
    ['plugins', 'Satellite support'],
  ])('opens %s from its address under the banner, listed while it is open', async (id, name) => {
    await open(harness(), { initialSection: id });
    expect(screen.getByRole('heading', { name })).toBeInTheDocument();
    expect(screen.getByText('Advanced screen')).toBeInTheDocument();
    expect(sections()).toContain(name);
    expect(screen.queryByText(/more options? of this section/)).toBeNull();
    await go('Network');
    expect(sections()).not.toContain(name);
  });

  it('shows the options of an advanced section opened from its address, and keeps a problem of the server visible', async () => {
    const h = harness({
      valid: false,
      issues: [{ path: 'database.host', code: 'config.invalid', params: {}, severity: 'error' }],
    });
    await open(h, { initialSection: 'database' });
    await go('Save');
    await settle();
    expect(screen.getByRole('textbox', { name: /Server host/ })).toHaveAttribute('aria-invalid', 'true');
    expect(sections()).toContain('Database');
    expect(h.save).not.toHaveBeenCalled();
  });

  it('shows the Metrics history panel of Monitoring opened from its address', async () => {
    await open(harness(), { initialSection: 'monitoring' });
    expect(screen.getByRole('region', { name: 'Metrics history' })).toBeInTheDocument();
  });

  it('keeps the open section and its problem on screen when the mode changes to Simple', async () => {
    const h = harness({
      valid: false,
      issues: [{ path: 'database.host', code: 'config.invalid', params: {}, severity: 'error' }],
    });
    render(page(h, { initialSection: 'database', mode: 'advanced' }, <SimpleModeButton />));
    await settle();
    await go('Save');
    await settle();
    await go('choose simple');
    expect(screen.getByRole('heading', { name: 'Database' })).toBeInTheDocument();
    expect(screen.getByText('Advanced screen')).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: /Server host/ })).toHaveAttribute('aria-invalid', 'true');
    expect(sections()).toContain('Database');
    expect(sections()).not.toContain('Satellite support');
  });
});

describe('the Configuration page in the Advanced mode', () => {
  it('lists every section and option after the switch is turned on, and keeps the choice', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(screen.getByRole('switch', { name: 'Advanced mode' }));
    await settle();
    expect(window.localStorage.getItem(INTERFACE_MODE_KEY)).toBe('advanced');
    expect(screen.getByRole('radiogroup', { name: 'Layout of list screens' })).toBeInTheDocument();
    expect(sections()).toHaveLength(14);
    await go('Network');
    expect(screen.getByRole('textbox', { name: /Certificate file/ })).toBeInTheDocument();
    expect(screen.queryByText(/more options? of this section/)).toBeNull();
    await go('Storage');
    expect(screen.getByRole('textbox', { name: /Retention evaluation interval/ })).toHaveValue('60');
    expect(screen.queryByText(/more options? of this section/)).toBeNull();
    // The policies are edited in their own screen since task 339 (ADR-038 decision 8): the section links to it
    // and no longer reads them.
    expect(screen.getByRole('link', { name: 'Open Retention Policies' })).toHaveAttribute('href', '/retention-policies');
    expect(h.getRetention).not.toHaveBeenCalled();
    await go('Images');
    expect(screen.getByRole('textbox', { name: /JPEG quality/ })).toHaveValue('85');
  });

  it('shows the least share of segments an incomplete image needs, beside the switch (task 256)', async () => {
    const h = harness();
    await open(h, { mode: 'advanced', initialSection: 'images' });
    expect(screen.getByRole('switch', { name: 'Keep only complete images' })).not.toBeChecked();
    const share = screen.getByRole('textbox', { name: /Least share of segments received/ });
    expect(share).toHaveValue('100');
    expect(share).toHaveAccessibleDescription(/100 keeps complete images only/);
    fireEvent.click(screen.getByRole('switch', { name: 'Keep only complete images' }));
    fireEvent.change(share, { target: { value: '85' } });
    await go('Save');
    await settle();
    const [, values] = h.save.mock.calls[0] ?? [];
    expect(values).toMatchObject({ discardIncomplete: true, minimumCompletePercent: 85 });
  });

  it('shows the kinds to store as a list of checkboxes that Keep only images locks', async () => {
    const h = harness();
    await open(h, { mode: 'advanced', initialSection: 'storage' });
    const list = screen.getByRole('group', { name: 'Kinds to store' });
    const images = within(list).getByRole('checkbox', { name: 'Satellite images (always stored)' });
    expect(images).toBeChecked();
    expect(images).toBeDisabled();
    const kinds = ['Original image files', 'EMWIN text', 'EMWIN graphics', 'Text messages', 'DCS files', 'Other files'];
    for (const kind of kinds) {
      const box = within(list).getByRole('checkbox', { name: new RegExp(`^${kind}`) });
      // Keep only images is on: nothing else is stored, so nothing is shown checked or can change.
      expect(box).not.toBeChecked();
      expect(box).toBeDisabled();
    }
    expect(within(list).getByText(/Keep only images is on/)).toBeInTheDocument();
    // No switch for the kinds: they are only in the list.
    expect(screen.queryByRole('switch', { name: 'EMWIN text' })).toBeNull();

    fireEvent.click(screen.getByRole('switch', { name: 'Keep only images' }));
    for (const kind of kinds) {
      const box = within(list).getByRole('checkbox', { name: new RegExp(`^${kind}`) });
      expect(box).toBeEnabled();
      expect(box).toBeChecked();
    }
    fireEvent.click(within(list).getByRole('checkbox', { name: /^EMWIN graphics/ }));
    fireEvent.click(within(list).getByRole('checkbox', { name: /^DCS files/ }));
    await go('Save');
    await settle();
    const [section, values] = h.save.mock.calls[0] ?? [];
    expect(section).toBe('storage');
    expect(values).toMatchObject({ ...KEPT, keepOnlyImages: false, keepEmwinGraphics: false, keepDcsFiles: false });
  });
});

describe('accessibility of both modes', () => {
  it.each(['simple', 'advanced'] as const)('has no violation in the %s mode in both themes', async (mode) => {
    await expectAccessibleInBothThemes(page(harness(), { mode, initialSection: 'storage' }));
  });
});
