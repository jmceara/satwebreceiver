// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { ImportedTable2d, Table2dImport, Tables2d } from '../../api/imageTables2d';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { Tables2dSection, type Table2dServices } from './Tables2dSection';

const BUILTIN: Tables2d['builtin'] = [
  {
    id: 'wxstar',
    title: 'wx-star',
    curve: 'wxstar',
    columnCurve: '',
    credit: { source: 'wx-star.com', author: 'Harry Dove-Robinson', license: 'BSD-2-Clause', url: 'https://example.invalid', note: '' },
  },
  {
    id: 'himawari9',
    title: 'Himawari-9 table, day',
    curve: 'himawari9-vs',
    columnCurve: 'himawari9-ir',
    credit: {
      source: 'USRadioguy edition of Goestools',
      author: 'Carl Reinemann (USRadioguy edition); Pieter Noordhuis (Goestools)',
      license: 'BSD-2-Clause',
      url: 'https://github.com/creinemann/goestools',
      note: 'Decoded from the PNG of the repository without any change',
    },
  },
];

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

function harness(initial: ImportedTable2d[] = []) {
  const imported = [...initial];
  const list = vi.fn<Table2dServices['list']>(() =>
    Promise.resolve({ builtin: BUILTIN, imported: [...imported], maxTables: 8, maxPngBytes: 524_288 }),
  );
  const importTable = vi.fn<Table2dServices['importTable']>((table: Table2dImport) => {
    const made = { id: table.id, title: table.title, hasCurve: table.curvePngBase64 !== undefined };
    imported.push(made);
    return Promise.resolve(made);
  });
  const deleteTable = vi.fn<Table2dServices['deleteTable']>((id) => {
    const at = imported.findIndex((table) => table.id === id);
    if (at >= 0) imported.splice(at, 1);
    return Promise.resolve(null);
  });
  return { services: { list, importTable, deleteTable } satisfies Table2dServices, list, importTable, deleteTable };
}

async function open(h: ReturnType<typeof harness>) {
  const view = render(
    <TestProviders>
      <Tables2dSection services={h.services} />
    </TestProviders>,
  );
  await waitFor(() => {
    expect(h.list).toHaveBeenCalled();
  });
  await settle();
  return view;
}

const png = (name: string) => new File([new Uint8Array([1, 2, 3])], name, { type: 'image/png' });
const submit = () => screen.getByRole('button', { name: 'Import' });

