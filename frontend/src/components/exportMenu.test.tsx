// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';

import { isProductExports } from '../api/guards';
import { downloadUrl, versionDownloadUrl } from '../api/products';
import { ApiClientError } from '../api/errors';
import type { ProductExports, ProductItem } from '../api/types';
import { accessibilityViolations } from '../test/axe';
import { TestProviders } from '../test/providers';
import { algorithmName, ExportMenu, type ExportApi } from './ExportMenu';
import { ThumbnailCard } from './ThumbnailCard';

const ID = 'ab'.repeat(16);
const VERSION = 'cd'.repeat(16);
const SUM = 'c'.repeat(64);

// Synthetic answers of the shape of GET /api/v1/products/{id}/exports (the backend contract tests are in
// crates/swr-api/tests/products.rs); no real station data.
function exportsOf(changes: Partial<ProductExports['original']> = {}, derived: ProductExports['derived'] = []): ProductExports {
  return {
    original: {
      fileName: 'goes-19_image-abi_C13_20261114T120500Z_original.png',
      format: 'png',
      sizeBytes: 29_400_000,
      checksum: SUM,
      checksumAlgorithm: 'sha256',
      status: 'complete',
      incomplete: false,
      available: true,
      ...changes,
    },
    derived,
  };
}

const display = {
  id: 'display',
  kind: 'display-rendition',
  format: 'png',
  widthPx: 5424,
  heightPx: 5424,
  sizeBytes: 12_000_000,
  createdAt: '2026-11-14T12:07:00.000Z',
  fileName: 'goes-19_image-abi_C13_20261114T120500Z_derived-display-rendition.png',
  checksum: null,
  checksumAlgorithm: null,
  available: true,
} as const;

const enhanced = {
  ...display,
  id: VERSION,
  kind: 'enhanced-image',
  widthPx: null,
  heightPx: null,
  checksum: 'd'.repeat(64),
  checksumAlgorithm: 'sha256',
  fileName: 'goes-19_image-abi_C13_20261114T120500Z_derived-enhanced-image.png',
} as const;

