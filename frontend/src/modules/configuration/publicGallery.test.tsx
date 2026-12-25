// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { ConfigField, ConfigSaved, ProductFacets } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { PublicGalleryPanel, publicGalleryOf, type PublicGalleryApi } from './PublicGalleryPanel';
import { SectionForm, type FieldPanels, type SectionApi } from './SectionForm';

const SAVED: ConfigSaved = { revision: 'r2', changedSections: ['images'], restartPending: [], warnings: [] };

const facet = (values: readonly string[]) => ({ values: values.map((value) => ({ value, count: 1 })), truncated: false });

const FACETS: ProductFacets = {
  satellite: facet(['goes-19']),
  channel: facet(['13', '2']),
  region: facet(['Full Disk']),
  type: facet(['image-abi']),
  format: facet(['png']),
  status: facet(['complete']),
  rule: facet(['false-colour-fc']),
  earliest: null,
  latest: null,
};

const IMAGES = {
  thumbnailSize: 256,
  enhancementRules: {
    'false-colour-fc': { name: 'False colour (FC)', enabled: true },
    'ir-13': { name: 'Infrared 13, enhanced', enabled: false },
  },
  publicGallery: { enabled: false, title: '', products: ['title:Rainfall rate'], maxAgeDays: 7, showStationLocation: false },
};

function field(key: string, kind: ConfigField['kind'], extra: Partial<ConfigField> = {}): ConfigField {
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
    ...extra,
  };
}

const FIELDS: ConfigField[] = [
  field('images.thumbnailSize', { type: 'integer' }, { default: 256 }),
  field('images.enhancementRules', { type: 'enhancementRules' }, { default: {} }),
  field('images.publicGallery', { type: 'publicGallery' }, { default: {} }),
];

const panelApi: PublicGalleryApi = { getProductFacets: vi.fn(() => Promise.resolve(FACETS)) };

function renderForm(options: { images?: Record<string, unknown>; save?: SectionApi['saveConfigSection']; shown?: (key: string) => boolean; withPanel?: boolean } = {}) {
  const images = options.images ?? IMAGES;
  const saveConfigSection = options.save ?? vi.fn(() => Promise.resolve(SAVED));
  const api = {
    validateConfigSection: vi.fn(() => Promise.resolve({ valid: true, issues: [] })),
    saveConfigSection,
  } as unknown as SectionApi;
  const onSaved = vi.fn();
  const onConflict = vi.fn();
  const panels: FieldPanels = {
    'images.publicGallery': ({ value, onChange, error, details }) => (
      <PublicGalleryPanel api={panelApi} settings={{ images }} value={value} onChange={onChange} error={error} details={details} />
    ),
  };
  const result = render(
    <TestProviders language="en">
      <SectionForm
        section="images"
        fields={FIELDS}
        settings={{ images }}
        revision="r1"
        api={api}
        onSaved={onSaved}
        onConflict={onConflict}
        shown={options.shown}
        panels={options.withPanel === false ? undefined : panels}
      />
    </TestProviders>,
  );
  return { ...result, api, saveConfigSection, onSaved, onConflict };
}

const settle = () =>
  act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });

const saveButton = () => screen.getByRole('button', { name: 'Save' });

