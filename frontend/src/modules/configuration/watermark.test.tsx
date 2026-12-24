// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { ConfigField, ConfigSaved } from '../../api/types';
import type { MarkingStatus, WatermarkApi, WatermarkPreview } from '../../api/watermark';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { SectionForm, type FieldPanels, type SectionApi } from './SectionForm';
import { WatermarkPanel } from './WatermarkPanel';
import { DEFAULT_WATERMARK, fromPercent, insertField, partOf, setIn, toPercent } from './watermarkModel';

const SAVED: ConfigSaved = { revision: 'r2', changedSections: ['images'], restartPending: [], warnings: [] };

const PREVIEW: WatermarkPreview = {
  width: 960,
  height: 960,
  mediaType: 'image/png',
  image: 'AAAA',
  bounds: { x: 600, y: 800, width: 300, height: 60 },
};

function field(key: string, kind: ConfigField['kind']): ConfigField {
  return {
    key,
    kind,
    default: null,
    minimum: null,
    maximum: null,
    maxLength: null,
    maxItems: null,
    unit: null,
    restartRequired: false,
    affectsReception: false,
    environment: null,
    descriptionKey: `config.${key}`,
    secret: false,
  };
}

const FIELDS = [field('images.thumbnailSize', { type: 'integer' }), field('images.watermark', { type: 'watermark' })];

const IMAGES = { thumbnailSize: 256, watermark: structuredClone(DEFAULT_WATERMARK) };

const MARKING: MarkingStatus = {
  scope: 'publicGallery',
  galleryEnabled: true,
  state: 'working',
  reason: null,
  ready: 12,
  outOfDate: 5,
  made: 12,
  failed: 0,
  unmarkable: 1,
  dropped: 0,
  cleaned: 0,
  markedBytes: 3 * 1048576,
  perMinute: 30,
  lastError: null,
};

type Api = { [K in keyof WatermarkApi]: ReturnType<typeof vi.fn> & WatermarkApi[K] };

function makeApi(overrides: Partial<WatermarkApi> = {}): Api {
  return {
    previewWatermark: vi.fn(() => Promise.resolve(PREVIEW)),
    uploadWatermarkLogo: vi.fn(() => Promise.resolve({ file: 'logo-0123456789abcdef.png', width: 40, height: 20 })),
    logoUrl: vi.fn((name: string) => `/api/v1/images/watermark/logo/${name}`),
    markingStatus: vi.fn(() => Promise.resolve(MARKING)),
    regenerateMarks: vi.fn(() => Promise.resolve(true)),
    cancelMarking: vi.fn(() => Promise.resolve(true)),
    ...overrides,
  } as unknown as Api;
}

function renderForm(options: { images?: Record<string, unknown>; api?: Api; save?: SectionApi['saveConfigSection'] } = {}) {
  const images = options.images ?? IMAGES;
  const api = options.api ?? makeApi();
  const saveConfigSection = (options.save ?? vi.fn(() => Promise.resolve(SAVED))) as unknown as ReturnType<typeof vi.fn>;
  const sectionApi = {
    validateConfigSection: vi.fn(() => Promise.resolve({ valid: true, issues: [] })),
    saveConfigSection,
  } as unknown as SectionApi;
  const panels: FieldPanels = {
    'images.watermark': ({ value, onChange, error }) => <WatermarkPanel api={api} value={value} onChange={onChange} error={error} />,
  };
  const result = render(
    <TestProviders language="en">
      <SectionForm
        section="images"
        fields={FIELDS}
        settings={{ images }}
        revision="r1"
        api={sectionApi}
        onSaved={vi.fn()}
        onConflict={vi.fn()}
        panels={panels}
      />
    </TestProviders>,
  );
  return { ...result, api, saveConfigSection };
}

const settle = () =>
  act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

/** What the page's Save sends for `images.watermark`. */
async function saved(saveConfigSection: ReturnType<typeof vi.fn>): Promise<Record<string, unknown>> {
  fireEvent.click(screen.getByRole('button', { name: 'Save' }));
  await settle();
  await waitFor(() => {
    expect(saveConfigSection).toHaveBeenCalledTimes(1);
  });
  const [, values] = saveConfigSection.mock.calls[0] as [string, { watermark: Record<string, unknown> }];
  return values.watermark;
}

const stageOf = (frame: HTMLElement): HTMLElement => frame.parentElement as HTMLElement;

beforeEach(() => {
  vi.useRealTimers();
});

