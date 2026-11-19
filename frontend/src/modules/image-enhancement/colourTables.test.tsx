// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { ChainStep, EnhancementVersion, OperationInfo, OperationList } from '../../api/enhancement';
import { ApiClientError } from '../../api/errors';
import type { ImageTables, ImportedTable, TableImport } from '../../api/imageTables';
import type { ProductDetail } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { ImageEnhancementPage, type EnhancementServices } from './ImageEnhancementPage';

const ID = 'ab'.repeat(16);
const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);

const PRODUCT: ProductDetail = {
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
  widthPx: 5424,
  heightPx: 5424,
  bitDepth: 10,
  reception: 'goes19',
  sizeBytes: 29_400_000,
  indexedAt: '2026-11-14T12:30:00.000Z',
  checksum: 'c'.repeat(64),
  checksumAlgorithm: 'sha256',
  plugin: 'goes-hrit',
};

const preset = (options: string[], fallback: string) =>
  ({ name: 'preset', type: 'choice', options: ['custom', ...options], default: fallback, unit: '' }) as const;
const custom = { name: 'custom', type: 'text', maxLength: 8192, unit: '' } as const;

const INVERT: OperationInfo = { id: 'invert', version: 1, bitDepth: 'preserved', channels: 'gray', parameters: [] };
const LUT: OperationInfo = {
  id: 'lut',
  version: 1,
  bitDepth: 'preserved',
  channels: 'gray',
  parameters: [preset(['identity'], 'identity'), custom],
};
const COLORMAP: OperationInfo = {
  id: 'colormap',
  version: 1,
  bitDepth: 'eight',
  channels: 'grayToColor',
  parameters: [preset(['grayscale', 'cold-tops'], 'grayscale'), custom],
};
const GRADIENT: OperationInfo = {
  id: 'gradient',
  version: 1,
  bitDepth: 'eight',
  channels: 'grayToColor',
  parameters: [preset(['ir-gray', 'ir-enhanced'], 'ir-gray'), custom],
};
// An operation with a text parameter that is not a table.
const NOTE: OperationInfo = {
  id: 'note',
  version: 1,
  bitDepth: 'preserved',
  channels: 'gray',
  parameters: [{ name: 'label', type: 'text', maxLength: 10, unit: '' }],
};

// The legend and caption band (task 248): it takes a gray or a colour image, so it can follow a colour step.
const ANNOTATE: OperationInfo = {
  id: 'annotate',
  version: 1,
  bitDepth: 'preserved',
  channels: 'any',
  parameters: [{ name: 'legend', type: 'boolean', default: true, unit: '' }],
};

const OPERATIONS: OperationList = {
  operations: [INVERT, LUT, COLORMAP, GRADIENT, NOTE, ANNOTATE],
  maxSteps: 16,
  minPreviewSide: 64,
  maxPreviewSide: 2048,
};

const credit = (source: string, license: string) => ({
  source,
  author: 'Pieter Noordhuis',
  license,
  url: 'https://example.org/source',
  note: '',
});

const DEFINITION = 'unit K\nstop 178 #ffffff\nstop 333 #000000\n';
const IMPORTED: ImportedTable = {
  id: 'ir-mine',
  kind: 'gradient',
  name: 'IR mine',
  unit: 'K',
  definition: DEFINITION,
  entries: 2,
  range: { min: 178, max: 333 },
  transparent: false,
  format: 'text',
  createdAt: '2026-11-18T10:00:00.000Z',
};
const LIMITS = { maxBytes: 65_536, maxStrip: 4096, maxImported: 32, maxTextBytes: 8192, maxName: 64 };

function catalog(imported: ImportedTable[]): ImageTables {
  return {
    builtin: [
      { id: 'identity', kind: 'lut', title: 'Identity curve', description: 'Leaves every value.', unit: '', range: null, transparent: false, credit: credit('Project', 'GPL-3.0') },
      { id: 'grayscale', kind: 'colormap', title: 'Grayscale map', description: 'Black to white.', unit: '', range: null, transparent: false, credit: credit('Project', 'GPL-3.0') },
      { id: 'cold-tops', kind: 'colormap', title: 'Cold tops', description: 'Cold cloud tops.', unit: '', range: null, transparent: false, credit: credit('Project', 'GPL-3.0') },
      {
        id: 'ir-gray',
        kind: 'gradient',
        title: 'Infrared gray',
        description: 'A gray ramp over the infrared range.',
        unit: 'K',
        range: { min: 178, max: 333 },
        transparent: false,
        credit: credit('Goestools goesproc-goesr.conf', 'MIT'),
      },
      {
        id: 'ir-enhanced',
        kind: 'gradient',
        title: 'Infrared enhanced',
        description: 'Colours for cold tops.',
        unit: 'K',
        range: { min: 163, max: 330 },
        transparent: true,
        credit: { source: 'usradioguy.com', author: '', license: 'Used with credit', url: 'javascript:alert(1)', note: 'Credit required.' },
      },
    ],
    imported,
    limits: LIMITS,
  };
}