describe('the public gallery inside the Images form', () => {
  it('saves the gallery with the page Save, in one images save, and has no button of its own', async () => {
    const { saveConfigSection, onSaved, container } = renderForm();
    expect(screen.getByRole('heading', { name: 'Public gallery' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save the public gallery' })).not.toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'False colour (FC)' })).not.toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'Infrared 13, enhanced (rule off)' })).toBeInTheDocument();
    expect(await screen.findByRole('checkbox', { name: 'Channel 13' })).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'Rainfall rate' })).toBeChecked();
    expect(screen.getByText(`${window.location.origin}/public`)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('switch', { name: 'Publish the public gallery' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'False colour (FC)' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Rainfall rate' }));
    fireEvent.change(screen.getByRole('textbox', { name: 'Page title' }), { target: { value: '  Sky  ' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Days of images shown' }), { target: { value: '3' } });
    expect(await accessibilityViolations(container)).toEqual([]);
    fireEvent.click(saveButton());
    await settle();
    await waitFor(() => {
      expect(onSaved).toHaveBeenCalled();
    });
    expect(saveConfigSection).toHaveBeenCalledTimes(1);
    expect(saveConfigSection).toHaveBeenCalledWith(
      'images',
      expect.objectContaining({
        thumbnailSize: 256,
        publicGallery: { enabled: true, title: 'Sky', products: ['rule:false-colour-fc'], maxAgeDays: 3, showStationLocation: false },
      }),
      'r1',
    );
  });

  it('says how many settings are not saved, and that none is after the change is undone', async () => {
    renderForm();
    expect(screen.getByText('No unsaved changes')).toBeInTheDocument();
    const enabled = screen.getByRole('switch', { name: 'Publish the public gallery' });
    fireEvent.click(enabled);
    expect(await screen.findByText('1 unsaved change')).toBeInTheDocument();
    fireEvent.click(enabled);
    expect(await screen.findByText('No unsaved changes')).toBeInTheDocument();
  });

  it('reports a conflict to the page with the one conflict path', async () => {
    const conflict = new ApiClientError({ kind: 'api', code: 'config.revision_conflict', message: 'Changed', status: 412, errorClass: 'conflict' });
    const { onConflict } = renderForm({ save: vi.fn(() => Promise.reject(conflict)) });
    fireEvent.click(screen.getByRole('switch', { name: 'Publish the public gallery' }));
    fireEvent.click(saveButton());
    await settle();
    await waitFor(() => {
      expect(onConflict).toHaveBeenCalled();
    });
  });

  it('shows a days problem at the field and blocks the page Save', async () => {
    const { saveConfigSection } = renderForm();
    fireEvent.change(screen.getByRole('textbox', { name: 'Days of images shown' }), { target: { value: '400' } });
    expect(screen.getByText('Use a whole number from 1 to 365.')).toBeInTheDocument();
    fireEvent.click(saveButton());
    await settle();
    expect(saveConfigSection).not.toHaveBeenCalled();
    expect(screen.getByText('Use a whole number from 1 to 365.')).toBeInTheDocument();
  });

  it('puts a problem of the products beside the products, not on the days (task 447)', async () => {
    const refused = new ApiClientError({
      kind: 'api',
      code: 'config.invalid',
      message: 'Refused.',
      status: 422,
      errorClass: 'invalid_input',
      fields: [{ field: 'images.publicGallery.products', code: 'test.problem', message: 'The list has more than 128 entries.' }],
    });
    renderForm({ save: vi.fn(() => Promise.reject(refused)) });
    await settle();
    fireEvent.click(saveButton());
    await settle();
    const days = screen.getByRole('textbox', { name: /Days of images shown/ });
    expect(days).toBeValid();
    const marked = document.querySelectorAll('.field.has-error');
    expect(marked).toHaveLength(1);
    expect(marked[0]).toHaveTextContent('Products shown');
    expect(marked[0]?.querySelector('.field-error')).toHaveTextContent('128');
    expect(document.querySelector('.toast.error')).toHaveTextContent(/^Not saved\. .*128/);
  });

  it('warns when the gallery is on with nothing chosen', () => {
    renderForm();
    fireEvent.click(screen.getByRole('switch', { name: 'Publish the public gallery' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Rainfall rate' }));
    expect(screen.getByText('The gallery is on but no product is chosen: visitors see an empty page.')).toBeInTheDocument();
  });

  it('keeps the stored gallery as it is when the panel is not shown', async () => {
    const { saveConfigSection } = renderForm({ withPanel: false });
    expect(screen.queryByRole('heading', { name: 'Public gallery' })).not.toBeInTheDocument();
    fireEvent.change(screen.getByRole('textbox', { name: 'Thumbnail size' }), { target: { value: '128' } });
    fireEvent.click(saveButton());
    await settle();
    await waitFor(() => {
      expect(saveConfigSection).toHaveBeenCalled();
    });
    const sent = (saveConfigSection as ReturnType<typeof vi.fn>).mock.calls[0]?.[1] as Record<string, unknown>;
    expect(sent['publicGallery']).toEqual(IMAGES.publicGallery);
  });
});

describe('select all in each group of the public gallery', () => {
  const group = (name: string) => screen.getByRole('group', { name });

  it('selects and clears one group only, and the label and the disabled state follow', async () => {
    renderForm();
    await screen.findByRole('checkbox', { name: 'Channel 13' });
    const channels = group('Received channels');
    const rules = group('Colour products');
    const others = group('Other products');

    fireEvent.click(within(channels).getByRole('button', { name: 'Select all of Received channels' }));
    expect(within(channels).getByRole('checkbox', { name: 'Channel 13' })).toBeChecked();
    expect(within(channels).getByRole('checkbox', { name: 'Channel 2' })).toBeChecked();
    expect(within(rules).getByRole('checkbox', { name: 'False colour (FC)' })).not.toBeChecked();
    expect(within(channels).getByRole('button', { name: 'Unselect all of Received channels' })).toHaveTextContent('Unselect all');

    // The unlisted selector kept from the saved gallery survives "Select all" of another group.
    fireEvent.click(within(rules).getByRole('button', { name: 'Select all of Colour products' }));
    expect(within(rules).getByRole('checkbox', { name: 'False colour (FC)' })).toBeChecked();
    expect(within(rules).getByRole('checkbox', { name: 'Infrared 13, enhanced (rule off)' })).toBeChecked();
    expect(within(others).getByRole('checkbox', { name: 'Rainfall rate' })).toBeChecked();

    fireEvent.click(within(channels).getByRole('button', { name: 'Unselect all of Received channels' }));
    expect(within(channels).getByRole('checkbox', { name: 'Channel 13' })).not.toBeChecked();
    expect(within(rules).getByRole('checkbox', { name: 'False colour (FC)' })).toBeChecked();
    expect(within(channels).getByRole('button', { name: 'Select all of Received channels' })).toHaveTextContent('Select all');

    fireEvent.click(within(others).getByRole('button', { name: 'Unselect all of Other products' }));
    expect(screen.queryByRole('checkbox', { name: 'Rainfall rate' })).not.toBeInTheDocument();
  });

  it('is disabled for a group with nothing to choose', async () => {
    const empty: PublicGalleryApi = { getProductFacets: vi.fn(() => Promise.resolve({ ...FACETS, channel: facet([]) })) };
    render(
      <TestProviders language="en">
        <PublicGalleryPanel api={empty} settings={{ images: IMAGES }} value={IMAGES.publicGallery} onChange={vi.fn()} />
      </TestProviders>,
    );
    await settle();
    expect(within(group('Received channels')).getByRole('button', { name: 'Select all of Received channels' })).toBeDisabled();
  });
});

describe('the animations group of the public gallery (task 392)', () => {
  const group = (name: string) => screen.getByRole('group', { name });
  const WITH_ANIMATION = {
    ...IMAGES,
    enhancementRules: {
      ...IMAGES.enhancementRules,
      'false-colour-fc': { name: 'False colour (FC)', enabled: true, animationFrames: 12, animationFrameMs: 400 },
    },
    publicGallery: { ...IMAGES.publicGallery, products: [] },
  };

  it('offers one animation for each rule that makes them, with its own Select all, and saves the selector', async () => {
    const { saveConfigSection } = renderForm({ images: WITH_ANIMATION });
    await screen.findByRole('checkbox', { name: 'Channel 13' });
    const animations = group('Animations');
    expect(within(animations).getAllByRole('checkbox').map((box) => box.getAttribute('aria-label') ?? box.closest('label')?.textContent)).toEqual([
      'False colour (FC) (animation)',
    ]);
    fireEvent.click(within(animations).getByRole('button', { name: 'Select all of Animations' }));
    expect(within(animations).getByRole('checkbox', { name: 'False colour (FC) (animation)' })).toBeChecked();
    expect(within(group('Colour products')).getByRole('checkbox', { name: 'False colour (FC)' })).not.toBeChecked();
    fireEvent.click(saveButton());
    await waitFor(() => {
      expect(saveConfigSection).toHaveBeenCalled();
    });
    const sent = (saveConfigSection as ReturnType<typeof vi.fn>).mock.calls[0]?.[1] as Record<string, unknown>;
    expect(sent['publicGallery']).toEqual({ ...WITH_ANIMATION.publicGallery, products: ['animation:false-colour-fc'] });
  });

  it('says how to get an animation when no rule makes one, and keeps a selector already saved', async () => {
    renderForm();
    await screen.findByRole('checkbox', { name: 'Channel 13' });
    expect(within(group('Animations')).getByText(/No rule makes animations/)).toBeInTheDocument();
    expect(within(group('Animations')).getByRole('button', { name: 'Select all of Animations' })).toBeDisabled();
    renderForm({ images: { ...IMAGES, publicGallery: { ...IMAGES.publicGallery, products: ['animation:old-rule'] } } });
    expect(await screen.findAllByRole('checkbox', { name: 'old-rule' })).not.toHaveLength(0);
  });
});

describe('the public gallery setting', () => {
  it('reads the setting with defaults for what is missing', () => {
    expect(publicGalleryOf({})).toEqual({ enabled: false, title: '', products: [], maxAgeDays: 7, showStationLocation: false });
    expect(publicGalleryOf({ publicGallery: { enabled: true, products: ['rule:a', 3] } }).products).toEqual(['rule:a']);
  });
});
