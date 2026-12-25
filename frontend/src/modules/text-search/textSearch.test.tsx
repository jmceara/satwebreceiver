// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import { PermissionsProvider } from '../../app/permissions';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { TextSearchExport } from './TextSearchExport';
import { TextSearchPage, type TextSearchServices } from './TextSearchPage';
import {
  CATALOG,
  DCS,
  bulletinRow,
  recordOf,
  resultOf,
  savedFilter,
} from './textSearchFixtures';
import type {
  ExportResult,
  QueryResult,
  SavedFilter,
  SearchBody,
  TextCatalog,
  TextSearchApi,
} from './textSearchApi';

interface Harness {
  readonly services: TextSearchServices;
  readonly query: ReturnType<typeof vi.fn<TextSearchApi['query']>>;
  readonly getRecord: ReturnType<typeof vi.fn<TextSearchApi['getRecord']>>;
  readonly createSaved: ReturnType<typeof vi.fn<TextSearchApi['createSaved']>>;
  readonly updateSaved: ReturnType<typeof vi.fn<TextSearchApi['updateSaved']>>;
  readonly deleteSaved: ReturnType<typeof vi.fn<TextSearchApi['deleteSaved']>>;
  readonly exportSearch: ReturnType<typeof vi.fn<TextSearchApi['exportSearch']>>;
  readonly lastBody: () => SearchBody;
}

const ROWS = [bulletinRow(1), bulletinRow(2), bulletinRow(3)];

function apiError(status: number, code: string, fields: readonly { field: string; code: string; message: string }[] = []) {
  return new ApiClientError({
    kind: 'api',
    code,
    message: 'English text of the server',
    status,
    errorClass: status === 400 ? 'invalid_input' : 'resource_limit_exceeded',
    requestId: 'req-1',
    fields,
  });
}

function harness(
  options: {
    readonly catalog?: TextCatalog | Error;
    readonly answer?: (body: SearchBody) => QueryResult | Error;
    readonly saved?: readonly SavedFilter[];
  } = {},
): Harness {
  let saved = [...(options.saved ?? [])];
  const query = vi.fn<TextSearchApi['query']>((body) => {
    const answer = options.answer?.(body) ?? resultOf(ROWS);
    return answer instanceof Error ? Promise.reject(answer) : Promise.resolve(answer);
  });
  const getRecord = vi.fn<TextSearchApi['getRecord']>((_source, id) => Promise.resolve(recordOf(id)));
  const createSaved = vi.fn<TextSearchApi['createSaved']>((body) => {
    const made = savedFilter(40 + saved.length, body.name, {
      source: body.source,
      definition: { filter: body.filter ?? null, columns: body.columns ?? null, sort: body.sort ?? [], pageSize: body.pageSize ?? null },
    });
    saved = [...saved, made];
    return Promise.resolve(made);
  });
  const updateSaved = vi.fn<TextSearchApi['updateSaved']>((id, body) => {
    const made = savedFilter(id, body.name);
    saved = saved.map((f) => (f.id === id ? made : f));
    return Promise.resolve(made);
  });
  const deleteSaved = vi.fn<TextSearchApi['deleteSaved']>((id) => {
    saved = saved.filter((f) => f.id !== id);
    return Promise.resolve(null);
  });
  const exportSearch = vi.fn<TextSearchApi['exportSearch']>(() =>
    Promise.resolve<ExportResult>({ blob: new Blob(['x']), fileName: 'swr-text-bulletins.csv', rows: 3, truncated: false }),
  );
  const catalog = options.catalog ?? CATALOG;
  return {
    services: {
      api: {
        getCatalog: () => (catalog instanceof Error ? Promise.reject(catalog) : Promise.resolve(catalog)),
        query,
        getRecord,
        listSaved: () => Promise.resolve(saved),
        createSaved,
        updateSaved,
        deleteSaved,
        exportSearch,
      },
    },
    query,
    getRecord,
    createSaved,
    updateSaved,
    deleteSaved,
    exportSearch,
    lastBody: () => {
      const call = query.mock.calls[query.mock.calls.length - 1];
      if (call === undefined) throw new Error('no search was made');
      return call[0];
    },
  };
}