const urlOf = (input: RequestInfo | URL): string => (typeof input === 'string' ? input : input instanceof URL ? input.href : input.url);

interface Options {
  readonly tables?: Error;
  readonly imported?: ImportedTable[];
  readonly preview?: (chain: ChainStep[]) => Response | Promise<Response>;
  readonly importTable?: (table: TableImport) => Promise<{ items: ImportedTable[] }>;
}

function harness(options: Options = {}) {
  const imported = [...(options.imported ?? [IMPORTED])];
  const getImageTables = vi.fn<EnhancementServices['api']['getImageTables']>(() =>
    options.tables === undefined ? Promise.resolve(catalog([...imported])) : Promise.reject(options.tables),
  );
  const importImageTable = vi.fn<EnhancementServices['api']['importImageTable']>((table) => {
    if (options.importTable !== undefined) return options.importTable(table);
    const made: ImportedTable = { ...IMPORTED, id: 'made', name: table.name, kind: table.kind };
    imported.push(made);
    return Promise.resolve({ items: [made] });
  });
  const deleteImageTable = vi.fn<EnhancementServices['api']['deleteImageTable']>((id) => {
    const at = imported.findIndex((table) => table.id === id);
    if (at >= 0) imported.splice(at, 1);
    return Promise.resolve(null);
  });
  const saveEnhancement = vi.fn<EnhancementServices['api']['saveEnhancement']>(() => Promise.reject(new Error('not expected')));
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    if (urlOf(input).endsWith('/enhancements/preview')) {
      const body = JSON.parse(typeof init?.body === 'string' ? init.body : '{}') as { chain: ChainStep[] };
      if (options.preview !== undefined) return Promise.resolve(options.preview(body.chain));
      return Promise.resolve(
        new Response(PNG, { headers: { 'Content-Type': 'image/png', 'X-Image-Width': '1024', 'X-Image-Height': '1024', 'X-Source-Width': '5424', 'X-Source-Height': '5424', 'X-Image-Bit-Depth': '10', 'X-Image-Reduced': 'true', 'X-Image-Channels': '1' } }),
      );
    }
    return Promise.resolve(new Response(PNG, { headers: { 'Content-Type': 'image/png', 'X-Image-Variant': 'display-rendition' } }));
  });
  const services: EnhancementServices = {
    api: {
      getProduct: () => Promise.resolve(PRODUCT),
      getImageOperations: () => Promise.resolve(OPERATIONS),
      getEnhancements: () => Promise.resolve({ items: [], maxVersions: 100 }),
      saveEnhancement,
      getImageTables,
      importImageTable,
      deleteImageTable,
    },
    fetcher,
    debounceMs: 5,
    busyDelayMs: 5,
    retryDelayMs: 0,
  };
  const previews = () =>
    fetcher.mock.calls
      .filter(([input]) => urlOf(input).endsWith('/enhancements/preview'))
      .map(([, init]) => (JSON.parse(typeof init?.body === 'string' ? init.body : '{}') as { chain: ChainStep[] }).chain);
  return { services, getImageTables, importImageTable, deleteImageTable, saveEnhancement, previews };
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

