// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { isProductHistory, isProductMetadata } from '../../api/guards';
import type { HistoryEntry, ProductHistory, ProductMetadata } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { MetadataPanel, type MetadataApi } from './MetadataPanel';
import { filterSections, historyDetail } from './metadataModel';

const ID = 'ab'.repeat(16);
const HOSTILE = '<img src=x onerror=alert(1)><script>alert(2)</script>';

// Synthetic answers of the shape of GET /api/v1/products/{id}/metadata and /history (the backend
// contract tests are in crates/swr-api/tests/products.rs); no real station data.
function metadata(changes: Partial<ProductMetadata> = {}): ProductMetadata {
  return {
    id: ID,
    product: {
      satellite: 'goes-19',
      channel: 'C13',
      region: 'Full Disk',
      productType: 'image-abi',
      format: 'png',
      status: 'complete',
      time: '2026-11-14T12:05:00.000Z',
      timeFromReception: false,
      widthPx: 5424,
      heightPx: 5424,
      bitDepth: 16,
    },
    file: {
      format: 'png',
      sizeBytes: 29_400_000,
      checksum: 'c'.repeat(64),
      checksumAlgorithm: 'sha256',
      path: 'products/goes-19/2026/a.png',
      storedAt: '2026-11-14T12:06:00.000Z',
    },
    reception: { reception: 'reception-1', status: 'complete', plugin: 'goes-hrit' },
    sourceHeaders: [
      { name: 'image.channel', value: 'C13', truncated: false, replaced: false },
      { name: 'note', value: HOSTILE, truncated: false, replaced: false },
      { name: 'odd', value: 'bad�value', truncated: false, replaced: true },
      { name: 'long', value: 'xxxx', truncated: true, replaced: false },
    ],
    derivedVersions: [{ id: 'd1', kind: 'preview', sizeBytes: 12_000, createdAt: '2026-11-14T12:07:00.000Z' }],
    ...changes,
  };
}

const entry = (seq: number, type: string, detail: Record<string, unknown> = {}): HistoryEntry => ({
  seq,
  time: `2026-11-14T12:0${String(seq)}:00.000Z`,
  type,
  detail,
});

function history(items: readonly HistoryEntry[], total = items.length, offset = 0): ProductHistory {
  return { items, total, offset, limit: 50 };
}

interface Harness {
  readonly api: MetadataApi;
  readonly getProductMetadata: ReturnType<typeof vi.fn<MetadataApi['getProductMetadata']>>;
  readonly getProductHistory: ReturnType<typeof vi.fn<MetadataApi['getProductHistory']>>;
}

