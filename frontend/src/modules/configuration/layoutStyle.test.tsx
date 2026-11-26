// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';

import { LAYOUT_STYLE_KEY } from '../../shared/layoutStyle';
import { installMatchMedia } from '../../test/matchMedia';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { LayoutStylePicker } from './LayoutStylePicker';

beforeEach(() => {
  window.localStorage.clear();
  installMatchMedia(false);
});

function show(language?: 'en' | 'pt-BR') {
  return render(
    <TestProviders language={language}>
      <LayoutStylePicker />
    </TestProviders>,
  );
}

describe('the layout style option', () => {
  it('lists five radio buttons, automatic checked, and says what this browser uses', () => {
    show();
    const group = screen.getByRole('radiogroup', { name: 'Layout of list screens' });
    expect(group).toBeInTheDocument();
    expect(screen.getAllByRole('radio')).toHaveLength(5);
    expect(screen.getByRole('radio', { name: /^Automatic/ })).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByText('This browser uses: List + detail (automatic).')).toBeInTheDocument();
  });

  it('saves at once and shows the style in use', () => {
    show();
    fireEvent.click(screen.getByRole('radio', { name: /^Levels/ }));
    expect(window.localStorage.getItem(LAYOUT_STYLE_KEY)).toBe('levels');
    expect(screen.getByRole('radio', { name: /^Levels/ })).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByRole('radio', { name: /^Automatic/ })).toHaveAttribute('aria-checked', 'false');
    expect(screen.getByText('This browser uses: Levels.')).toBeInTheDocument();
  });

  it('survives a reload', () => {
    window.localStorage.setItem(LAYOUT_STYLE_KEY, 'table-panel');
    show();
    expect(screen.getByRole('radio', { name: /^Table \+ side panel/ })).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByText('This browser uses: Table + side panel.')).toBeInTheDocument();
  });

  it('names the automatic style by the window width', () => {
    installMatchMedia(true, 600);
    show();
    expect(screen.getByText('This browser uses: Levels (automatic).')).toBeInTheDocument();
  });

  it('is written in Brazilian Portuguese too', () => {
    show('pt-BR');
    expect(screen.getByRole('radiogroup', { name: 'Disposição das telas de lista' })).toBeInTheDocument();
    expect(screen.getByText('Este navegador usa: Lista + detalhe (automática).')).toBeInTheDocument();
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <LayoutStylePicker />
      </TestProviders>,
    );
  });
});