describe('the two-dimensional tables', () => {
  it('lists the built-in tables with their credit and the imported ones', async () => {
    await open(harness([{ id: 'mine', title: 'My table', hasCurve: true }]));
    expect(screen.getByText('wx-star')).toBeInTheDocument();
    expect(screen.getByText(/Harry Dove-Robinson, wx-star\.com \(BSD-2-Clause\)/)).toBeInTheDocument();
    expect(screen.getByText('My table')).toBeInTheDocument();
    expect(screen.getByText('mine')).toBeInTheDocument();
  });

  it('credits the USRadioguy edition with its authors, note and a link, and names the curve of the columns', async () => {
    await open(harness());
    expect(screen.getByText(/Carl Reinemann \(USRadioguy edition\); Pieter Noordhuis \(Goestools\), USRadioguy edition of Goestools \(BSD-2-Clause\)/)).toBeInTheDocument();
    expect(screen.getByText('Decoded from the PNG of the repository without any change')).toBeInTheDocument();
    expect(screen.getByText('Also with a curve for the columns: "himawari9-ir".')).toBeInTheDocument();
    const links = screen.getAllByRole('link', { name: 'Open the source page' });
    expect(links.map((link) => link.getAttribute('href'))).toEqual(['https://example.invalid', 'https://github.com/creinemann/goestools']);
  });

  it('says so when nothing was imported and has no accessibility violation', async () => {
    const view = await open(harness());
    expect(screen.getByText('No 2-D table was imported yet.')).toBeInTheDocument();
    expect(await accessibilityViolations(view.container)).toEqual([]);
  });

  it('imports a table with its curve as base64 and lists it', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    expect(submit()).toBeDisabled();
    await user.type(screen.getByLabelText(/^Identifier/), 'my-table');
    await user.type(screen.getByLabelText(/^Name/), 'My table');
    expect(screen.getByText('Choose the table PNG.')).toBeInTheDocument();
    await user.upload(screen.getByLabelText(/^Table \(PNG/), png('t.png'));
    await user.upload(screen.getByLabelText(/^Row curve/), png('c.png'));
    await user.click(submit());
    // Reading a file is asynchronous work of the browser: wait for the call, never for a number of ticks.
    await waitFor(() => {
      expect(h.importTable).toHaveBeenCalledWith({ id: 'my-table', title: 'My table', tablePngBase64: 'AQID', curvePngBase64: 'AQID' });
    });
    expect(await screen.findByText('Imported the table My table.')).toBeInTheDocument();
    // The list is asked for again after the import: its answer comes later than the message.
    expect(await screen.findByText('My table')).toBeInTheDocument();
  });

  it('refuses an identifier that is not lower case letters, digits and single dashes, before sending', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await user.type(screen.getByLabelText(/^Identifier/), 'Bad--id');
    expect(screen.getByText('Use 1 to 48 lower case letters, digits and single dashes.')).toBeInTheDocument();
    expect(submit()).toBeDisabled();
    expect(h.importTable).not.toHaveBeenCalled();
  });

  it('refuses a file over the limit without sending anything', async () => {
    const user = userEvent.setup({ applyAccept: false });
    const h = harness();
    await open(h);
    const big = new File([new Uint8Array(524_289)], 'big.png', { type: 'image/png' });
    await user.upload(screen.getByLabelText(/^Table \(PNG/), big);
    expect(screen.getByText(/the most accepted is 512/)).toBeInTheDocument();
    expect(h.importTable).not.toHaveBeenCalled();
  });

  it('names the refusal of the server and its detail, and keeps what was typed', async () => {
    const user = userEvent.setup();
    const h = harness();
    h.importTable.mockRejectedValueOnce(
      new ApiClientError({
        kind: 'api',
        code: 'image.invalid_table',
        message: 'm',
        status: 400,
        fields: [{ field: 'tablePngBase64', code: 'image.invalid_table', message: 'A table is 256 x 256 pixels and a curve 256 x 1.' }],
      }),
    );
    await open(h);
    await user.type(screen.getByLabelText(/^Identifier/), 'x');
    await user.type(screen.getByLabelText(/^Name/), 'X');
    await user.upload(screen.getByLabelText(/^Table \(PNG/), png('t.png'));
    await user.click(submit());
    expect(await screen.findByText('The table was not imported.')).toBeInTheDocument();
    expect(screen.getByText('The table could not be read.')).toBeInTheDocument();
    expect(screen.getByText(/A table is 256 x 256 pixels and a curve 256 x 1\./)).toBeInTheDocument();
    expect(screen.getByLabelText(/^Identifier/)).toHaveValue('x');
  });

  it('names the refusal of an identifier already taken and of a full library', async () => {
    const user = userEvent.setup();
    const h = harness();
    h.importTable.mockRejectedValueOnce(new ApiClientError({ kind: 'api', code: 'image.table_exists', message: 'm', status: 409 }));
    await open(h);
    await user.type(screen.getByLabelText(/^Identifier/), 'x');
    await user.type(screen.getByLabelText(/^Name/), 'X');
    await user.upload(screen.getByLabelText(/^Table \(PNG/), png('t.png'));
    await user.click(submit());
    expect(await screen.findByText('A table with this name already exists. Choose another name.')).toBeInTheDocument();
    h.importTable.mockRejectedValueOnce(new ApiClientError({ kind: 'api', code: 'image.table_library_full', message: 'm', status: 409 }));
    await user.click(submit());
    expect(await screen.findByText('The most 2-D tables are already kept. Delete one first.')).toBeInTheDocument();
  });

  it('asks before removing a table and then removes it', async () => {
    const user = userEvent.setup();
    const h = harness([{ id: 'mine', title: 'My table', hasCurve: false }]);
    await open(h);
    await user.click(screen.getByRole('button', { name: 'Delete the table My table' }));
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(h.deleteTable).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Delete the table My table' }));
    await user.click(screen.getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('No 2-D table was imported yet.')).toBeInTheDocument();
    expect(h.deleteTable).toHaveBeenCalledWith('mine');
  });

  it('says a table is gone when the server no longer has it and refreshes the list', async () => {
    const user = userEvent.setup();
    const h = harness([{ id: 'mine', title: 'My table', hasCurve: false }]);
    h.deleteTable.mockRejectedValueOnce(new ApiClientError({ kind: 'api', code: 'image.table_not_found', message: 'm', status: 404 }));
    await open(h);
    await user.click(screen.getByRole('button', { name: 'Delete the table My table' }));
    await user.click(screen.getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('This table no longer exists.')).toBeInTheDocument();
    await waitFor(() => {
      expect(h.list.mock.calls.length).toBeGreaterThan(1);
    });
  });
});