describe('the model of the panel', () => {
  it('sets a nested value without touching the rest', () => {
    const base = { text: { size: 0, outline: { enabled: false } }, scope: 'off' };
    const next = setIn(base, ['text', 'outline', 'enabled'], true);
    expect(partOf(next, 'text', 'outline')).toEqual({ enabled: true });
    expect(next['scope']).toBe('off');
    expect(base.text.outline.enabled).toBe(false);
    expect(setIn({}, ['a', 'b'], 1)).toEqual({ a: { b: 1 } });
  });

  it('inserts a field where the caret is, over the selection, and tells where the caret goes', () => {
    expect(insertField('ab', 'time', 1, 1)).toEqual({ text: 'a{time}b', caret: 7 });
    expect(insertField('abc', 'station', 0, 3)).toEqual({ text: '{station}', caret: 9 });
    expect(insertField('abc', 'x', 99, 99).text).toBe('abc{x}');
  });

  it('reads and writes percentages', () => {
    expect(toPercent(0.32)).toBe('32');
    expect(toPercent(0.0125)).toBe('1.3');
    expect(fromPercent('32')).toBe(0.32);
    expect(fromPercent(' 7,5 ')).toBe(0.075);
    expect(fromPercent('abc')).toBeNull();
    expect(fromPercent('')).toBeNull();
  });
});