async function open(h: ReturnType<typeof harness>, language?: 'pt-BR') {
  const router = createMemoryRouter([{ path: '/image-enhancement', element: <ImageEnhancementPage services={h.services} /> }], {
    initialEntries: [`/image-enhancement?product=${ID}`],
  });
  const view = render(
    <TestProviders language={language}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  return view;
}

async function addStep(user: ReturnType<typeof userEvent.setup>, name: string) {
  await user.selectOptions(screen.getByLabelText('Operation'), name);
  await user.click(screen.getByRole('button', { name: 'Add step' }));
}

const lastChain = (h: ReturnType<typeof harness>) => h.previews().at(-1);

beforeEach(() => {
  let next = 0;
  Object.defineProperty(URL, 'createObjectURL', { value: () => `blob:test/${String((next += 1))}`, configurable: true });
  Object.defineProperty(URL, 'revokeObjectURL', { value: () => undefined, configurable: true });
});

afterEach(() => {
  Reflect.deleteProperty(URL, 'createObjectURL');
  Reflect.deleteProperty(URL, 'revokeObjectURL');
});

describe('the table picker of a step', () => {
  it('lists the built-in tables of the kind by title, then the imported ones, then custom text', async () => {
    const user = userEvent.setup();
    await open(harness());
    await addStep(user, 'Gradient');
    const select = screen.getByLabelText('Table');
    expect(within(select).getByRole('group', { name: 'Built-in' })).toBeInTheDocument();
    expect(within(select).getByRole('option', { name: 'Infrared gray' })).toBeInTheDocument();
    expect(within(select).getByRole('option', { name: 'Infrared enhanced' })).toBeInTheDocument();
    expect(within(within(select).getByRole('group', { name: 'Imported' })).getByRole('option', { name: 'IR mine' })).toBeInTheDocument();
    expect(within(within(select).getByRole('group', { name: 'Custom' })).getByRole('option', { name: 'Custom text' })).toBeInTheDocument();
    // Tables of another kind are not offered, and the identifier is not the label.
    expect(within(select).queryByRole('option', { name: 'Cold tops' })).toBeNull();
    expect(within(select).queryByRole('option', { name: 'ir-gray' })).toBeNull();
    expect(select).toHaveValue('b:ir-gray');
  });

  it('is built for any operation that has a preset with custom and a text custom, by its kind', async () => {
    const user = userEvent.setup();
    await open(harness());
    await addStep(user, 'Lookup table');
    expect(within(screen.getByLabelText('Table')).getByRole('option', { name: 'Identity curve' })).toBeInTheDocument();
    expect(within(screen.getByLabelText('Table')).queryByRole('option', { name: 'Infrared gray' })).toBeNull();
    await addStep(user, 'Colour map');
    const selects = screen.getAllByLabelText('Table');
    expect(within(selects[1] as HTMLElement).getByRole('option', { name: 'Cold tops' })).toBeInTheDocument();
  });

  it('shows the description, the range with its unit and the credit of a built-in table beside it', async () => {
    const user = userEvent.setup();
    await open(harness());
    await addStep(user, 'Gradient');
    expect(screen.getByText('A gray ramp over the infrared range.')).toBeInTheDocument();
    expect(screen.getByText('K, 178 to 333')).toBeInTheDocument();
    const credit = screen.getByTestId('table-credit');
    expect(within(credit).getByText('Source: Goestools goesproc-goesr.conf')).toBeInTheDocument();
    expect(within(credit).getByText('Author: Pieter Noordhuis')).toBeInTheDocument();
    expect(within(credit).getByText('License: MIT')).toBeInTheDocument();
    const link = within(credit).getByRole('link', { name: 'Open the source page' });
    expect(link).toHaveAttribute('href', 'https://example.org/source');
    expect(link).toHaveAttribute('target', '_blank');
    expect(link).toHaveAttribute('rel', 'noopener noreferrer');
  });

  it('follows the selection: the credit of the other table, a note, no link for an address that is not a web one', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await addStep(user, 'Gradient');
    await user.selectOptions(screen.getByLabelText('Table'), 'Infrared enhanced');
    const credit = screen.getByTestId('table-credit');
    expect(within(credit).getByText('Source: usradioguy.com')).toBeInTheDocument();
    expect(within(credit).getByText('License: Used with credit')).toBeInTheDocument();
    expect(within(credit).getByText('Credit required.')).toBeInTheDocument();
    expect(within(credit).queryByText(/Author:/)).toBeNull();
    expect(within(credit).queryByRole('link')).toBeNull();
    expect(screen.getByText(/Some entries are transparent/)).toBeInTheDocument();
    await waitFor(() => {
      expect(lastChain(h)?.[0]?.parameters).toEqual({ preset: 'ir-enhanced', custom: '' });
    });
  });

  it('writes preset custom and the definition for an imported table, and clears it for a built-in one', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await addStep(user, 'Gradient');
    await user.selectOptions(screen.getByLabelText('Table'), 'IR mine');
    await waitFor(() => {
      expect(lastChain(h)?.[0]?.parameters).toEqual({ preset: 'custom', custom: DEFINITION });
    });
    expect(screen.getByLabelText('Table')).toHaveValue('i:ir-mine');
    expect(screen.getByText(/Imported table with 2 entries/)).toBeInTheDocument();
    // An imported table has no text box and no built-in credit.
    expect(screen.queryByLabelText('Table text')).toBeNull();
    expect(screen.queryByTestId('table-credit')).toBeNull();
    await user.selectOptions(screen.getByLabelText('Table'), 'Infrared gray');
    await waitFor(() => {
      expect(lastChain(h)?.[0]?.parameters).toEqual({ preset: 'ir-gray', custom: '' });
    });
  });

  it('shows an editable monospace text for custom text, with the format hint and the characters used', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await addStep(user, 'Gradient');
    await user.selectOptions(screen.getByLabelText('Table'), 'Custom text');
    const text = screen.getByLabelText('Table text');
    expect(text.tagName).toBe('TEXTAREA');
    expect(text).toHaveClass('enhance-textarea');
    expect(text).toHaveValue('');
    expect(screen.getByText(/stop 333 #000000/)).toBeInTheDocument();
    expect(screen.getByText(/0 of 8,192 characters/)).toBeInTheDocument();
    // The credit belongs to a built-in table only.
    expect(screen.queryByTestId('table-credit')).toBeNull();
    const written = 'unit K\nstop 1 #000000\nstop 2 #ffffff\n';
    fireEvent.change(text, { target: { value: written } });
    expect(screen.getByText(new RegExp(`${String(written.length)} of 8,192 characters`))).toBeInTheDocument();
    await waitFor(() => {
      expect(lastChain(h)?.[0]?.parameters).toEqual({ preset: 'custom', custom: written });
    });
  });

  it('keeps the text box while the text typed is the text of an imported table', async () => {
    const user = userEvent.setup();
    await open(harness());
    await addStep(user, 'Gradient');
    await user.selectOptions(screen.getByLabelText('Table'), 'Custom text');
    fireEvent.change(screen.getByLabelText('Table text'), { target: { value: DEFINITION } });
    expect(screen.getByLabelText('Table text')).toHaveValue(DEFINITION);
    expect(screen.getByLabelText('Table')).toHaveValue('custom');
  });

  it('starts the text from the table that was chosen before', async () => {
    const user = userEvent.setup();
    await open(harness());
    await addStep(user, 'Gradient');
    await user.selectOptions(screen.getByLabelText('Table'), 'IR mine');
    await user.selectOptions(screen.getByLabelText('Table'), 'Custom text');
    expect(screen.getByLabelText('Table text')).toHaveValue(DEFINITION);
  });

  it('marks a text longer than the descriptor allows and sends nothing', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await addStep(user, 'Gradient');
    await user.selectOptions(screen.getByLabelText('Table'), 'Custom text');
    await settle();
    const before = h.previews().length;
    fireEvent.change(screen.getByLabelText('Table text'), { target: { value: 'x'.repeat(8193) } });
    expect(screen.getByText('Use at most 8,192 characters.')).toBeInTheDocument();
    expect(screen.getByLabelText('Table text')).toBeInvalid();
    expect(screen.getByText('A value is not valid yet, so the preview is not updated. Fix the marked values.')).toBeInTheDocument();
    await settle();
    expect(h.previews().length).toBe(before);
  });

  it('falls back to the plain list of identifiers, with a small alert, when the catalog failed', async () => {
    const user = userEvent.setup();
    const h = harness({ tables: new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'm', status: null }) });
    await open(h);
    await addStep(user, 'Gradient');
    expect(screen.getByText(/table catalog could not be loaded/)).toBeInTheDocument();
    const select = screen.getByLabelText('Table');
    expect(within(select).getByRole('option', { name: 'ir-gray' })).toBeInTheDocument();
    expect(within(select).getByRole('option', { name: 'ir-enhanced' })).toBeInTheDocument();
    expect(screen.queryByTestId('table-credit')).toBeNull();
    // The screen is not blocked: a preset is chosen, and the text of a custom table is still written.
    await user.selectOptions(select, 'ir-enhanced');
    await waitFor(() => {
      expect(lastChain(h)?.[0]?.parameters).toEqual({ preset: 'ir-enhanced', custom: '' });
    });
    await user.selectOptions(select, 'custom');
    const text = screen.getByLabelText('Table text');
    expect(text.tagName).toBe('TEXTAREA');
    fireEvent.change(text, { target: { value: 'unit K' } });
    await waitFor(() => {
      expect(lastChain(h)?.[0]?.parameters).toEqual({ preset: 'custom', custom: 'unit K' });
    });
  });

  it('renders any other text descriptor as a labelled monospace text box', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await addStep(user, 'note');
    const box = screen.getByLabelText('label');
    expect(box.tagName).toBe('TEXTAREA');
    expect(box).toHaveClass('enhance-textarea');
    fireEvent.change(box, { target: { value: 'hello' } });
    expect(screen.getByText('5 of 10 characters')).toBeInTheDocument();
    await waitFor(() => {
      expect(lastChain(h)?.[0]?.parameters).toEqual({ label: 'hello' });
    });
    fireEvent.change(box, { target: { value: 'much too long' } });
    expect(screen.getByText('Use at most 10 characters.')).toBeInTheDocument();
  });

  it('shows the problem the server names for the step of a gradient on an image without physical values', async () => {
    const user = userEvent.setup();
    const h = harness({
      preview: () =>
        new Response(
          JSON.stringify({
            error: {
              code: 'image.invalid_chain',
              class: 'invalid_input',
              message: 'm',
              requestId: 'r',
              fields: [{ field: 'chain[0]', code: 'image.invalid_chain', message: 'This step needs the physical values of the pixels, which this image does not have.' }],
            },
          }),
          { status: 400, headers: { 'Content-Type': 'application/json' } },
        ),
    });
    await open(h);
    await addStep(user, 'Gradient');
    expect(await screen.findByText('This step needs the physical values of the pixels, and this image has none.')).toBeInTheDocument();
  });

  it('is in Brazilian Portuguese, with the origin and license labels translated and the catalog text as the server sent it', async () => {
    const user = userEvent.setup();
    await open(harness(), 'pt-BR');
    await user.selectOptions(screen.getByLabelText('Operação'), 'Gradiente');
    await user.click(screen.getByRole('button', { name: 'Adicionar passo' }));
    expect(screen.getByLabelText('Tabela')).toHaveValue('b:ir-gray');
    const credit = screen.getByTestId('table-credit');
    expect(within(credit).getByText('Licença: MIT')).toBeInTheDocument();
    expect(within(credit).getByText('Fonte: Goestools goesproc-goesr.conf')).toBeInTheDocument();
    expect(screen.getByText('A gray ramp over the infrared range.')).toBeInTheDocument();
    expect(screen.getByText('K, de 178 a 333')).toBeInTheDocument();
  });
});