async function open(h: Harness, address = '/text-search', language?: 'pt-BR', permissions?: ReadonlySet<string>) {
  const router = createMemoryRouter([{ path: '/text-search', element: <TextSearchPage services={h.services} /> }], {
    initialEntries: [address],
  });
  const ui = (
    <TestProviders language={language}>
      <RouterProvider router={router} />
    </TestProviders>
  );
  const view = render(permissions === undefined ? ui : <PermissionsProvider granted={permissions}>{ui}</PermissionsProvider>);
  await screen.findAllByRole('heading', { level: 1 });
  await waitFor(() => {
    expect(screen.queryByText(/Loading/i)).toBeNull();
  });
  return { router, ...view };
}

const condition = (n: number) => screen.getByRole('group', { name: `Condition ${String(n)}` });

beforeEach(() => {
  window.localStorage.clear();
});
afterEach(() => {
  window.localStorage.clear();
});

describe('the screen and its states', () => {
  it('searches the first source with the default columns and shows the rows and the total', async () => {
    const h = harness();
    await open(h);
    expect(await screen.findByRole('table', { name: 'Text records that match the filter' })).toBeInTheDocument();
    expect(h.lastBody()).toMatchObject({
      source: 'bulletins',
      page: 1,
      pageSize: 50,
      includeTotal: true,
      columns: ['received_at', 'issued_at', 'station', 'wmo_header', 'office', 'product', 'class', 'text'],
    });
    expect(h.lastBody().filter).toBeUndefined();
    expect(screen.getByText('3 records match.')).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: /Station/ })).toBeInTheDocument();
    expect(screen.getAllByRole('row')).toHaveLength(4);
    expect(screen.getByText(/1,234 records in this source/)).toBeInTheDocument();
    expect(screen.getByText(/up to one flush interval/)).toBeInTheDocument();
  });

  it('shows a loading state, then an error with a retry that asks again', async () => {
    const answers: (QueryResult | Error)[] = [apiError(500, 'api.internal'), resultOf(ROWS)];
    const h = harness({ answer: () => answers.shift() ?? resultOf(ROWS) });
    const user = userEvent.setup();
    await open(h);
    expect(await screen.findByText(/Something went wrong|Could not|error/i)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /Try again|Retry/i }));
    expect(await screen.findByRole('table')).toBeInTheDocument();
    expect(h.query).toHaveBeenCalledTimes(2);
  });

  it('says that a source with no data has none, and does not show an example', async () => {
    const h = harness();
    const user = userEvent.setup();
    await open(h);
    await user.selectOptions(screen.getByLabelText('Source'), 'dcs');
    expect(await screen.findByText('No GOES DCS messages received yet')).toBeInTheDocument();
    expect(screen.queryByRole('table')).toBeNull();
    expect(DCS.recordCount).toBe(0);
  });

  it('says that no record matches when the page is empty', async () => {
    const h = harness({ answer: () => resultOf([], { total: 0 }) });
    await open(h);
    expect(await screen.findByText('No record matches')).toBeInTheDocument();
    expect(screen.queryByRole('table')).toBeNull();
  });

  it('shows Not Implemented when the text index is off (the API answers 501)', async () => {
    const h = harness({ catalog: apiError(501, 'api.not_implemented') });
    await open(h);
    expect(await screen.findByText('The text search is not available')).toBeInTheDocument();
    expect(screen.getByText('Not Implemented')).toBeInTheDocument();
  });

  it('says the service is busy when the server is (429), with a retry', async () => {
    const h = harness({ answer: () => apiError(429, 'textsearch.too_many_queries') });
    await open(h);
    expect(await screen.findByText('The search service is busy')).toBeInTheDocument();
    expect(screen.getByText(/Too many searches are running/)).toBeInTheDocument();
  });

  it('says a search took too long (the time limit of the server) with the translated reason', async () => {
    const h = harness({ answer: () => apiError(429, 'textsearch.query_timeout') });
    await open(h);
    expect(await screen.findByText(/took too long and was cancelled/)).toBeInTheDocument();
  });

  it('says the total was not counted and still pages with next', async () => {
    const h = harness({ answer: () => resultOf(ROWS, { total: null, totalApproximate: true, hasMore: true, sourceRows: 9000 }) });
    await open(h);
    expect(await screen.findByText(/The total was not counted in time; 3 records on this page/)).toBeInTheDocument();
    expect(screen.getByText(/about 9,000 records/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Next page' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Last page' })).toBeDisabled();
  });

  it('ignores a stale answer that arrives after a newer one', async () => {
    const pending: ((value: QueryResult) => void)[] = [];
    const h = harness();
    h.query.mockImplementation(
      () =>
        new Promise<QueryResult>((resolve) => {
          pending.push(resolve);
        }),
    );
    const user = userEvent.setup();
    await act(async () => {
      render(
        <TestProviders>
          <RouterProvider
            router={createMemoryRouter([{ path: '/text-search', element: <TextSearchPage services={h.services} /> }], {
              initialEntries: ['/text-search'],
            })}
          />
        </TestProviders>,
      );
      await Promise.resolve();
    });
    await waitFor(() => {
      expect(pending).toHaveLength(1);
    });
    await user.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() => {
      expect(pending).toHaveLength(2);
    });
    await act(async () => {
      pending[1]?.(resultOf([bulletinRow(7)], { total: 1 }));
      await Promise.resolve();
    });
    await act(async () => {
      pending[0]?.(resultOf([bulletinRow(1), bulletinRow(2)], { total: 2 }));
      await Promise.resolve();
    });
    expect(await screen.findByText('1 record matches.')).toBeInTheDocument();
    expect(screen.queryByText('2 records match.')).toBeNull();
  });

  it('does not poll: no second search while idle, and auto-refresh is off by default', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      const h = harness();
      await open(h);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(120_000);
      });
      expect(h.query).toHaveBeenCalledTimes(1);
      expect(screen.getByRole('switch', { name: 'Refresh every 30 seconds' })).not.toBeChecked();
    } finally {
      vi.useRealTimers();
    }
  });

  it('refreshes by itself only when the switch is on', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      const h = harness();
      await open(h);
      await act(async () => {
        screen.getByRole('switch', { name: 'Refresh every 30 seconds' }).click();
        await vi.advanceTimersByTimeAsync(31_000);
      });
      expect(h.query.mock.calls.length).toBeGreaterThanOrEqual(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it('is in Brazilian Portuguese with the names of the fields', async () => {
    const h = harness();
    await open(h, '/text-search', 'pt-BR');
    expect(await screen.findByRole('table', { name: 'Registros de texto que correspondem ao filtro' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: /Estação/ })).toBeInTheDocument();
    expect(screen.getByText('3 registros correspondem.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Adicionar condição' })).toBeInTheDocument();
  });

  it.each(['light', 'dark'] as const)('has no accessibility violation in the %s theme', async (theme) => {
    document.documentElement.dataset['theme'] = theme;
    try {
      const h = harness({ saved: [savedFilter(5, 'Mine')] });
      const user = userEvent.setup();
      await open(h);
      await user.click(screen.getByRole('button', { name: 'Add a condition' }));
      await user.click(screen.getByRole('button', { name: /^Columns/ }));
      await screen.findByRole('table');
      expect(await accessibilityViolations(document.body)).toEqual([]);
    } finally {
      delete document.documentElement.dataset['theme'];
    }
  });
});