function harness(m: ProductMetadata = metadata(), h: ProductHistory = history([entry(3, 'indexed', { status: 'complete' }), entry(2, 'stored', { sizeBytes: 5 }), entry(1, 'received', { plugin: 'goes-hrit' })])): Harness {
  const getProductMetadata = vi.fn<MetadataApi['getProductMetadata']>(() => Promise.resolve(m));
  const getProductHistory = vi.fn<MetadataApi['getProductHistory']>(() => Promise.resolve(h));
  return { api: { getProductMetadata, getProductHistory }, getProductMetadata, getProductHistory };
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

function show(h: Harness, language?: 'pt-BR') {
  const user = userEvent.setup();
  const view = render(
    <TestProviders language={language}>
      <MetadataPanel id={ID} api={h.api} />
    </TestProviders>,
  );
  return { user, ...view };
}

afterEach(() => {
  vi.unstubAllGlobals();
});

const value = (label: string): HTMLElement => screen.getByText(label, { selector: 'dt' }).nextElementSibling as HTMLElement;

describe('the shapes of the answers', () => {
  it('accepts the documented metadata and history and refuses a changed shape', () => {
    expect(isProductMetadata(metadata())).toBe(true);
    expect(isProductMetadata({ ...metadata(), sourceHeaders: [{ name: 'a' }] })).toBe(false);
    expect(isProductMetadata({ ...metadata(), file: { ...metadata().file, sizeBytes: -1 } })).toBe(false);
    expect(isProductMetadata({ ...metadata(), reception: { ...metadata().reception, status: 'done' } })).toBe(false);
    expect(isProductHistory(history([entry(1, 'received')]))).toBe(true);
    expect(isProductHistory({ ...history([entry(1, 'received')]), items: [{ seq: 0, time: 't', type: 'x', detail: {} }] })).toBe(false);
    expect(isProductHistory({ ...history([]), detail: 1, total: 'x' })).toBe(false);
  });
});

describe('the filter and the detail of an entry', () => {
  const sections = [
    { id: 'a', title: 'A', empty: '', rows: [{ key: '1', label: 'Channel', value: 'C13', marks: [] }, { key: '2', label: 'Region', value: null, marks: [] }] },
    { id: 'b', title: 'B', empty: 'none', rows: [] },
  ] as const;

  it('keeps every section without a filter and only the matching rows with one', () => {
    expect(filterSections(sections, '')).toHaveLength(2);
    expect(filterSections(sections, '  ')).toHaveLength(2);
    const found = filterSections(sections, 'c13');
    expect(found).toHaveLength(1);
    expect(found[0]?.rows.map((row) => row.key)).toEqual(['1']);
    expect(filterSections(sections, 'region')[0]?.rows.map((row) => row.key)).toEqual(['2']);
    expect(filterSections(sections, 'nothing')).toEqual([]);
  });

  it('shows a detail as text and a status in the words of the interface', () => {
    expect(historyDetail(entry(1, 'rendition_created', { kind: 'preview', maxSide: 32, nested: { a: 1 } }), (s) => s)).toEqual([
      ['kind', 'preview'],
      ['maxSide', '32'],
      ['nested', '{"a":1}'],
    ]);
    expect(historyDetail(entry(1, 'status_changed', { from: 'in_progress', to: 'complete' }), (s) => s.toUpperCase())).toEqual([
      ['from', 'IN_PROGRESS'],
      ['to', 'COMPLETE'],
    ]);
  });
});

describe('the metadata panel', () => {
  it('asks for nothing until it is opened, then shows the sections with their values', async () => {
    const h = harness();
    const { user } = show(h);
    expect(h.getProductMetadata).not.toHaveBeenCalled();
    const toggle = screen.getByRole('button', { name: 'Metadata and history' });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await user.click(toggle);
    await settle();
    expect(h.getProductMetadata).toHaveBeenCalledWith(ID, expect.anything());
    expect(h.getProductHistory).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Hide metadata and history' })).toHaveAttribute('aria-expanded', 'true');
    for (const title of ['Product', 'File', 'Reception', 'Source headers', 'Derived versions']) {
      expect(screen.getByRole('heading', { level: 3, name: new RegExp(`^${title}`) })).toBeInTheDocument();
    }
    expect(value('Satellite')).toHaveTextContent('goes-19');
    expect(value('Dimensions')).toHaveTextContent('5,424 × 5,424 px');
    expect(value('Checksum')).toHaveTextContent('c'.repeat(64));
    expect(value('Path inside the data root')).toHaveTextContent('products/goes-19/2026/a.png');
    expect(value('Reception')).toHaveTextContent('reception-1');
    // Header names are shown as stored.
    expect(value('image.channel')).toHaveTextContent('C13');
    expect(value('preview')).toHaveTextContent('12 KiB, Nov 14, 2026, 12:07:00 UTC');
  });

  it('moves the focus to the title when it opens and back to the button when it closes', async () => {
    const h = harness();
    const { user } = show(h);
    const toggle = screen.getByRole('button', { name: 'Metadata and history' });
    await user.click(toggle);
    await settle();
    expect(screen.getByRole('heading', { level: 2, name: 'Metadata and history' })).toHaveFocus();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('region', { name: 'Metadata and history' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Metadata and history' })).toHaveFocus();
    await user.click(screen.getByRole('button', { name: 'Metadata and history' }));
    await user.click(screen.getByRole('button', { name: 'Close the metadata panel' }));
    expect(screen.getByRole('button', { name: 'Metadata and history' })).toHaveFocus();
  });

  it('writes "—" for a value that is not available and marks a fallback, a cut and a replaced value', async () => {
    const base = metadata();
    const h = harness(
      metadata({
        product: { ...base.product, satellite: null, widthPx: null, heightPx: null, bitDepth: null, timeFromReception: true },
        file: { ...base.file, path: null },
        reception: { ...base.reception, reception: null },
        sourceHeaders: base.sourceHeaders,
      }),
    );
    const { user } = show(h);
    await user.click(screen.getByRole('button', { name: 'Metadata and history' }));
    await settle();
    for (const label of ['Satellite', 'Dimensions', 'Bit depth', 'Path inside the data root', 'Reception']) {
      const cell = value(label);
      expect(within(cell).getByRole('img', { name: 'No value available' })).toHaveTextContent('—');
      expect(within(cell).queryByRole('button')).toBeNull();
    }
    expect(within(value('Date and time')).getByText('time of reception')).toHaveClass('value-mark');
    expect(within(value('long')).getByText('cut to the limit')).toBeInTheDocument();
    expect(within(value('odd')).getByText('characters replaced')).toBeInTheDocument();
    // A value that is present has no mark of its own.
    expect(within(value('image.channel')).queryByText('time of reception')).toBeNull();
  });

  it('renders a hostile value as text and never as markup', async () => {
    const h = harness();
    const { user, container } = show(h);
    await user.click(screen.getByRole('button', { name: 'Metadata and history' }));
    await settle();
    expect(value('note')).toHaveTextContent(HOSTILE);
    expect(container.querySelector('script')).toBeNull();
    expect(container.querySelector('img[src="x"]')).toBeNull();
  });

  it('filters the keys and the values across the sections', async () => {
    const h = harness();
    const { user } = show(h);
    await user.click(screen.getByRole('button', { name: 'Metadata and history' }));
    await settle();
    const filter = screen.getByRole('searchbox', { name: 'Filter keys and values' });
    await user.type(filter, 'C13');
    // The value of a header and the channel of the product both match; the others are gone.
    expect(screen.queryByText('Satellite', { selector: 'dt' })).toBeNull();
    expect(value('Channel')).toHaveTextContent('C13');
    expect(value('image.channel')).toHaveTextContent('C13');
    expect(screen.queryByRole('heading', { level: 3, name: /^Derived versions/ })).toBeNull();
    await user.clear(filter);
    await user.type(filter, 'goes-hrit');
    expect(value('Decoder plugin')).toHaveTextContent('goes-hrit');
    expect(screen.queryByText('image.channel', { selector: 'dt' })).toBeNull();
    await user.clear(filter);
    await user.type(filter, 'no such text');
    expect(screen.getByText('No value matches')).toBeInTheDocument();
  });

  it('copies a value to the clipboard and says so, and says so when it cannot', async () => {
    const writeText = vi.fn<(text: string) => Promise<void>>(() => Promise.resolve());
    const h = harness();
    const { user } = show(h);
    // The clipboard of the test environment is replaced after the user event setup attached its own.
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    await user.click(screen.getByRole('button', { name: 'Metadata and history' }));
    await settle();
    await user.click(screen.getByRole('button', { name: 'Copy the value of Checksum' }));
    await settle();
    expect(writeText).toHaveBeenCalledWith('c'.repeat(64));
    expect(screen.getByText('Value copied to the clipboard.')).toBeInTheDocument();
    writeText.mockImplementation(() => Promise.reject(new Error('denied')));
    await user.click(screen.getByRole('button', { name: 'Copy the value of note' }));
    await settle();
    expect(writeText).toHaveBeenLastCalledWith(HOSTILE);
    expect(screen.getByText(/could not be copied/)).toBeInTheDocument();
  });

  it('says so when no header was recorded and when the request fails, and retries', async () => {
    const h = harness(metadata({ sourceHeaders: [], derivedVersions: [] }));
    const { user } = show(h);
    await user.click(screen.getByRole('button', { name: 'Metadata and history' }));
    await settle();
    expect(screen.getByText('No headers were recorded with this product.')).toBeInTheDocument();
    expect(screen.getByText('No derived file references this product.')).toBeInTheDocument();

    const failing = harness();
    failing.getProductMetadata.mockRejectedValueOnce(new Error('boom'));
    const second = show(failing);
    await second.user.click(screen.getAllByRole('button', { name: 'Metadata and history' }).at(-1) as HTMLElement);
    await settle();
    expect(screen.getByText('The data could not be loaded')).toBeInTheDocument();
    await second.user.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    expect(failing.getProductMetadata).toHaveBeenCalledTimes(2);
  });
});

describe('the history tab', () => {
  async function openHistory(h: Harness, language?: 'pt-BR') {
    const shown = show(h, language);
    await shown.user.click(screen.getByRole('button', { name: language === 'pt-BR' ? 'Metadados e histórico' : 'Metadata and history' }));
    await settle();
    await shown.user.click(screen.getByRole('tab', { name: language === 'pt-BR' ? 'Histórico' : 'History' }));
    await settle();
    return shown;
  }

  it('lists the events newest first with time, translated type and detail', async () => {
    const h = harness();
    await openHistory(h);
    expect(h.getProductHistory).toHaveBeenCalledWith(ID, { limit: 50, offset: 0 }, expect.anything());
    const list = screen.getByRole('list', { name: 'Events of the product, newest first' });
    const items = within(list).getAllByRole('listitem');
    expect(items.map((item) => item.querySelector('.metadata-entry-type')?.textContent)).toEqual(['Indexed', 'Stored', 'Received']);
    expect(within(items[0] as HTMLElement).getByText('12:03:00 UTC', { exact: false }).tagName).toBe('TIME');
    expect(items[0]).toHaveTextContent('Complete');
    expect(items[2]).toHaveTextContent('goes-hrit');
    expect(screen.getByText('3 of 3 events')).toBeInTheDocument();
  });

  it('shows a type this version does not know as stored, and a status change in words', async () => {
    const h = harness(metadata(), history([entry(2, 'status_changed', { from: 'in_progress', to: 'complete' }), entry(1, 'future_kind', { x: 1 })]));
    await openHistory(h);
    const items = screen.getAllByRole('listitem');
    expect(items[0]).toHaveTextContent('Status changed');
    expect(items[0]).toHaveTextContent('In progress');
    expect(items[0]).toHaveTextContent('Complete');
    expect(items[1]).toHaveTextContent('future_kind');
  });

  it('says so when there is no event and does not invent one', async () => {
    await openHistory(harness(metadata(), history([])));
    expect(screen.getByText('No events recorded')).toBeInTheDocument();
    expect(screen.queryByRole('list')).toBeNull();
  });

  it('shows older events on request, without repeating one', async () => {
    const first = history([entry(3, 'indexed'), entry(2, 'stored')], 3);
    const second = history([entry(2, 'stored'), entry(1, 'received')], 3, 2);
    const h = harness(metadata(), first);
    h.getProductHistory.mockResolvedValueOnce(first).mockResolvedValueOnce(second);
    const { user } = await openHistory(h);
    expect(screen.getAllByRole('listitem')).toHaveLength(2);
    await user.click(screen.getByRole('button', { name: 'Show older events' }));
    await settle();
    expect(h.getProductHistory).toHaveBeenLastCalledWith(ID, { limit: 50, offset: 2 }, expect.anything());
    expect(screen.getAllByRole('listitem')).toHaveLength(3);
    expect(screen.queryByRole('button', { name: 'Show older events' })).toBeNull();
  });

  it('works in Brazilian Portuguese', async () => {
    const h = harness();
    await openHistory(h, 'pt-BR');
    const items = screen.getAllByRole('listitem');
    expect(items.map((item) => item.querySelector('.metadata-entry-type')?.textContent)).toEqual(['Indexado', 'Armazenado', 'Recebido']);
    expect(screen.getByText('3 de 3 eventos')).toBeInTheDocument();
  });
});

describe('the metadata in Brazilian Portuguese and the keyboard', () => {
  it('translates the titles and labels but not the header names', async () => {
    const h = harness();
    const { user } = show(h, 'pt-BR');
    await user.click(screen.getByRole('button', { name: 'Metadados e histórico' }));
    await settle();
    expect(screen.getByRole('heading', { level: 3, name: /^Cabeçalhos de origem/ })).toBeInTheDocument();
    expect(screen.getByRole('searchbox', { name: 'Filtrar chaves e valores' })).toBeInTheDocument();
    expect(value('image.channel')).toHaveTextContent('C13');
    expect(screen.getByRole('button', { name: 'Copiar o valor de Soma de verificação' })).toBeInTheDocument();
  });

  it('opens and switches tabs from the keyboard, with no accessibility violation in either tab', async () => {
    const h = harness();
    const { user, container } = show(h);
    await user.tab();
    await user.keyboard('{Enter}');
    await settle();
    expect(screen.getByRole('heading', { level: 2, name: 'Metadata and history' })).toHaveFocus();
    expect(await accessibilityViolations(container)).toEqual([]);
    await user.tab();
    await user.tab();
    await user.keyboard('{ArrowRight}');
    await settle();
    expect(screen.getByRole('tab', { name: 'History' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tab', { name: 'History' })).toHaveFocus();
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});