describe('a colour result', () => {
  const colourPreview = () =>
    new Response(PNG, {
      headers: {
        'Content-Type': 'image/png',
        'X-Image-Width': '1024',
        'X-Image-Height': '1024',
        'X-Source-Width': '5424',
        'X-Source-Height': '5424',
        'X-Image-Bit-Depth': '8',
        'X-Image-Reduced': 'true',
        'X-Image-Channels': '3',
      },
    });

  const COLOUR_VERSION: EnhancementVersion = {
    id: 'cd'.repeat(16),
    kind: 'enhanced',
    widthPx: 5424,
    heightPx: 5424,
    bitDepth: 8,
    channels: 3,
    sizeBytes: 3_100_000,
    createdAt: '2026-11-18T10:00:00.000Z',
    fileName: 'goes-19_image-abi_C13_20261114T120500Z_derived-enhanced.png',
    checksum: 'e'.repeat(64),
    checksumAlgorithm: 'sha256',
    chain: [{ id: 'colormap', version: 1, parameters: { preset: 'grayscale', custom: '' } }],
    digest: 'abcd1234',
    available: true,
  };

  it('keeps Save enabled for a colour chain, previews it and stores it as a colour version', async () => {
    const user = userEvent.setup();
    const h = harness({ preview: colourPreview });
    h.saveEnhancement.mockResolvedValue({ created: true, version: COLOUR_VERSION });
    await open(h);
    await addStep(user, 'Invert');
    expect(screen.getByRole('button', { name: 'Save as a new version' })).toBeEnabled();
    await addStep(user, 'Colour map');
    const save = screen.getByRole('button', { name: 'Save as a new version' });
    expect(save).toBeEnabled();
    expect(save).not.toHaveAccessibleDescription();
    expect(screen.queryByText(/can be previewed but not stored/)).toBeNull();
    await waitFor(() => {
      expect(screen.getByText('Colour result')).toBeInTheDocument();
    });
    expect(screen.getByText(/Saved, it becomes a colour version/)).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /Enhanced:/ })).toBeInTheDocument();
    await user.click(save);
    await waitFor(() => {
      expect(screen.getByText('Version stored')).toBeInTheDocument();
    });
    expect(h.saveEnhancement).toHaveBeenCalledTimes(1);
    const sent = h.saveEnhancement.mock.calls[0]?.[1];
    expect(sent?.map((step) => step.id)).toEqual(['invert', 'colormap']);
    expect(screen.getByText('RGB colour')).toBeInTheDocument();
    expect(screen.getByText('8 bit')).toBeInTheDocument();
  });

  it('lists a stored colour version with its channels, and a grayscale one without', async () => {
    const h = harness();
    const grayVersion: EnhancementVersion = { ...COLOUR_VERSION, id: '11'.repeat(16), channels: 1, bitDepth: 10 };
    const rgba: EnhancementVersion = { ...COLOUR_VERSION, id: '22'.repeat(16), channels: 4 };
    h.services = {
      ...h.services,
      api: { ...h.services.api, getEnhancements: () => Promise.resolve({ items: [COLOUR_VERSION, rgba, grayVersion], maxVersions: 100 }) },
    };
    await open(h);
    expect(screen.getByText(/RGB colour ·/)).toBeInTheDocument();
    expect(screen.getByText(/RGBA colour \(with transparency\) ·/)).toBeInTheDocument();
    expect(screen.getAllByText(/10 bit/)).toHaveLength(1);
    expect(screen.getAllByText(/RGB/)).toHaveLength(2);
  });

  it('says the colour result is a version to look at, in Brazilian Portuguese too', async () => {
    const user = userEvent.setup();
    const h = harness({ preview: colourPreview });
    await open(h, 'pt-BR');
    await user.selectOptions(screen.getByLabelText('Operação'), 'Mapa de cores');
    await user.click(screen.getByRole('button', { name: 'Adicionar passo' }));
    await waitFor(() => {
      expect(screen.getByText(/Guardada, vira uma versão colorida/)).toBeInTheDocument();
    });
    expect(screen.getByRole('button', { name: 'Guardar como nova versão' })).toBeEnabled();
  });

  it('shows no colour badge for a gray preview', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await addStep(user, 'Invert');
    await waitFor(() => {
      expect(screen.getByRole('img', { name: /Enhanced:/ })).toBeInTheDocument();
    });
    expect(screen.queryByText('Colour result')).toBeNull();
    expect(screen.getByText(/Image bit depth: 10 bit/)).toBeInTheDocument();
  });

  it('does not offer to add a step after a step that makes colour, and says why', async () => {
    const user = userEvent.setup();
    await open(harness());
    await addStep(user, 'Gradient');
    const add = screen.getByRole('button', { name: 'Add step' });
    expect(add).toBeDisabled();
    const hint = screen.getByText('Only the legend and caption step can follow a step that makes a colour image. Remove the colour step to add other steps.');
    expect(add).toHaveAccessibleDescription(hint.textContent);
    expect(screen.getByText('This step makes a colour image: only the legend and caption step can follow it.')).toBeInTheDocument();
    // The legend and caption band takes a colour image: it can follow the colour step (task 248).
    await user.selectOptions(screen.getByLabelText('Operation'), 'Legend and caption band');
    expect(screen.getByRole('button', { name: 'Add step' })).toBeEnabled();
    expect(screen.queryByText(/Only the legend and caption step can follow/)).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Add step' }));
    expect(screen.getByRole('button', { name: 'Remove Legend and caption band' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Remove Legend and caption band' }));
    await user.click(screen.getByRole('button', { name: 'Remove Gradient' }));
    expect(screen.getByRole('button', { name: 'Add step' })).toBeEnabled();
  });
});

describe('the Tables panel', () => {
  async function openPanel(h: ReturnType<typeof harness>) {
    const view = await open(h);
    await userEvent.click(screen.getByRole('button', { name: 'Show tables' }));
    await settle();
    return view;
  }

  it('starts closed and lists the imported tables with their facts when opened', async () => {
    const h = harness();
    await open(h);
    const toggle = screen.getByRole('button', { name: 'Show tables' });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByText('IR mine')).toBeNull();
    await userEvent.click(toggle);
    await settle();
    expect(screen.getByRole('button', { name: 'Hide tables' })).toHaveAttribute('aria-expanded', 'true');
    const item = screen.getByText('IR mine', { selector: 'strong' }).closest('li') as HTMLElement;
    expect(within(item).getByText('Gradient')).toBeInTheDocument();
    expect(within(item).getByText('Entries')).toBeInTheDocument();
    expect(within(item).getByText('178 to 333')).toBeInTheDocument();
    expect(within(item).getByText('Text')).toBeInTheDocument();
    expect(within(item).getByText('K')).toBeInTheDocument();
    expect(within(item).getByText(/2026/)).toBeInTheDocument();
  });

  it('says so when no table is imported', async () => {
    await openPanel(harness({ imported: [] }));
    expect(screen.getByText('No table imported yet.')).toBeInTheDocument();
  });

  it('asks for confirmation before it deletes, and keeps the table when cancelled', async () => {
    const user = userEvent.setup();
    const h = harness();
    await openPanel(h);
    await user.click(screen.getByRole('button', { name: 'Delete IR mine' }));
    const dialog = screen.getByRole('dialog', { name: 'Delete this table?' });
    expect(within(dialog).getByText(/IR mine/)).toBeInTheDocument();
    expect(h.deleteImageTable).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(h.deleteImageTable).not.toHaveBeenCalled();
    expect(screen.getByText('IR mine', { selector: 'strong' })).toBeInTheDocument();
  });

  it('deletes after the confirmation and refreshes the list and the pickers', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await addStep(user, 'Gradient');
    await user.click(screen.getByRole('button', { name: 'Show tables' }));
    await settle();
    await user.click(screen.getByRole('button', { name: 'Delete IR mine' }));
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await settle();
    expect(h.deleteImageTable).toHaveBeenCalledWith('ir-mine');
    expect(h.getImageTables).toHaveBeenCalledTimes(2);
    expect(screen.getByText('No table imported yet.')).toBeInTheDocument();
    expect(within(screen.getByLabelText('Table')).queryByRole('option', { name: 'IR mine' })).toBeNull();
  });

  it('shows the message when a delete is refused', async () => {
    const user = userEvent.setup();
    const h = harness();
    h.deleteImageTable.mockRejectedValueOnce(new ApiClientError({ kind: 'api', code: 'image.table_not_found', message: 'm', status: 404 }));
    await openPanel(h);
    await user.click(screen.getByRole('button', { name: 'Delete IR mine' }));
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await settle();
    expect(screen.getByText('This table no longer exists.')).toBeInTheDocument();
  });

  it('shows the limits as help text', async () => {
    await openPanel(harness());
    expect(screen.getByText(/At most 64 KiB per file, 4,096 pixels in a PNG strip, 32 imported tables, 64 characters in a name\./)).toBeInTheDocument();
  });

  it('shows the error of the catalog with a retry instead of the form', async () => {
    const h = harness({ tables: new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'm', status: null }) });
    await openPanel(h);
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
    expect(screen.queryByRole('form', { name: 'Import a table' })).toBeNull();
  });
});