describe('the filter builder', () => {
  it('builds a filter of two groups with the mouse, runs it and keeps it in the address', async () => {
    const h = harness();
    const user = userEvent.setup();
    const { router } = await open(h);
    await user.click(screen.getByRole('button', { name: 'Add a condition' }));
    const first = condition(1);
    await user.selectOptions(within(first).getByLabelText('Field'), 'station');
    await user.selectOptions(within(first).getByLabelText('Operator'), 'contains');
    await user.type(within(first).getByLabelText('Value'), 'KW');

    await user.click(screen.getByRole('button', { name: 'Add a group' }));
    const sub = screen.getByRole('group', { name: 'Group at level 2' });
    await user.selectOptions(within(sub).getByLabelText('A record matches when'), 'or');
    await user.click(within(sub).getByRole('button', { name: 'Add a condition' }));
    await user.selectOptions(within(sub).getByLabelText('Field'), 'size');
    await user.selectOptions(within(sub).getByLabelText('Operator'), 'between');
    await user.type(within(sub).getByLabelText('From'), '10');
    await user.type(within(sub).getByLabelText('To (UTC for a date and time)'), '20');
    await user.click(within(sub).getByRole('button', { name: 'Add a condition' }));
    const second = within(sub).getByRole('group', { name: 'Condition 2' });
    await user.selectOptions(within(second).getByLabelText('Field'), 'tier');
    await user.selectOptions(within(second).getByLabelText('Operator'), 'is one of');
    await user.click(within(second).getByRole('checkbox', { name: 'A' }));
    await user.click(within(second).getByRole('checkbox', { name: 'C' }));

    expect(screen.getByText(/Station contains “KW” and \(Size \(bytes\) is between “10” – “20” or Tier is one of “A”, “C”\)/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Search' }));

    await waitFor(() => {
      expect(h.lastBody().filter).toEqual({
        op: 'and',
        children: [
          { field: 'station', operator: 'contains', value: 'KW' },
          {
            op: 'or',
            children: [
              { field: 'size', operator: 'between', values: [10, 20] },
              { field: 'tier', operator: 'in', values: ['A', 'C'] },
            ],
          },
        ],
      });
    });
    expect(h.lastBody().page).toBe(1);
    expect(new URLSearchParams(router.state.location.search).get('f')).toContain('"station"');
  });

  it('rebuilds the filter from the address when it is opened', async () => {
    const f = JSON.stringify({ op: 'or', children: [{ field: 'office', operator: 'equals', value: 'KBOX' }] });
    const h = harness();
    await open(h, `/text-search?f=${encodeURIComponent(f)}&sort=size:desc&size=100&page=1`);
    expect(h.lastBody()).toMatchObject({ filter: JSON.parse(f) as unknown, pageSize: 100, sort: [{ field: 'size', direction: 'desc' }] });
    const row = condition(1);
    expect(within(row).getByLabelText('Field')).toHaveValue('office');
    expect(within(row).getByLabelText('Value')).toHaveValue('KBOX');
    expect(screen.getByLabelText('A record matches when')).toHaveValue('or');
  });

  it('is operable with the keyboard alone', async () => {
    const h = harness();
    const user = userEvent.setup();
    await open(h);
    const add = screen.getByRole('button', { name: 'Add a condition' });
    add.focus();
    await user.keyboard('{Enter}');
    const row = condition(1);
    const field = within(row).getByLabelText('Field');
    await user.selectOptions(field, 'station');
    field.focus();
    await user.tab();
    expect(within(row).getByLabelText('Operator')).toHaveFocus();
    await user.tab();
    expect(within(row).getByLabelText('Value')).toHaveFocus();
    await user.keyboard('KBOX');
    expect(within(condition(1)).getByLabelText('Value')).toHaveValue('KBOX');
    const search = screen.getByRole('button', { name: 'Search' });
    search.focus();
    await user.keyboard('{Enter}');
    await waitFor(() => {
      expect(h.lastBody().filter).toEqual({ op: 'and', children: [{ field: 'station', operator: 'equals', value: 'KBOX' }] });
    });
  });

  it('offers only the operators of the type of the field and an input of its type', async () => {
    const h = harness();
    const user = userEvent.setup();
    await open(h);
    await user.click(screen.getByRole('button', { name: 'Add a condition' }));
    const row = condition(1);
    await user.selectOptions(within(row).getByLabelText('Field'), 'received_at');
    const operators = within(within(row).getByLabelText('Operator')).getAllByRole('option').map((o) => o.textContent);
    expect(operators).not.toContain('contains');
    expect(operators).toContain('is between');
    expect(within(row).getByLabelText('Value')).toHaveAttribute('type', 'datetime-local');
    await user.selectOptions(within(row).getByLabelText('Field'), 'text');
    expect(within(condition(1)).getByLabelText('Operator')).toHaveValue('match');
    expect(screen.getByText(/Full-text search: separate the words/)).toBeInTheDocument();
    await user.selectOptions(within(condition(1)).getByLabelText('Operator'), 'is empty');
    expect(within(condition(1)).queryByLabelText('Value')).toBeNull();
    await user.selectOptions(within(condition(1)).getByLabelText('Field'), 'truncated');
    expect(within(condition(1)).getByLabelText('Value')).toBeInTheDocument();
  });

  it('does not search and marks the condition when a value is missing', async () => {
    const h = harness();
    const user = userEvent.setup();
    await open(h);
    const before = h.query.mock.calls.length;
    await user.click(screen.getByRole('button', { name: 'Add a condition' }));
    await user.click(screen.getByRole('button', { name: 'Search' }));
    expect(await within(condition(1)).findByText('Enter a value.')).toBeInTheDocument();
    expect(within(condition(1)).getByLabelText('Value')).toHaveAttribute('aria-invalid', 'true');
    expect(h.query.mock.calls.length).toBe(before);
  });

  it('keeps the draft and marks the failing condition when the server refuses the filter', async () => {
    const f = JSON.stringify({ op: 'and', children: [{ field: 'size', operator: 'equals', value: 5 }, { field: 'station', operator: 'equals', value: 'x' }] });
    const h = harness({
      answer: () =>
        apiError(400, 'textsearch.invalid_value', [{ field: 'filter.children[1].value', code: 'textsearch.value_too_long', message: 'long' }]),
    });
    await open(h, `/text-search?f=${encodeURIComponent(f)}`);
    expect(await screen.findByText('The server did not accept the filter')).toBeInTheDocument();
    expect(within(condition(2)).getByText('A text value is longer than allowed.')).toBeInTheDocument();
    expect(within(condition(1)).queryByText('A text value is longer than allowed.')).toBeNull();
    expect(within(condition(2)).getByLabelText('Value')).toHaveValue('x');
  });

  it('removes a condition and clears all', async () => {
    const f = JSON.stringify({ op: 'and', children: [{ field: 'office', operator: 'equals', value: 'KBOX' }, { field: 'station', operator: 'equals', value: 'KWBC' }] });
    const h = harness();
    const user = userEvent.setup();
    const { router } = await open(h, `/text-search?f=${encodeURIComponent(f)}`);
    await user.click(screen.getByRole('button', { name: 'Remove condition 1' }));
    expect(screen.queryByRole('group', { name: 'Condition 2' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Clear all' }));
    expect(screen.getByText('This group has no condition.')).toBeInTheDocument();
    await waitFor(() => {
      expect(new URLSearchParams(router.state.location.search).get('f')).toBeNull();
    });
  });

  it('limits the depth of the groups the API accepts', async () => {
    const h = harness();
    const user = userEvent.setup();
    await open(h);
    await user.click(screen.getByRole('button', { name: 'Add a group' }));
    for (let level = 2; level <= 3; level += 1) {
      const group = screen.getByRole('group', { name: `Group at level ${String(level)}` });
      await user.click(within(group).getByRole('button', { name: 'Add a group' }));
    }
    // A condition sits one level below its group and the API allows five levels, so level 4 is the last group.
    const last = screen.getByRole('group', { name: 'Group at level 4' });
    expect(within(last).getByRole('button', { name: 'Add a group' })).toBeDisabled();
    expect(within(last).getByRole('button', { name: 'Add a condition' })).toBeEnabled();
  });
});

describe('the column chooser', () => {
  it('hides, shows and reorders columns, remembers them for the source and resets', async () => {
    const h = harness();
    const user = userEvent.setup();
    await open(h);
    await user.click(screen.getByRole('button', { name: /^Columns/ }));
    await user.click(screen.getByRole('checkbox', { name: 'Station' }));
    await waitFor(() => {
      expect(h.lastBody().columns).not.toContain('station');
    });
    await user.click(screen.getByRole('checkbox', { name: 'Size (bytes)' }));
    await waitFor(() => {
      expect(h.lastBody().columns).toContain('size');
    });
    await user.click(screen.getByRole('button', { name: 'Move Size (bytes) up' }));
    await waitFor(() => {
      const columns = h.lastBody().columns ?? [];
      expect(columns.indexOf('size')).toBe(columns.length - 2);
    });
    expect(window.localStorage.getItem('swr.textSearch.columns.bulletins')).toContain('size');
    await user.click(screen.getByRole('button', { name: 'Back to the default columns' }));
    await waitFor(() => {
      expect(h.lastBody().columns).toEqual(CATALOG.sources[0]?.defaultColumns);
    });
    expect(window.localStorage.getItem('swr.textSearch.columns.bulletins')).toBeNull();
  });

  it('keeps the focus on a field that goes from one list to the other', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await user.click(await screen.findByRole('button', { name: /^Columns/ }));
    const box = () => screen.getByRole('checkbox', { name: 'Station' });
    box().focus();
    await user.keyboard(' ');
    await waitFor(() => {
      expect(box()).not.toBeChecked();
    });
    expect(box()).toHaveFocus();
    await user.keyboard(' ');
    await waitFor(() => {
      expect(box()).toBeChecked();
    });
    expect(box()).toHaveFocus();
  });

  it('keeps the last column shown', async () => {
    const h = harness();
    const user = userEvent.setup();
    await open(h, '/text-search?cols=station');
    await user.click(screen.getByRole('button', { name: /^Columns/ }));
    expect(screen.getByRole('checkbox', { name: 'Station' })).toBeDisabled();
  });

  it('uses the columns remembered for the source', async () => {
    window.localStorage.setItem('swr.textSearch.columns.bulletins', JSON.stringify(['office', 'text']));
    const h = harness();
    await open(h);
    expect(h.lastBody().columns).toEqual(['office', 'text']);
  });
});

describe('the table, the pages and the order', () => {
  it('pages with first, previous, next, last and a page box, and changes the page size', async () => {
    const h = harness({ answer: (body) => resultOf(ROWS, { total: 120, hasMore: (body.page ?? 1) < 3, page: body.page ?? 1 }) });
    const user = userEvent.setup();
    await open(h);
    expect(await screen.findByText('of 3')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Next page' }));
    await waitFor(() => {
      expect(h.lastBody().page).toBe(2);
    });
    await user.click(screen.getByRole('button', { name: 'Last page' }));
    await waitFor(() => {
      expect(h.lastBody().page).toBe(3);
    });
    expect(screen.getByRole('button', { name: 'Next page' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: 'First page' }));
    await waitFor(() => {
      expect(h.lastBody().page).toBe(1);
    });
    const box = screen.getByLabelText('Page');
    await user.clear(box);
    await user.type(box, '2{Enter}');
    await waitFor(() => {
      expect(h.lastBody().page).toBe(2);
    });
    await user.selectOptions(screen.getByLabelText('Rows per page'), '100');
    await waitFor(() => {
      expect(h.lastBody()).toMatchObject({ page: 1, pageSize: 100 });
    });
  });

  it('goes to the last page when the page asked for is past the end', async () => {
    const h = harness({ answer: (body) => resultOf(ROWS, { total: 120, page: body.page ?? 1 }) });
    const { router } = await open(h, '/text-search?page=9');
    await waitFor(() => {
      expect(new URLSearchParams(router.state.location.search).get('page')).toBe('3');
    });
  });

  it('sorts by a click on a header and adds a key with Shift (the others are kept)', async () => {
    const h = harness();
    const user = userEvent.setup();
    await open(h);
    await screen.findByRole('table');
    await user.click(within(screen.getByRole('columnheader', { name: /Station/ })).getByRole('button'));
    await waitFor(() => {
      expect(h.lastBody().sort).toEqual([{ field: 'station', direction: 'asc' }]);
    });
    expect(screen.getByRole('columnheader', { name: /Station/ })).toHaveAttribute('aria-sort', 'ascending');
    await user.keyboard('{Shift>}');
    await user.click(within(screen.getByRole('columnheader', { name: /Office/ })).getByRole('button'));
    await user.keyboard('{/Shift}');
    await waitFor(() => {
      expect(h.lastBody().sort).toEqual([
        { field: 'station', direction: 'asc' },
        { field: 'office', direction: 'asc' },
      ]);
    });
    await user.click(within(screen.getByRole('columnheader', { name: /Station/ })).getByRole('button'));
    await waitFor(() => {
      expect(h.lastBody().sort).toEqual([{ field: 'station', direction: 'desc' }]);
    });
  });

  it('does not offer a sort on a column the server cannot sort by', async () => {
    const h = harness();
    await open(h);
    await screen.findByRole('table');
    expect(within(screen.getByRole('columnheader', { name: /^Text$/ })).queryByRole('button')).toBeNull();
  });

  it('truncates a long text with Show more, and opens the whole record when the server cut it', async () => {
    const long = 'x'.repeat(200);
    const h = harness({ answer: () => resultOf([bulletinRow(1, { text: long }, ['text'])]) });
    const user = userEvent.setup();
    await open(h);
    await screen.findByRole('table');
    const row = screen.getAllByRole('row')[1] as HTMLElement;
    expect(within(row).queryByText(long)).toBeNull();
    await user.click(within(row).getByRole('button', { name: 'Show more' }));
    expect(within(row).getByText(new RegExp(long))).toBeInTheDocument();
    await user.click(within(row).getByRole('button', { name: 'Open the whole record' }));
    expect(await screen.findByRole('dialog')).toBeInTheDocument();
    expect(h.getRecord).toHaveBeenCalledWith('bulletins', 1, expect.anything());
  });
});

describe('the detail of a record', () => {
  it('shows every field and the whole text, copies it and moves to the next record', async () => {
    const h = harness();
    // `userEvent.setup()` installs a clipboard of its own, which the copy button writes to.
    const user = userEvent.setup();
    await open(h);
    await user.click(await screen.findByRole('button', { name: 'Open record 1' }));
    const dialog = await screen.findByRole('dialog', { name: 'Record 1' });
    expect(await within(dialog).findByText('BULLETIN 1 body, whole')).toBeInTheDocument();
    expect(within(dialog).getAllByText('A_FXUS61KBOX.TXT').length).toBeGreaterThan(0);
    expect(within(dialog).getByText('Stored file')).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Copy the text' }));
    expect(await within(dialog).findByText('Copied.')).toBeInTheDocument();
    expect(await navigator.clipboard.readText()).toBe('BULLETIN 1 body, whole');
    expect(within(dialog).getByRole('button', { name: 'Previous' })).toBeDisabled();
    await user.click(within(dialog).getByRole('button', { name: 'Next' }));
    expect(await screen.findByRole('dialog', { name: 'Record 2' })).toBeInTheDocument();
    expect(await screen.findByText('BULLETIN 2 body, whole')).toBeInTheDocument();
  });

  it('says so when the record cannot be read', async () => {
    const h = harness();
    h.getRecord.mockRejectedValue(apiError(404, 'textsearch.not_found'));
    const user = userEvent.setup();
    await open(h);
    await user.click(await screen.findByRole('button', { name: 'Open record 1' }));
    expect(await screen.findByText('There is no such record or saved filter.')).toBeInTheDocument();
  });
});

describe('the saved filters', () => {
  it('lists the filters of the user for the source and loads one into the address', async () => {
    const h = harness({ saved: [savedFilter(5, 'Weather office'), savedFilter(6, 'Other source', { source: 'dcs' })] });
    const user = userEvent.setup();
    const { router } = await open(h);
    const list = await screen.findByRole('combobox', { name: 'Saved filters' });
    expect(within(list).getAllByRole('option').map((o) => o.textContent)).toEqual(['Choose a saved filter', 'Weather office']);
    await user.selectOptions(list, '5');
    await waitFor(() => {
      expect(h.lastBody()).toMatchObject({
        filter: { op: 'and', children: [{ field: 'station', operator: 'equals', value: 'KWBC' }] },
        columns: ['received_at', 'station', 'text'],
        pageSize: 100,
        sort: [{ field: 'received_at', direction: 'desc' }],
      });
    });
    expect(new URLSearchParams(router.state.location.search).get('saved')).toBe('5');
    expect(within(condition(1)).getByLabelText('Value')).toHaveValue('KWBC');
  });

  it('saves the filter on screen under a name, then updates it, renames it and deletes it after a confirmation', async () => {
    const h = harness();
    const user = userEvent.setup();
    await open(h);
    await user.click(screen.getByRole('button', { name: 'Save as…' }));
    await user.type(screen.getByLabelText('Name'), 'Night shift');
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Save' }));
    await waitFor(() => {
      expect(h.createSaved).toHaveBeenCalledWith(expect.objectContaining({ name: 'Night shift', source: 'bulletins', pageSize: 50 }));
    });
    const list = await screen.findByRole('combobox', { name: 'Saved filters' });
    await waitFor(() => {
      expect(list).toHaveValue('40');
    });

    await user.click(screen.getByRole('button', { name: 'Rename' }));
    const input = screen.getByLabelText('Name');
    await user.clear(input);
    await user.type(input, 'Day shift');
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Save' }));
    await waitFor(() => {
      expect(h.updateSaved).toHaveBeenCalledWith(40, expect.objectContaining({ name: 'Day shift' }));
    });

    await user.click(screen.getByRole('button', { name: 'Delete' }));
    expect(h.deleteSaved).not.toHaveBeenCalled();
    expect(screen.getByText(/will be deleted/)).toBeInTheDocument();
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => {
      expect(h.deleteSaved).toHaveBeenCalledWith(40);
    });
  });

  it('keeps the dialog open and says why when the name is already taken', async () => {
    const h = harness();
    h.createSaved.mockRejectedValue(apiError(409, 'textsearch.filter_name_taken'));
    const user = userEvent.setup();
    await open(h);
    await user.click(screen.getByRole('button', { name: 'Save as…' }));
    await user.type(screen.getByLabelText('Name'), 'Same');
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('You already have a saved filter with this name.')).toBeInTheDocument();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });

  it('does not delete when the confirmation is cancelled', async () => {
    const h = harness({ saved: [savedFilter(5, 'Keep me')] });
    const user = userEvent.setup();
    await open(h, '/text-search?saved=5');
    await user.click(await screen.findByRole('button', { name: 'Delete' }));
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(h.deleteSaved).not.toHaveBeenCalled();
  });
});

describe('the export', () => {
  it('exports the search, not the page, in the format chosen, and hands the file to the browser', async () => {
    const h = harness();
    const saved: ExportResult[] = [];
    const user = userEvent.setup();
    render(
      <TestProviders>
        <TextSearchExport
          api={h.services.api}
          body={{ source: 'bulletins', filter: { field: 'station', operator: 'equals', value: 'KWBC' }, columns: ['station'], sort: [] }}
          formats={['csv', 'json']}
          total={3}
          limit={100_000}
          save={(result) => saved.push(result)}
        />
      </TestProviders>,
    );
    expect(screen.getByText('Exports the 3 matching records, not only this page.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Download JSON' }));
    await waitFor(() => {
      expect(saved).toHaveLength(1);
    });
    expect(h.exportSearch).toHaveBeenCalledWith(
      { source: 'bulletins', filter: { field: 'station', operator: 'equals', value: 'KWBC' }, columns: ['station'], sort: [], format: 'json' },
    );
    expect(await screen.findByText('Downloaded swr-text-bulletins.csv (3 rows).')).toBeInTheDocument();
  });

  it('is disabled with the reason when the result is empty or above the limit', () => {
    const h = harness();
    const { rerender } = render(
      <TestProviders>
        <TextSearchExport api={h.services.api} body={{ source: 'bulletins' }} formats={['csv', 'json']} total={0} limit={100} />
      </TestProviders>,
    );
    expect(screen.getByRole('button', { name: 'Download CSV' })).toBeDisabled();
    expect(screen.getByText('There is nothing to export: no record matches.')).toBeInTheDocument();
    rerender(
      <TestProviders>
        <TextSearchExport api={h.services.api} body={{ source: 'bulletins' }} formats={['csv', 'json']} total={101} limit={100} />
      </TestProviders>,
    );
    expect(screen.getByRole('button', { name: 'Download JSON' })).toBeDisabled();
    expect(screen.getByText(/larger than the 100 rows an export holds/)).toBeInTheDocument();
  });

  it('shows the progress and the failure with the reason of the server', async () => {
    const h = harness();
    let fail: (error: unknown) => void = () => undefined;
    h.exportSearch.mockImplementation(
      () =>
        new Promise<ExportResult>((_resolve, reject) => {
          fail = reject;
        }),
    );
    const user = userEvent.setup();
    render(
      <TestProviders>
        <TextSearchExport api={h.services.api} body={{ source: 'bulletins' }} formats={['csv']} total={5} limit={100} />
      </TestProviders>,
    );
    await user.click(screen.getByRole('button', { name: 'Download CSV' }));
    expect(screen.getByText('Preparing the file…')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Download CSV' })).toBeDisabled();
    await act(async () => {
      fail(apiError(429, 'textsearch.too_many_exports'));
      await Promise.resolve();
    });
    expect(await screen.findByText(/Too many exports are running/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Download CSV' })).toBeEnabled();
  });

  it('is not shown to a user who may not export files', async () => {
    const h = harness();
    await open(h, '/text-search', undefined, new Set(['receptions.view']));
    await screen.findByRole('table');
    expect(screen.queryByRole('button', { name: 'Download CSV' })).toBeNull();
  });
});
