// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { getHistogram, isHistogram, type ChainStep, type Histogram } from '../../api/enhancement';
import { TestProviders } from '../../test/providers';
import { HistogramPanel, barHeights } from './HistogramPanel';
import type { AskHistogram } from './useHistogram';

const histogram = (over: Partial<Histogram> = {}): Histogram => ({
  bitDepth: 10,
  maxValue: 1023,
  bins: [0, 4, 8, 2],
  total: 14,
  excluded: 0,
  ...over,
});

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 20));
  });

function show(ask: AskHistogram | undefined, chain: readonly ChainStep[] = [], language?: 'pt-BR') {
  return render(
    <TestProviders language={language}>
      <HistogramPanel productId="p1" chain={chain} maxSide={1024} enabled ask={ask} debounceMs={5} />
    </TestProviders>,
  );
}

describe('the bars of a histogram', () => {
  it('scale to the tallest bin, keep a visible bar for any bin with samples and none for an empty one', () => {
    expect(barHeights([0, 4, 8, 2], false)).toEqual([0, 40, 80, 20]);
    expect(barHeights([0, 1, 1_000_000], false)).toEqual([0, 1, 80]);
    expect(barHeights([0, 0], false)).toEqual([0, 0]);
  });

  it('on a logarithmic scale lift the small bins without reordering them', () => {
    const linear = barHeights([1, 10, 1_000], false);
    const logarithmic = barHeights([1, 10, 1_000], true);
    expect(logarithmic[0]).toBeGreaterThan(linear[0] ?? 0);
    expect(logarithmic[0]).toBeLessThan(logarithmic[1] ?? 0);
    expect(logarithmic[1]).toBeLessThan(logarithmic[2] ?? 0);
  });
});

describe('the histogram panel', () => {
  it('is not shown by a service that cannot make a histogram', async () => {
    show(undefined);
    await settle();
    expect(screen.queryByText('Histogram')).toBeNull();
  });

  it('draws the original only while the chain is empty, with the bit depth and the count', async () => {
    const ask = vi.fn<AskHistogram>(() => Promise.resolve(histogram()));
    show(ask);
    await settle();
    expect(ask).toHaveBeenCalledTimes(1);
    expect(ask.mock.calls[0]?.[0]).toEqual([]);
    expect(screen.getByRole('img', { name: /Histogram of Original: 14 pixels, 10 bits/ })).toBeTruthy();
    expect(screen.getByText('14 pixels counted, 10 bits per pixel.')).toBeTruthy();
    expect(screen.queryByText('With the chain')).toBeNull();
    expect(screen.queryByText(/never received/)).toBeNull();
  });

  it('asks for the result of the chain as well and says how many pixels of missing lines were left out', async () => {
    const ask = vi.fn<AskHistogram>((chain) =>
      Promise.resolve(chain.length === 0 ? histogram({ excluded: 200, total: 200 }) : histogram({ bitDepth: 10, bins: [5, 5, 5, 5], total: 20 })),
    );
    show(ask, [{ id: 'equalize', version: 1, parameters: {} }]);
    await settle();
    expect(ask.mock.calls.map(([chain]) => chain.length).sort()).toEqual([0, 1]);
    expect(screen.getByText('With the chain')).toBeTruthy();
    expect(screen.getByText(/200 pixels of lines that were never received are left out/)).toBeTruthy();
    expect(screen.getAllByRole('img').length).toBe(2);
  });

  it('says the histogram is not available when the server cannot make it, without an error screen', async () => {
    const ask = vi.fn<AskHistogram>(() => Promise.reject(new Error('busy')));
    show(ask);
    await settle();
    expect(screen.getByText('The histogram is not available now.')).toBeTruthy();
  });

  it('switches to a logarithmic scale', async () => {
    const user = userEvent.setup();
    show(vi.fn<AskHistogram>(() => Promise.resolve(histogram({ bins: [1, 10, 1000, 0] }))));
    await settle();
    const heights = () => [...document.querySelectorAll('.histogram-bar')].map((bar) => Number(bar.getAttribute('height')));
    const linear = heights();
    await user.click(screen.getByRole('switch', { name: 'Logarithmic scale' }));
    expect(heights()[0]).toBeGreaterThan(linear[0] ?? 0);
  });

  it('is translated to Brazilian Portuguese', async () => {
    show(vi.fn<AskHistogram>(() => Promise.resolve(histogram())), [], 'pt-BR');
    await settle();
    expect(screen.getByText('Histograma')).toBeTruthy();
    expect(screen.getByText(/pixels contados, 10 bits por pixel/)).toBeTruthy();
  });
});

describe('the histogram request', () => {
  it('posts the chain, the size and the bins to the histogram resource', async () => {
    const request = vi.fn<(path: string, guard: unknown, options: unknown) => Promise<Histogram>>(() => Promise.resolve(histogram()));
    await getHistogram({ request } as never, 'ab/cd', [{ id: 'equalize', version: 1, parameters: {} }], 512, 64);
    const [path, guard, options] = request.mock.calls[0] ?? [];
    expect(path).toBe('/api/v1/products/ab%2Fcd/enhancements/histogram');
    expect(guard).toBe(isHistogram);
    expect(options).toMatchObject({ method: 'POST', body: { chain: [{ id: 'equalize', version: 1, parameters: {} }], maxSide: 512, bins: 64 } });
  });

  it('recognizes only a well-formed answer', () => {
    expect(isHistogram(histogram())).toBe(true);
    expect(isHistogram({ ...histogram(), bins: 'x' })).toBe(false);
    expect(isHistogram({ bitDepth: 8 })).toBe(false);
    expect(isHistogram(null)).toBe(false);
  });
});