describe('the watermark panel inside the Images form', () => {
  it('is saved by the page Save, in one images save, with each control writing its own value', async () => {
    const { saveConfigSection, container } = renderForm();
    expect(screen.getByRole('heading', { name: 'Watermark' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /save the watermark/i })).not.toBeInTheDocument();
    expect(screen.getByRole('radio', { name: /Nowhere/ })).toBeChecked();

    fireEvent.click(screen.getByRole('radio', { name: /Public gallery only/ }));
    fireEvent.change(screen.getByRole('textbox', { name: 'Text of the mark' }), { target: { value: 'My station' } });
    fireEvent.click(screen.getByRole('button', { name: 'UTC time' }));
    fireEvent.change(screen.getByRole('combobox', { name: 'Font' }), { target: { value: 'jetbrainsMono' } });
    fireEvent.change(screen.getByRole('combobox', { name: 'Alignment of the lines' }), { target: { value: 'left' } });
    fireEvent.click(screen.getByRole('switch', { name: 'Bold' }));
    fireEvent.click(screen.getByRole('switch', { name: 'Fill the rectangle' }));
    fireEvent.change(screen.getByRole('textbox', { name: 'Letter size (% of the image height)' }), { target: { value: '5' } });
    fireEvent.change(screen.getAllByRole('textbox', { name: 'Colour' })[0] as HTMLElement, { target: { value: '#ff8800' } });
    fireEvent.change(screen.getAllByRole('slider', { name: 'Opacity' })[0] as HTMLElement, { target: { value: '55' } });
    fireEvent.click(screen.getByRole('switch', { name: 'Draw an outline' }));
    fireEvent.change(screen.getByRole('textbox', { name: 'Outline colour' }), { target: { value: '#112233' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Offset downwards' }), { target: { value: '12' } });
    expect(await accessibilityViolations(container)).toEqual([]);

    const watermark = await saved(saveConfigSection);
    expect(watermark).toMatchObject({
      scope: 'publicGallery',
      mode: 'text',
      text: {
        font: 'jetbrainsMono',
        align: 'left',
        bold: false,
        size: 0.05,
        colour: '#ff8800',
        opacity: 0.55,
        outline: { enabled: true, colour: '#112233', width: 0.05 },
      },
      shadow: { offsetY: 0.12, offsetX: 0.05, enabled: true },
    });
    expect((watermark['text'] as { content: string }).content).toMatch(/^My station\{time\}$/);
  });

  it('shows the logo controls only for the modes that draw a logo and writes the mode', async () => {
    const { saveConfigSection } = renderForm();
    expect(screen.queryByText('Logo', { selector: 'legend' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('radio', { name: 'Text and logo' }));
    expect(screen.getByText('Logo', { selector: 'legend' })).toBeInTheDocument();
    expect(screen.getByRole('combobox', { name: 'Logo beside the text' })).toBeInTheDocument();
    expect(screen.getByText('This mark needs a logo: choose one.')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('combobox', { name: 'Logo beside the text' }), { target: { value: 'below' } });
    fireEvent.click(screen.getByRole('radio', { name: 'Logo only' }));
    expect(screen.queryByRole('textbox', { name: 'Text of the mark' })).not.toBeInTheDocument();
    expect(screen.queryByRole('combobox', { name: 'Logo beside the text' })).not.toBeInTheDocument();
    const watermark = await saved(saveConfigSection);
    expect(watermark['mode']).toBe('logo');
    // What the mode hides is kept as it was.
    expect(watermark['logo']).toMatchObject({ position: 'below' });
    expect((watermark['text'] as { content: string }).content).toBe('');
  });

  it('uploads a logo, writes its name and previews it; refuses a file that is too large or of another type', async () => {
    const { api, saveConfigSection, container } = renderForm({ images: { ...IMAGES, watermark: { ...IMAGES.watermark, mode: 'logo' } } });
    const input = container.querySelector<HTMLInputElement>('input[type="file"]');
    if (input === null) throw new Error('no file input');
    const big = new File([new Uint8Array(3 * 1024 * 1024)], 'big.png', { type: 'image/png' });
    fireEvent.change(input, { target: { files: [big] } });
    expect(await screen.findByText('The file is larger than 2 MiB.')).toBeInTheDocument();
    fireEvent.change(input, { target: { files: [new File(['<svg/>'], 'logo.svg', { type: 'image/svg+xml' })] } });
    expect(await screen.findByText('Choose a PNG, a JPEG or a WebP picture.')).toBeInTheDocument();
    expect(api.uploadWatermarkLogo).not.toHaveBeenCalled();

    fireEvent.change(input, { target: { files: [new File([new Uint8Array(10)], 'logo.png', { type: 'image/png' })] } });
    await waitFor(() => {
      expect(api.uploadWatermarkLogo).toHaveBeenCalledTimes(1);
    });
    expect(await screen.findByAltText('The logo stored on this station')).toHaveAttribute('src', '/api/v1/images/watermark/logo/logo-0123456789abcdef.png');
    const watermark = await saved(saveConfigSection);
    expect(watermark['logo']).toMatchObject({ file: 'logo-0123456789abcdef.png' });
  });

  it('takes a dropped file, shows the server message of a refusal, and removes the logo', async () => {
    const refuse = new ApiClientError({
      kind: 'api',
      code: 'image.watermark_logo_invalid',
      message: 'The logo cannot be decoded.',
      status: 400,
      errorClass: 'invalid_input',
      fields: [{ field: 'logo', code: 'image.watermark_logo_invalid', message: 'the logo cannot be decoded' }],
    });
    const api = makeApi({ uploadWatermarkLogo: vi.fn(() => Promise.reject(refuse)) as unknown as WatermarkApi['uploadWatermarkLogo'] });
    const { container } = renderForm({ api, images: { ...IMAGES, watermark: { ...IMAGES.watermark, mode: 'logo', logo: { ...IMAGES.watermark.logo, file: 'logo-0123456789abcdef.png' } } } });
    const zone = container.querySelector('.watermark-logo-drop');
    if (zone === null) throw new Error('no drop zone');
    fireEvent.drop(zone, { dataTransfer: { files: [new File([new Uint8Array(10)], 'logo.png', { type: 'image/png' })] } });
    expect(await screen.findByText('the logo cannot be decoded')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Remove the logo' }));
    expect(screen.queryByRole('button', { name: 'Remove the logo' })).not.toBeInTheDocument();
    expect(screen.getByText('This mark needs a logo: choose one.')).toBeInTheDocument();
  });

  it('says so when this station does not have the logo file of the settings', async () => {
    renderForm({ images: { ...IMAGES, watermark: { ...IMAGES.watermark, mode: 'logo', logo: { ...IMAGES.watermark.logo, file: 'logo-0123456789abcdef.png' } } } });
    const thumb = await screen.findByAltText('The logo stored on this station');
    fireEvent.error(thumb);
    expect(await screen.findByText(/does not have the logo file/)).toBeInTheDocument();
  });

  it('asks the station for the preview with the draft, the shape and the width, after a pause', async () => {
    const { api } = renderForm();
    await waitFor(() => {
      expect(api.previewWatermark).toHaveBeenCalledTimes(1);
    });
    const [draft, shape, width] = api.previewWatermark.mock.calls[0] as [Record<string, unknown>, string, number];
    expect(shape).toBe('1:1');
    expect(width).toBe(960);
    expect(draft).toMatchObject({ scope: 'off', mode: 'text' });
    expect(await screen.findByAltText(/synthetic sample image/)).toHaveAttribute('src', 'data:image/png;base64,AAAA');
    fireEvent.click(screen.getByRole('button', { name: '16:9' }));
    await waitFor(() => {
      expect(api.previewWatermark).toHaveBeenCalledTimes(2);
    });
    expect(api.previewWatermark.mock.calls[1]?.[1]).toBe('16:9');
    // One request for a burst of edits.
    const area = screen.getByRole('textbox', { name: 'Text of the mark' });
    for (const text of ['a', 'ab', 'abc']) fireEvent.change(area, { target: { value: text } });
    await waitFor(() => {
      expect(api.previewWatermark).toHaveBeenCalledTimes(3);
    });
    await settle();
    expect(api.previewWatermark).toHaveBeenCalledTimes(3);
    expect((api.previewWatermark.mock.calls[2]?.[0] as { text: { content: string } }).text.content).toBe('abc');
  });

  it('draws a stand-in text for the preview while the text is not written, and stores nothing of it', async () => {
    const { api, saveConfigSection } = renderForm({ images: { ...IMAGES, watermark: { ...IMAGES.watermark, text: { ...IMAGES.watermark.text, content: '' } } } });
    await waitFor(() => {
      expect(api.previewWatermark).toHaveBeenCalledTimes(1);
    });
    expect((api.previewWatermark.mock.calls[0]?.[0] as { text: { content: string } }).text.content).toBe('Sample text');
    expect(screen.getByRole('textbox', { name: 'Text of the mark' })).toHaveValue('');
    expect(((await saved(saveConfigSection))['text'] as { content: string }).content).toBe('');
  });

  it('shows the field messages the station gives for a draft it cannot draw', async () => {
    const refuse = new ApiClientError({
      kind: 'api',
      code: 'config.validation_failed',
      message: 'The configuration is not valid.',
      status: 400,
      errorClass: 'invalid_input',
      fields: [{ field: 'images.watermark.text.content', code: 'config.required', message: 'Required' }],
    });
    const api = makeApi({ previewWatermark: vi.fn(() => Promise.reject(refuse)) as unknown as WatermarkApi['previewWatermark'] });
    renderForm({ api });
    const alert = await screen.findByText('The preview cannot be drawn yet');
    expect(within(alert.closest('.alert') as HTMLElement).getByText(/text\.content/)).toBeInTheDocument();
    expect(screen.getByText('The preview appears here when the station has drawn it.')).toBeInTheDocument();
  });

  it('puts the problem the station finds on saving on the panel', async () => {
    const refuse = new ApiClientError({
      kind: 'api',
      code: 'config.validation_failed',
      message: 'The configuration is not valid.',
      status: 400,
      errorClass: 'invalid_input',
      fields: [{ field: 'images.watermark.text.colour', code: 'config.invalid_format', message: 'Bad colour' }],
    });
    const { saveConfigSection } = renderForm({ save: vi.fn(() => Promise.reject(refuse)) });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await settle();
    await waitFor(() => {
      expect(saveConfigSection).toHaveBeenCalled();
    });
    const panel = screen.getByRole('heading', { name: 'Watermark' }).closest('section') as HTMLElement;
    expect(await within(panel).findByRole('alert')).toBeInTheDocument();
  });

  it('keeps what the panel does not show: an unknown member of the object is saved as it was', async () => {
    const { saveConfigSection } = renderForm({ images: { ...IMAGES, watermark: { ...IMAGES.watermark, scope: 'all', future: 1 } } });
    const watermark = await saved(saveConfigSection);
    expect(watermark).toMatchObject({ scope: 'all', future: 1 });
  });

  it('shows a half-typed number as typed and writes only a valid one', async () => {
    const { saveConfigSection } = renderForm();
    const width = screen.getByRole('textbox', { name: 'Width (%)' });
    fireEvent.change(width, { target: { value: '4' } });
    expect(width).toHaveValue('4');
    fireEvent.change(width, { target: { value: '4x' } });
    expect(width).toHaveValue('4x');
    expect(width).toHaveAttribute('aria-invalid', 'true');
    // The rectangle stays inside the image: from 66 % at the left, 34 % is the most.
    fireEvent.change(width, { target: { value: '45' } });
    expect(screen.getByRole('textbox', { name: 'Width (%)' })).toHaveValue('34');
    fireEvent.change(width, { target: { value: '30' } });
    const watermark = await saved(saveConfigSection);
    expect(watermark['placement']).toMatchObject({ width: 0.3 });
  });
});

describe('the editor controls of the panel', () => {
  it('keep the numeric fields, the nine places and the stage in step', async () => {
    const { saveConfigSection } = renderForm();
    fireEvent.change(screen.getByRole('textbox', { name: 'From the left (%)' }), { target: { value: '10' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'From the top (%)' }), { target: { value: '20' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Width (%)' }), { target: { value: '30' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Height (%)' }), { target: { value: '15' } });
    const frame = screen.getByRole('group', { name: 'Area of the mark' });
    expect(stageOf(frame).style.getPropertyValue('--wm-x')).toBe('10%');
    fireEvent.keyDown(frame, { key: 'ArrowRight' });
    expect(screen.getByRole('textbox', { name: 'From the left (%)' })).toHaveValue('10.5');
    // The nine places put it against the margin and set where the mark sits in it.
    fireEvent.click(screen.getByRole('button', { name: 'Top left' }));
    expect(screen.getByRole('textbox', { name: 'From the left (%)' })).toHaveValue('1');
    expect(screen.getByRole('textbox', { name: 'From the top (%)' })).toHaveValue('1');
    fireEvent.click(screen.getByRole('button', { name: 'Centre' }));
    expect(screen.getByRole('textbox', { name: 'From the left (%)' })).toHaveValue('35');
    const watermark = await saved(saveConfigSection);
    expect(watermark['placement']).toMatchObject({ x: 0.35, y: 0.425, width: 0.3, height: 0.15, anchor: 'center' });
  });

  it('go back to the default place and take the repetition and the margin', async () => {
    const { saveConfigSection } = renderForm();
    fireEvent.click(screen.getByRole('button', { name: 'Centre' }));
    fireEvent.click(screen.getByRole('button', { name: 'Back to the default place' }));
    fireEvent.click(screen.getByRole('switch', { name: 'Repeat the mark over the whole image' }));
    fireEvent.change(screen.getByRole('textbox', { name: 'Gap between marks (% of the shorter side)' }), { target: { value: '20' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Safe margin (% of the shorter side)' }), { target: { value: '3' } });
    const watermark = await saved(saveConfigSection);
    expect(watermark['placement']).toMatchObject({ x: 0.66, y: 0.91, width: 0.32, height: 0.07, anchor: 'bottomRight', margin: 0.03 });
    expect(watermark['repeat']).toEqual({ enabled: true, gap: 0.2 });
  });

  it('change the shape of the sample without changing the stored place', async () => {
    const { saveConfigSection } = renderForm();
    const frame = screen.getByRole('group', { name: 'Area of the mark' });
    const before = stageOf(frame).style.getPropertyValue('--wm-x');
    fireEvent.click(screen.getByRole('button', { name: '4:3' }));
    fireEvent.click(screen.getByRole('button', { name: '16:9' }));
    expect(stageOf(frame).style.getPropertyValue('--wm-x')).toBe(before);
    expect((await saved(saveConfigSection))['placement']).toMatchObject({ x: 0.66, y: 0.91 });
  });
});

describe('the marked copies of the public gallery (task 397)', () => {
  it('shows what is ready and out of date, and asks to regenerate and to cancel', async () => {
    const { api } = renderForm();
    await settle();
    const progress = await screen.findByRole('group', { name: 'Marked copies of the public gallery' });
    expect(within(progress).getByText('Making the marked copies, newest first.')).toBeTruthy();
    expect(within(progress).getByText('12 products have their marked copy.')).toBeTruthy();
    expect(within(progress).getByText(/^5 out of date/)).toBeTruthy();
    expect(within(progress).getByText(/^1 cannot be marked/)).toBeTruthy();
    fireEvent.click(within(progress).getByRole('button', { name: 'Regenerate now' }));
    await waitFor(() => {
      expect(api.regenerateMarks).toHaveBeenCalledTimes(1);
    });
    fireEvent.click(within(progress).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => {
      expect(api.cancelMarking).toHaveBeenCalledTimes(1);
    });
  });

  it('warns before a save makes the public gallery wait for the marked copies', async () => {
    const api = makeApi({
      markingStatus: vi.fn(() => Promise.resolve({ ...MARKING, scope: 'off', state: 'off' as const })),
    });
    renderForm({ api });
    await settle();
    expect(screen.queryByText(/Saving this makes the public gallery show a product only after/)).toBeNull();
    fireEvent.click(screen.getByRole('radio', { name: /Public gallery only/ }));
    await settle();
    expect(screen.getByText(/Saving this makes the public gallery show a product only after/)).toBeTruthy();
  });

  it('cannot regenerate while nothing is asked for', async () => {
    const api = makeApi({
      markingStatus: vi.fn(() => Promise.resolve({ ...MARKING, scope: 'off', state: 'off' as const })),
    });
    renderForm({ api });
    await settle();
    const button = await screen.findByRole('button', { name: 'Regenerate now' });
    expect((button as HTMLButtonElement).disabled).toBe(true);
  });
});
