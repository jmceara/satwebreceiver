// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { useEffect } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import type { AlertRecord } from '../../../api/alerts';
import devicesSample from '../../../../../tests/data/api/sdr-devices.json';
import type { ProductItem, Reception, SdrDevice, SdrDeviceList } from '../../../api/types';
import { usePageData } from '../data/PageData';
import EventLogWidget, { levelOfAlert, levelOfReception, mergeEntries, passes } from './EventLogWidget';
import { expectAccessibleInBothThemesOf, renderWidget, transport } from './historyTesting';
import ImageStripWidget from './ImageStripWidget';
import SpectrumWidget from './SpectrumWidget';

vi.mock('uplot', () => ({ default: vi.fn() }));

const product = (id: string, time: string): ProductItem =>
  ({ id, satellite: 'GOES-19', channel: '13', region: null, productType: 'abi', format: 'png', status: 'complete', media: 'image', time, timeFromReception: false, widthPx: 100, heightPx: 100, bitDepth: 8, reception: null }) as ProductItem;

const alert = (id: string, severity: AlertRecord['severity'], raised: string): AlertRecord =>
  ({ id, rule: 'r', source: 'system.temperature', condition: 'above', threshold: 1, severity, subjects: [], subjectCount: 0, value: 1, occurrences: 1, state: 'active', since: raised, raised, repeated: null, repeats: 0, ended: null, acknowledged: null });

const reception = (id: string, startedAt: string, endReason: Reception['endReason'], inProgress = false): Reception =>
  ({ id, satellite: 'GOES-19', pipeline: 'p', startedAt, endReason, inProgress }) as Reception;

describe('the image strip', () => {
  it('shows real thumbnails of the newest images, each a link to the viewer on a page without the story', async () => {
    const getProducts = vi.fn(() => Promise.resolve({ items: [product('a1', '2026-12-24T10:00:00Z'), product('b2', '2026-12-24T09:00:00Z')], total: 2, offset: 0, limit: 12, nextCursor: null }));
    const mocked = transport({ content: { getProducts } });
    const { container } = renderWidget(<ImageStripWidget />, mocked);
    const strip = await screen.findByRole('list', { name: 'Latest images' });
    const links = within(strip).getAllByRole('link');
    expect(links).toHaveLength(2);
    expect(links[0]).toHaveAttribute('href', '/image-viewer?product=a1');
    expect(container.querySelector('img')).toHaveAttribute('src', '/api/v1/products/a1/thumbnail');
    expect(getProducts).toHaveBeenCalledWith({ media: 'image', limit: 12, offset: 0 }, expect.anything());
    expect(screen.getByRole('link', { name: 'See all' })).toHaveAttribute('href', '/image-gallery');
    await expectAccessibleInBothThemesOf(container);
  });

  it('puts the image it is asked for in the story of the page', async () => {
    const items = [product('a1', '2026-12-24T10:00:00Z'), product('b2', '2026-12-24T09:00:00Z')];
    const getProducts = vi.fn(() => Promise.resolve({ items, total: 2, offset: 0, limit: 12, nextCursor: null }));
    function Story() {
      const { featured, setHasStory } = usePageData();
      useEffect(() => {
        setHasStory(true);
      }, [setHasStory]);
      return <p data-testid="featured">{featured?.id ?? 'newest'}</p>;
    }
    renderWidget(
      <>
        <Story />
        <ImageStripWidget />
      </>,
      transport({ content: { getProducts } }),
    );
    const strip = await screen.findByRole('list', { name: 'Latest images' });
    const [first, second] = within(strip).getAllByRole('button') as [HTMLElement, HTMLElement];
    expect(first).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(second);
    expect(second).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByTestId('featured')).toHaveTextContent('b2');
    fireEvent.click(first);
    expect(screen.getByTestId('featured')).toHaveTextContent('newest');
  });

  it('says so when there are no images', async () => {
    const getProducts = vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 12, nextCursor: null }));
    renderWidget(<ImageStripWidget />, transport({ content: { getProducts } }));
    expect(await screen.findByText('No images yet')).toBeInTheDocument();
  });
});