describe('the import form', () => {
  async function openForm(h: ReturnType<typeof harness>) {
    const view = await open(h);
    await userEvent.click(screen.getByRole('button', { name: 'Show tables' }));
    await settle();
    return view;
  }
  const submit = () => screen.getByRole('button', { name: /^Import(ing…)?$/ });
  const file = (name: string, content: string, type = 'text/plain') => new File([content], name, { type });

  it('keeps Submit disabled, with the reason, until the name, the file and (for a PNG strip) the values are given', async () => {
    const user = userEvent.setup();
    await openForm(harness());
    expect(submit()).toBeDisabled();
    expect(screen.getByText('Enter a name.')).toBeInTheDocument();
    await user.type(screen.getByLabelText(/^Name/), 'My gradient');
    expect(screen.getByText('Choose a file.')).toBeInTheDocument();
    await user.upload(screen.getByLabelText(/^File\b/), file('g.txt', DEFINITION));
    expect(submit()).toBeEnabled();
    await user.selectOptions(screen.getByLabelText('Format of the file'), 'PNG strip');
    expect(submit()).toBeDisabled();
    await user.upload(screen.getByLabelText(/^File\b/), file('g.png', 'x', 'image/png'));
    expect(screen.getByText('Give two different numbers for the first and last pixel.')).toBeInTheDocument();
    await user.type(screen.getByLabelText(/^Value of the first pixel/), '178');
    expect(submit()).toBeDisabled();
    await user.type(screen.getByLabelText(/^Value of the last pixel/), '178');
    expect(submit()).toBeDisabled();
    await user.clear(screen.getByLabelText(/^Value of the last pixel/));
    await user.type(screen.getByLabelText(/^Value of the last pixel/), '333');
    expect(submit()).toBeEnabled();
  });

  it('offers the Goestools format only for a gradient and shows the values only for a PNG strip gradient', async () => {
    const user = userEvent.setup();
    await openForm(harness());
    const format = screen.getByLabelText('Format of the file');
    expect(within(format).getAllByRole('option').map((option) => option.textContent)).toEqual(['Text', 'Goestools gradient config', 'PNG strip']);
    expect(screen.queryByLabelText(/^Value of the first pixel/)).toBeNull();
    await user.selectOptions(format, 'Goestools gradient config');
    expect(screen.getByText(/every \[handler\.gradient\.NAME\] block becomes a gradient/)).toBeInTheDocument();
    await user.selectOptions(screen.getByLabelText('Kind'), 'Colour map');
    // The format that cannot apply is dropped, and the unit and values of a gradient are hidden.
    expect(screen.getByLabelText('Format of the file')).toHaveValue('text');
    expect(within(screen.getByLabelText('Format of the file')).queryByRole('option', { name: 'Goestools gradient config' })).toBeNull();
    expect(screen.queryByLabelText('Unit')).toBeNull();
    await user.selectOptions(screen.getByLabelText('Format of the file'), 'PNG strip');
    expect(screen.queryByLabelText(/^Value of the first pixel/)).toBeNull();
    await user.selectOptions(screen.getByLabelText('Kind'), 'Gradient');
    expect(screen.getByLabelText(/^Value of the first pixel/)).toBeInTheDocument();
  });

  it('sends the text of the file for a text format, with the unit, and refreshes the list', async () => {
    const user = userEvent.setup();
    const h = harness();
    await openForm(h);
    await user.type(screen.getByLabelText(/^Name/), 'My gradient');
    await user.type(screen.getByLabelText('Unit'), 'C');
    await user.upload(screen.getByLabelText(/^File\b/), file('g.txt', DEFINITION));
    await user.click(submit());
    await settle();
    expect(h.importImageTable).toHaveBeenCalledWith({ kind: 'gradient', name: 'My gradient', format: 'text', data: DEFINITION, unit: 'C' });
    expect(screen.getByText('Imported 1 table: My gradient.')).toBeInTheDocument();
    expect(h.getImageTables).toHaveBeenCalledTimes(2);
    expect(screen.getByText('My gradient', { selector: 'strong' })).toBeInTheDocument();
    // The form is ready for the next file.
    expect(screen.getByLabelText(/^Name/)).toHaveValue('');
    expect(submit()).toBeDisabled();
  });

  it('sends a Goestools file as text and lists every gradient it made', async () => {
    const user = userEvent.setup();
    const h = harness({
      importTable: () =>
        Promise.resolve({
          items: [
            { ...IMPORTED, id: 'a', name: 'ir-a' },
            { ...IMPORTED, id: 'b', name: 'ir-b' },
          ],
        }),
    });
    await openForm(h);
    await user.selectOptions(screen.getByLabelText('Format of the file'), 'Goestools gradient config');
    await user.type(screen.getByLabelText(/^Name/), 'goes');
    await user.upload(screen.getByLabelText(/^File\b/), file('goes.conf', '[handler.gradient.ir]\n'));
    await user.click(submit());
    await settle();
    expect(h.importImageTable).toHaveBeenCalledWith({ kind: 'gradient', name: 'goes', format: 'goestools', data: '[handler.gradient.ir]\n' });
    expect(screen.getByText('Imported 2 tables: ir-a, ir-b.')).toBeInTheDocument();
  });

  it('sends the bytes of a PNG strip in base64 with the values of its first and last pixel', async () => {
    const user = userEvent.setup();
    const h = harness();
    await openForm(h);
    await user.selectOptions(screen.getByLabelText('Format of the file'), 'PNG strip');
    await user.type(screen.getByLabelText(/^Name/), 'Strip');
    await user.upload(screen.getByLabelText(/^File\b/), new File([new Uint8Array([1, 2, 3])], 's.png', { type: 'image/png' }));
    await user.type(screen.getByLabelText(/^Value of the first pixel/), '163,5');
    await user.type(screen.getByLabelText(/^Value of the last pixel/), '330');
    await user.click(submit());
    await settle();
    expect(h.importImageTable).toHaveBeenCalledWith({ kind: 'gradient', name: 'Strip', format: 'png-strip', dataBase64: 'AQID', min: 163.5, max: 330 });
  });

  it('sends a colour map without a unit or values', async () => {
    const user = userEvent.setup();
    const h = harness();
    await openForm(h);
    await user.selectOptions(screen.getByLabelText('Kind'), 'Colour map');
    await user.type(screen.getByLabelText(/^Name/), 'Map');
    await user.upload(screen.getByLabelText(/^File\b/), file('m.txt', '#000000 #ffffff'));
    await user.click(submit());
    await settle();
    expect(h.importImageTable).toHaveBeenCalledWith({ kind: 'colormap', name: 'Map', format: 'text', data: '#000000 #ffffff' });
  });

  it('refuses a file above the limit in the browser, before anything is sent', async () => {
    const user = userEvent.setup();
    const h = harness();
    await openForm(h);
    await user.type(screen.getByLabelText(/^Name/), 'Big');
    await user.upload(screen.getByLabelText(/^File\b/), new File([new Uint8Array(70_000)], 'big.txt', { type: 'text/plain' }));
    expect(screen.getAllByText('This file is 68 KiB; the most accepted is 64 KiB. Nothing was sent.').length).toBeGreaterThan(0);
    expect(submit()).toBeDisabled();
    expect(h.importImageTable).not.toHaveBeenCalled();
    // A file inside the limit clears the message.
    await user.upload(screen.getByLabelText(/^File\b/), file('ok.txt', DEFINITION));
    expect(screen.queryByText(/Nothing was sent/)).toBeNull();
    expect(submit()).toBeEnabled();
  });

  it('shows what the server says when it refuses the file, with its detail', async () => {
    const user = userEvent.setup();
    const h = harness({
      importTable: () =>
        Promise.reject(
          new ApiClientError({
            kind: 'api',
            code: 'image.invalid_table',
            message: 'm',
            status: 400,
            requestId: 'req-9',
            fields: [{ field: 'data', code: 'image.invalid_table', message: 'line 2: a stop needs a colour' }],
          }),
        ),
    });
    await openForm(h);
    await user.type(screen.getByLabelText(/^Name/), 'Bad');
    await user.upload(screen.getByLabelText(/^File\b/), file('bad.txt', 'stop 1'));
    await user.click(submit());
    await settle();
    expect(screen.getByText('The table was not imported.')).toBeInTheDocument();
    expect(screen.getByText('The table could not be read.')).toBeInTheDocument();
    expect(screen.getByText('Detail: line 2: a stop needs a colour')).toBeInTheDocument();
    // Nothing is lost: the form keeps its values and can be sent again.
    expect(screen.getByLabelText(/^Name/)).toHaveValue('Bad');
    expect(submit()).toBeEnabled();
  });

  it('says that a name is taken, and keeps Submit disabled while the request is in flight', async () => {
    const user = userEvent.setup();
    let fail: (error: unknown) => void = () => undefined;
    const h = harness({
      importTable: () =>
        new Promise((_resolve, reject) => {
          fail = reject;
        }),
    });
    await openForm(h);
    await user.type(screen.getByLabelText(/^Name/), 'Dup');
    await user.upload(screen.getByLabelText(/^File\b/), file('d.txt', DEFINITION));
    await user.click(submit());
    await settle();
    expect(screen.getByRole('button', { name: 'Importing…' })).toBeDisabled();
    fail(new ApiClientError({ kind: 'api', code: 'image.table_exists', message: 'm', status: 409 }));
    await settle();
    expect(screen.getByText('A table with this name already exists. Choose another name.')).toBeInTheDocument();
    expect(submit()).toBeEnabled();
    expect(h.importImageTable).toHaveBeenCalledTimes(1);
  });

  it('has no automated accessibility violation with a gradient step and the open panel', async () => {
    const user = userEvent.setup();
    const h = harness();
    const { container } = await open(h);
    await addStep(user, 'Gradient');
    await user.click(screen.getByRole('button', { name: 'Show tables' }));
    await settle();
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      expect(await accessibilityViolations(container), theme).toEqual([]);
    }
    delete document.documentElement.dataset.theme;
  });
});
