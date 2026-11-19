// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import type { OperationInfo } from '../../api/enhancement';
import type { FieldProblem } from '../../api/types';
import type { Language } from '../../i18n/language';
import { CATALOGS } from '../../i18n/catalog';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { chainBody, newStep, sortProblems } from './chain';
import { ChainEditor } from './ChainEditor';
import { useNames } from './useNames';

/** The descriptor the server lists for the `overlay` operation (version 1), as `GET /api/v1/image-operations` gives it. */
const OVERLAY: OperationInfo = {
  id: 'overlay',
  version: 1,
  bitDepth: 'preserved',
  channels: 'gray',
  parameters: [
    { name: 'borders', type: 'boolean', default: true, unit: '' },
    { name: 'states', type: 'boolean', default: false, unit: '' },
    { name: 'grid', type: 'boolean', default: false, unit: '' },
    { name: 'gridStep', type: 'integer', min: 1, max: 30, default: 10, scale: 1, unit: '°' },
    { name: 'colour', type: 'choice', options: ['white', 'black', 'gray'], default: 'white', unit: '' },
    { name: 'width', type: 'integer', min: 3, max: 100, default: 15, scale: 10, unit: 'px' },
    { name: 'opacity', type: 'integer', min: 0, max: 10_000, default: 10_000, scale: 100, unit: '%' },
  ],
};

const NAVIGATION_MESSAGE =
  'This step needs the navigation of the image: the image has none, or an earlier step moved its pixels (crop, rotate or flip).';

function Editor({ problems = [] }: { readonly problems?: readonly FieldProblem[] }) {
  const names = useNames();
  return (
    <ChainEditor
      operations={[OVERLAY]}
      maxSteps={16}
      steps={[newStep(1, OVERLAY)]}
      onChange={() => undefined}
      nextKey={() => 2}
      serverProblems={sortProblems(problems)}
      names={names}
      catalog={{ status: 'success', data: null }}
    />
  );
}

const show = (language?: Language, problems: readonly FieldProblem[] = []) =>
  render(
    <TestProviders language={language}>
      <Editor problems={problems} />
    </TestProviders>,
  );

describe('the overlay step in the chain editor', () => {
  it('starts with the borders only, in white, with the defaults the server gives', () => {
    expect(chainBody([newStep(1, OVERLAY)], [OVERLAY])).toEqual([
      {
        id: 'overlay',
        version: 1,
        parameters: { borders: true, states: false, grid: false, gridStep: 10, colour: 'white', width: 15, opacity: 10_000 },
      },
    ]);
  });

  it('shows the name, what it needs and every parameter by its translated label, in English', () => {
    show();
    const step = screen.getByRole('listitem');
    expect(within(step).getByText('Map overlay')).toBeInTheDocument();
    expect(within(step).getByText(/Burns the map lines/)).toHaveTextContent(/must come before any crop, rotate or flip/);
    expect(within(step).getByText(/Burns the map lines/)).toHaveTextContent(/pixels of the full-size image/);
    expect(within(step).getByText(/Burns the map lines/)).toHaveTextContent(/not a measurement/);
    for (const label of [
      'Borders and coastlines',
      'States and provinces',
      'Graticule',
      'Graticule spacing (°)',
      'Line colour',
      'Line width (full-size image) (px)',
      'Opacity (%)',
    ]) {
      expect(within(step).getByText(label)).toBeInTheDocument();
    }
    // The colour is chosen by its translated name.
    const colour = within(step).getByRole('combobox', { name: /Line colour/ });
    expect([...colour.querySelectorAll('option')].map((option) => option.textContent)).toEqual(['White', 'Black', 'Gray']);
  });

  it('is in Brazilian Portuguese', () => {
    show('pt-BR');
    const step = screen.getByRole('listitem');
    expect(within(step).getByText('Sobreposição de mapa')).toBeInTheDocument();
    expect(within(step).getByText(/Grava as linhas do mapa/)).toHaveTextContent(/antes de qualquer corte, rotação ou espelhamento/);
    for (const label of [
      'Fronteiras e costas',
      'Estados e províncias',
      'Grade de coordenadas',
      'Espaçamento da grade (°)',
      'Cor das linhas',
      'Largura das linhas (imagem em tamanho original) (px)',
      'Opacidade (%)',
    ]) {
      expect(within(step).getByText(label)).toBeInTheDocument();
    }
    const colour = within(step).getByRole('combobox', { name: /Cor das linhas/ });
    expect([...colour.querySelectorAll('option')].map((option) => option.textContent)).toEqual(['Branco', 'Preto', 'Cinza']);
  });

  it('shows the answer of the server for an image with no navigation, in the language of the interface', () => {
    const problem = { field: 'chain[0]', code: 'image.invalid_chain', message: NAVIGATION_MESSAGE };
    const english = show(undefined, [problem]);
    expect(screen.getByText(NAVIGATION_MESSAGE)).toBeInTheDocument();
    english.unmount();
    show('pt-BR', [problem]);
    expect(
      screen.getByText(
        'Este passo precisa da navegação da imagem: a imagem não tem, ou um passo anterior moveu seus pixels (corte, rotação ou espelhamento).',
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText(NAVIGATION_MESSAGE)).toBeNull();
  });

  it('has no accessibility violation', async () => {
    const { container } = show();
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('has a text in both catalogs for everything the editor shows', () => {
    const keys = [
      'name',
      'description',
      ...OVERLAY.parameters.map((parameter) => `parameters.${parameter.name}`),
      'choices.colour.white',
      'choices.colour.black',
      'choices.colour.gray',
    ].map((key) => `imageEnhancement.operations.overlay.${key}`);
    for (const language of ['en', 'pt-BR'] as const) {
      for (const key of [...keys, 'imageEnhancement.serverProblems.needsNavigation']) {
        expect(CATALOGS[language].has(key), `${language} ${key}`).toBe(true);
      }
    }
  });
});
