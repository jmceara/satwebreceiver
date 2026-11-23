// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { ConfigSaved, ProductFacets } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { PublicGalleryPanel, publicGalleryOf, type PublicGalleryApi } from './PublicGalleryPanel';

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

function renderPanel(api: PublicGalleryApi, onSaved = vi.fn(), onConflict = vi.fn()) {
  const result = render(
    <TestProviders language="en">
      <PublicGalleryPanel api={api} settings={{ images: IMAGES }} revision="r1" onSaved={onSaved} onConflict={onConflict} />
    </TestProviders>,
  );
  return { ...result, onSaved, onConflict };
}

function fakeApi(save: PublicGalleryApi['saveConfigSection'] = vi.fn(() => Promise.resolve(SAVED))) {
  return {
    saveConfigSection: save,
    getProductFacets: vi.fn(() => Promise.resolve(FACETS)),
  } satisfies PublicGalleryApi;
}

describe('the public gallery panel', () => {
  it('offers the colour products and the received channels, and saves only the public gallery of the images section', async () => {
    const api = fakeApi();
    const { onSaved, container } = renderPanel(api);
    expect(screen.getByRole('heading', { name: 'Public gallery' })).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'False colour (FC)' })).not.toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'Infrared 13, enhanced (rule off)' })).toBeInTheDocument();
    expect(await screen.findByRole('checkbox', { name: 'Channel 13' })).toBeInTheDocument();
    // A selector saved earlier that is no longer offered stays listed, checked, so it can be removed.
    expect(screen.getByRole('checkbox', { name: 'Rainfall rate' })).toBeChecked();
    expect(screen.getByText(`${window.location.origin}/public`)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('switch', { name: 'Publish the public gallery' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'False colour (FC)' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Rainfall rate' }));
    fireEvent.change(screen.getByRole('textbox', { name: 'Page title' }), { target: { value: '  Sky  ' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Days of images shown' }), { target: { value: '3' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save the public gallery' }));

    await waitFor(() => {
      expect(onSaved).toHaveBeenCalled();
    });
    const expected = {
      ...IMAGES,
      publicGallery: { enabled: true, title: 'Sky', products: ['false-colour-fc'].map((id) => `rule:${id}`), maxAgeDays: 3, showStationLocation: false },
    };
    expect(api.saveConfigSection).toHaveBeenCalledWith('images', expected, 'r1');
    expect(onSaved).toHaveBeenCalledWith(SAVED, expected);
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('refuses a number of days outside 1 to 365 before saving', () => {
    const api = fakeApi();
    renderPanel(api);
    fireEvent.change(screen.getByRole('textbox', { name: 'Days of images shown' }), { target: { value: '400' } });
    expect(screen.getByText('Use a whole number from 1 to 365.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save the public gallery' })).toBeDisabled();
  });

  it('warns when the gallery is on with nothing chosen, and reports a conflict to the page', async () => {
    const conflict = new ApiClientError({ kind: 'api', code: 'config.revision_conflict', message: 'Changed', status: 412, errorClass: 'conflict' });
    const api = fakeApi(vi.fn(() => Promise.reject(conflict)));
    const { onConflict } = renderPanel(api);
    fireEvent.click(screen.getByRole('switch', { name: 'Publish the public gallery' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Rainfall rate' }));
    expect(screen.getByText('The gallery is on but no product is chosen: visitors see an empty page.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Save the public gallery' }));
    await waitFor(() => {
      expect(onConflict).toHaveBeenCalled();
    });
  });

  it('reads the setting with defaults for what is missing', () => {
    expect(publicGalleryOf({})).toEqual({ enabled: false, title: '', products: [], maxAgeDays: 7, showStationLocation: false });
    expect(publicGalleryOf({ publicGallery: { enabled: true, products: ['rule:a', 3] } }).products).toEqual(['rule:a']);
  });
});
