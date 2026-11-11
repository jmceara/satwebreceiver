// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import indexHtml from '../../index.html?raw';
import { accessibilityViolations } from '../test/axe';
import { App } from './App';

describe('App', () => {
  it('renders only the product name', () => {
    render(<App />);
    expect(screen.getByRole('heading', { level: 1, name: 'SatWebReceiver' })).toBeInTheDocument();
  });

  it('has no automated accessibility violations', async () => {
    const { container } = render(<App />);
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});

describe('index.html', () => {
  const page = new DOMParser().parseFromString(indexHtml, 'text/html');

  it('declares a language and a title', () => {
    expect(page.documentElement.getAttribute('lang')).toBe('en');
    expect(page.title).toBe('SatWebReceiver');
  });

  it('has no inline script or inline style, so a strict content security policy applies', () => {
    const inlineScripts = [...page.querySelectorAll('script')].filter((s) => !s.hasAttribute('src'));
    expect(inlineScripts).toHaveLength(0);
    expect(page.querySelectorAll('style')).toHaveLength(0);
    expect(page.querySelectorAll('[style]')).toHaveLength(0);
  });
});