describe('the event log', () => {
  const sources = () => ({
    getAlerts: vi.fn(() => Promise.resolve({ items: [alert('1', 'critical', '2026-12-24T10:00:00Z'), alert('2', 'information', '2026-12-24T08:00:00Z')], total: 2, offset: 0, limit: 30, now: 'x' })),
    getReceptions: vi.fn(() => Promise.resolve({ items: [reception('r1', '2026-12-24T09:00:00Z', 'interrupted'), reception('r2', '2026-12-24T07:00:00Z', 'stopped')], total: 2, offset: 0, limit: 30, now: 'x' })),
    getProducts: vi.fn(() => Promise.resolve({ items: [{ ...product('a1', '2026-12-24T09:30:00Z'), indexedAt: '2026-12-24T09:40:00Z' }], total: 1, offset: 0, limit: 30, nextCursor: null })),
  });
  const log = (level = 'all') => <EventLogWidget id="e" options={{ level }} deviceClass="pc" editing={false} />;

  it('merges images, alerts and receptions, newest first, each with its level in words, and filters them by topic', async () => {
    const { container } = renderWidget(log(), transport({ content: sources() }));
    const list = await screen.findByRole('list', { name: 'Events' });
    const items = within(list).getAllByRole('listitem');
    expect(items).toHaveLength(5);
    expect(items[0]).toHaveTextContent('Error');
    expect(items[0]).toHaveTextContent(/active$/);
    expect(items[1]).toHaveTextContent('Image received: GOES-19 Channel 13');
    expect(items[2]).toHaveTextContent('Warning');
    expect(items[2]).toHaveTextContent('Reception of GOES-19 was interrupted');
    await expectAccessibleInBothThemesOf(container);
    fireEvent.click(screen.getByRole('button', { name: 'Signal' }));
    expect(screen.getAllByRole('listitem')).toHaveLength(2);
    fireEvent.click(screen.getByRole('button', { name: 'System' }));
    expect(screen.getAllByRole('listitem')).toHaveLength(2);
    fireEvent.click(screen.getByRole('button', { name: 'Images' }));
    expect(screen.getAllByRole('listitem')).toHaveLength(1);
  });

  it('filters by level', async () => {
    renderWidget(log('error'), transport({ content: sources() }));
    const items = await screen.findAllByRole('listitem');
    expect(items).toHaveLength(1);
  });

  it('reads only what the person may see', async () => {
    const content = sources();
    renderWidget(log(), transport({ content }), { granted: ['receptions.view'] });
    await waitFor(() => {
      expect(content.getReceptions).toHaveBeenCalled();
    });
    expect(content.getAlerts).not.toHaveBeenCalled();
    expect(await screen.findAllByRole('listitem')).toHaveLength(2);
  });

  it('says so without any permission, and when nothing was recorded', async () => {
    const view = renderWidget(log(), transport({ content: sources() }), { granted: [] });
    expect(await screen.findByText('Nothing to show')).toBeInTheDocument();
    view.unmount();
    renderWidget(
      log(),
      transport({ content: { getAlerts: vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 30, now: 'x' })), getReceptions: vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 30, now: 'x' })), getProducts: vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 30, nextCursor: null })) } }),
    );
    expect(await screen.findByText('No events')).toBeInTheDocument();
  });
});

describe('the rules of the event log', () => {
  it('maps severities and end reasons to levels', () => {
    expect(levelOfAlert({ severity: 'critical' })).toBe('error');
    expect(levelOfAlert({ severity: 'warning' })).toBe('warning');
    expect(levelOfAlert({ severity: 'information' })).toBe('information');
    expect(levelOfReception({ endReason: 'error' })).toBe('error');
    expect(levelOfReception({ endReason: 'interrupted' })).toBe('warning');
    expect(levelOfReception({ endReason: null })).toBe('information');
  });
  it('lets a warning filter show errors too', () => {
    expect(passes('error', 'warning')).toBe(true);
    expect(passes('information', 'warning')).toBe(false);
    expect(passes('warning', 'error')).toBe(false);
    expect(passes('information', 'all')).toBe(true);
  });
  it('orders entries newest first', () => {
    const entry = (id: string, time: string) => ({ id, time, level: 'information' as const, kind: 'alert' as const, topic: 'system' as const, text: id });
    expect(mergeEntries([[entry('a', '2026-01-01T00:00:00Z')], [entry('b', '2026-02-01T00:00:00Z')]]).map((item) => item.id)).toEqual(['b', 'a']);
  });
});

describe('the spectrum widget', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('follows the spectrum only while it is on the screen and the page is not paused', async () => {
    let report: (seen: boolean) => void = () => undefined;
    vi.stubGlobal(
      'IntersectionObserver',
      class {
        constructor(callback: (entries: readonly { readonly isIntersecting: boolean }[]) => void) {
          report = (isIntersecting) => {
            callback([{ isIntersecting }]);
          };
        }
        observe = () => undefined;
        disconnect = () => undefined;
      },
    );
    const first = (devicesSample as unknown as SdrDeviceList).devices[0] as SdrDevice;
    const open = { ...first, detected: true, availability: { ...first.availability, lifecycle: 'streaming' } } as SdrDevice;
    const mocked = transport({ content: { getSdrDevices: vi.fn(() => Promise.resolve({ revision: 1, lastScan: null, scanIntervalSeconds: 3, devices: [open], drivers: [] })) } });
    let followers = 0;
    const subscribeSpectrum = vi.fn(() => {
      followers += 1;
      return () => {
        followers -= 1;
      };
    });
    Object.assign(mocked.content.socket, { subscribeSpectrum });
    function Pause() {
      const { paused, setPaused } = usePageData();
      return (
        <button
          type="button"
          onClick={() => {
            setPaused(!paused);
          }}
        >
          pause
        </button>
      );
    }
    const { container } = renderWidget(
      <>
        <Pause />
        <SpectrumWidget id="s" options={{ view: 'trace-waterfall' }} deviceClass="pc" editing={false} />
      </>,
      mocked,
    );
    await waitFor(() => {
      expect(container.querySelector('.spectrum-widget')).not.toBeNull();
    });
    expect(subscribeSpectrum).not.toHaveBeenCalled();
    act(() => {
      report(true);
    });
    expect(followers).toBe(1);
    act(() => {
      report(false);
    });
    expect(followers).toBe(0);
    act(() => {
      report(true);
    });
    fireEvent.click(screen.getByRole('button', { name: 'pause' }));
    expect(followers).toBe(0);
    fireEvent.click(screen.getByRole('button', { name: 'pause' }));
    expect(followers).toBe(1);
  });

  it('does not connect a receiver: with none open it says so and offers the Spectrum Analyzer', async () => {
    const getSdrDevices = vi.fn(() => Promise.resolve({ revision: 1, lastScan: null, scanIntervalSeconds: 3, devices: [], drivers: [] }));
    renderWidget(<SpectrumWidget id="s" options={{ view: 'trace-waterfall' }} deviceClass="pc" editing={false} />, transport({ content: { getSdrDevices } }));
    expect(await screen.findByText('No receiver is open')).toBeInTheDocument();
    const link = screen.getByRole('link', { name: 'Open the Spectrum Analyzer' });
    expect(link).toHaveAttribute('href', '/spectrum-analyzer');
  });
});