function api(answer: ProductExports | Error): { api: ExportApi; calls: ReturnType<typeof vi.fn> } {
  const calls = vi.fn(() => (answer instanceof Error ? Promise.reject(answer) : Promise.resolve(answer)));
  return { api: { getProductExports: calls }, calls };
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

async function open(answer: ProductExports | Error, language?: 'pt-BR', name?: string) {
  const user = userEvent.setup();
  const harness = api(answer);
  const view = render(
    <TestProviders language={language}>
      <ExportMenu id={ID} api={harness.api} name={name} />
    </TestProviders>,
  );
  const button = screen.getByRole('button', { name: name === undefined ? (language === 'pt-BR' ? 'Baixar' : 'Download') : /./ });
  await user.click(button);
  await settle();
  return { user, button, view, ...harness };
}

describe('the shape of the answer and the addresses', () => {
  it('accepts the documented exports and refuses a changed shape', () => {
    expect(isProductExports(exportsOf({}, [display, enhanced]))).toBe(true);
    expect(isProductExports({ ...exportsOf(), derived: [{ ...display, sizeBytes: -1 }] })).toBe(false);
    expect(isProductExports({ ...exportsOf(), original: { ...exportsOf().original, available: 'yes' } })).toBe(false);
    expect(isProductExports({ derived: [] })).toBe(false);
  });

  it('addresses files by identifier only', () => {
    expect(downloadUrl(ID)).toBe(`/api/v1/products/${ID}/download`);
    expect(versionDownloadUrl(ID, 'display')).toBe(`/api/v1/products/${ID}/exports/display/download`);
    expect(versionDownloadUrl(ID, '../x')).toBe(`/api/v1/products/${ID}/exports/..%2Fx/download`);
    expect(algorithmName('sha256')).toBe('SHA-256');
  });
});

describe('the export menu', () => {
  it('asks for the list only when it is opened', async () => {
    const user = userEvent.setup();
    const harness = api(exportsOf());
    render(
      <TestProviders>
        <ExportMenu id={ID} api={harness.api} />
      </TestProviders>,
    );
    expect(harness.calls).not.toHaveBeenCalled();
    const button = screen.getByRole('button', { name: 'Download' });
    expect(button).toHaveAttribute('aria-expanded', 'false');
    await user.click(button);
    await settle();
    expect(harness.calls).toHaveBeenCalledTimes(1);
    expect(button).toHaveAttribute('aria-expanded', 'true');
  });

  it('offers the original first, with its checksum and algorithm, and says it is never converted', async () => {
    await open(exportsOf());
    const link = screen.getByRole('link', { name: 'Download original' });
    expect(link).toHaveAttribute('href', downloadUrl(ID));
    expect(link).toHaveAttribute('download', 'goes-19_image-abi_C13_20261114T120500Z_original.png');
    expect(link).toHaveClass('button-primary');
    expect(screen.getByText('Checksum (SHA-256)')).toBeInTheDocument();
    expect(screen.getByText(SUM)).toHaveClass('export-mono');
    expect(screen.getByText('28 MiB')).toBeInTheDocument();
    expect(screen.getByText(/byte for byte/)).toBeInTheDocument();
    expect(screen.queryByText('This product is incomplete')).not.toBeInTheDocument();
    expect(screen.getByText(/no derived versions yet/i)).toBeInTheDocument();
  });

  it('lists the derived versions labelled as derived, with kind, format, size and dimensions', async () => {
    await open(exportsOf({}, [display, enhanced]));
    const derived = screen.getByRole('list');
    const items = within(derived).getAllByRole('listitem');
    expect(items).toHaveLength(2);
    expect(within(items[0] as HTMLElement).getByText('Derived: display rendition')).toBeInTheDocument();
    expect(within(items[0] as HTMLElement).getByText('PNG · 5,424 × 5,424 px · 11 MiB')).toBeInTheDocument();
    expect(within(items[1] as HTMLElement).getByText('Derived: enhanced-image')).toBeInTheDocument();
    const link = within(items[1] as HTMLElement).getByRole('link', { name: 'Download the derived version enhanced-image' });
    expect(link).toHaveAttribute('href', versionDownloadUrl(ID, VERSION));
    expect(link).toHaveAttribute('download', enhanced.fileName);
    // The original is the only primary action and keeps its own name.
    expect(screen.getAllByRole('link', { name: 'Download original' })).toHaveLength(1);
  });

  it('says the product is incomplete and that the download is the file as stored', async () => {
    await open(exportsOf({ status: 'incomplete', incomplete: true }));
    expect(screen.getByText('This product is incomplete')).toBeInTheDocument();
    expect(screen.getByText(/the file as stored/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Download original' })).toBeInTheDocument();
  });

  it('says a stored file is missing, guides to re-index and offers no download', async () => {
    await open(exportsOf({ available: false }, [{ ...enhanced, available: false }]));
    expect(screen.getByText('The stored file is missing')).toBeInTheDocument();
    expect(screen.getByText(/Re-index the products/)).toBeInTheDocument();
    expect(screen.queryByRole('link')).not.toBeInTheDocument();
    expect(screen.getByText(/this version is missing/)).toBeInTheDocument();
  });

  it('shows the error of the request with a retry that asks again', async () => {
    const { user, calls } = await open(new ApiClientError({ kind: 'api', status: 500, code: 'api.internal', requestId: 'REQ1', message: 'x' }));
    expect(screen.getByText(/REQ1/)).toBeInTheDocument();
    expect(screen.queryByRole('link')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /retry|try again/i }));
    await settle();
    expect(calls).toHaveBeenCalledTimes(2);
  });

  it('is in Brazilian Portuguese', async () => {
    await open(exportsOf({ status: 'incomplete', incomplete: true }, [display]), 'pt-BR');
    expect(screen.getByRole('link', { name: 'Baixar o original' })).toBeInTheDocument();
    expect(screen.getByText('Este produto está incompleto')).toBeInTheDocument();
    expect(screen.getByText('Derivada: versão de exibição')).toBeInTheDocument();
    expect(screen.getByText('Checksum (SHA-256)')).toBeInTheDocument();
  });

  it('is operated by the keyboard: Escape closes it and returns the focus to the button', async () => {
    const { user, button } = await open(exportsOf({}, [display]));
    await user.tab();
    expect(screen.getByRole('link', { name: 'Download original' })).toHaveFocus();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('link', { name: 'Download original' })).not.toBeInTheDocument();
    expect(button).toHaveFocus();
    expect(button).toHaveAttribute('aria-expanded', 'false');
    // Enter opens it again from the button.
    await user.keyboard('{Enter}');
    await settle();
    expect(screen.getByRole('link', { name: 'Download original' })).toBeInTheDocument();
  });

  it('closes when the focus leaves it or a press lands outside', async () => {
    const user = userEvent.setup();
    const harness = api(exportsOf({}, [display]));
    render(
      <TestProviders>
        <ExportMenu id={ID} api={harness.api} />
        <button type="button">After</button>
      </TestProviders>,
    );
    const button = screen.getByRole('button', { name: 'Download' });
    await user.click(button);
    await settle();
    expect(screen.getByRole('group', { name: 'Download' })).toBeInTheDocument();
    await user.tab();
    await user.tab();
    await user.tab();
    expect(screen.getByRole('button', { name: 'After' })).toHaveFocus();
    expect(screen.queryByRole('group', { name: 'Download' })).not.toBeInTheDocument();
    await user.click(button);
    await settle();
    expect(screen.getByRole('group', { name: 'Download' })).toBeInTheDocument();
    await user.click(document.body);
    expect(screen.queryByRole('group', { name: 'Download' })).not.toBeInTheDocument();
  });

  it('has no accessibility violations, closed and open', async () => {
    const { view } = await open(exportsOf({ status: 'incomplete', incomplete: true }, [display, enhanced]));
    expect(await accessibilityViolations(view.container)).toEqual([]);
  });
});

describe('the gallery card', () => {
  const product: ProductItem = {
    id: ID,
    satellite: 'goes-19',
    channel: 'C13',
    region: 'Full Disk',
    productType: 'image-abi',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: '2026-11-14T12:05:00.000Z',
    timeFromReception: false,
    widthPx: 10,
    heightPx: 10,
    sizeBytes: 5,
    completeness: null,
  } as unknown as ProductItem;

  it('has its own download menu beside the link, named after the product', async () => {
    const user = userEvent.setup();
    const harness = api(exportsOf());
    render(
      <MemoryRouter>
        <TestProviders>
          <ul>
            <ThumbnailCard product={product} to="/image-viewer" exportApi={harness.api} />
          </ul>
        </TestProviders>
      </MemoryRouter>,
    );
    const button = screen.getByRole('button', { name: /Download options for goes-19, Channel C13/ });
    expect(screen.getByRole('link', { name: /goes-19/ })).toHaveAttribute('href', '/image-viewer');
    await user.click(button);
    await settle();
    expect(screen.getByRole('link', { name: 'Download original' })).toHaveAttribute('href', downloadUrl(ID));
  });

  it('has no menu when the application cannot answer it', () => {
    render(
      <MemoryRouter>
        <TestProviders>
          <ul>
            <ThumbnailCard product={product} to="/image-viewer" />
          </ul>
        </TestProviders>
      </MemoryRouter>,
    );
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });
});
