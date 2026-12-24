// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { ConfigField } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { SectionForm, type SectionApi } from './SectionForm';

/** A problem the server reports is shown on every kind of field the form draws, or above the form when it draws none. */

const field = (key: string, type: string, initial: unknown): ConfigField =>
  ({
    key,
    kind: { type },
    default: initial,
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
  }) as ConfigField;

const settle = () =>
  act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

async function saveWith(fields: readonly ConfigField[], paths: readonly string[], shown?: (key: string) => boolean) {
  // The save is refused, as the server does: each problem keeps the server's own text, which names the field here.
  const refused = new ApiClientError({
    kind: 'api',
    code: 'config.invalid',
    message: 'Refused.',
    status: 422,
    errorClass: 'invalid_input',
    fields: paths.map((path) => ({ field: path, code: 'test.problem', message: `test.${path}` })),
  });
  const save = vi.fn(() => Promise.reject(refused));
  const api = {
    validateConfigSection: () => Promise.resolve({ valid: true, issues: [] }),
    saveConfigSection: save,
  } as unknown as SectionApi;
  const section = fields[0]?.key.split('.')[0] ?? '';
  const result = render(
    <TestProviders language="en">
      <SectionForm
        section={section}
        fields={fields}
        settings={{}}
        revision="r1"
        api={api}
        shown={shown}
        onSaved={vi.fn()}
        onConflict={vi.fn()}
      />
    </TestProviders>,
  );
  fireEvent.click(screen.getByRole('button', { name: 'Save' }));
  await settle();
  expect(save).toHaveBeenCalledTimes(1);
  return result;
}

/** The server's own text is shown for a code the catalog does not know. */
const message = (path: string) => new RegExp(`test\\.${path.replaceAll('.', '\\.')}`);

describe('the problems of the server in a section form', () => {
  it('shows the problem of a switch beside it, linked to it, and clears it on a change', async () => {
    const key = 'plugins.goesHritStoreLritFiles';
    const { container } = await saveWith([field(key, 'boolean', false)], [key]);
    const toggle = screen.getByRole('switch', { name: /GOES HRIT/ });
    expect(toggle).toHaveAttribute('aria-invalid', 'true');
    expect(toggle).toHaveAccessibleDescription(message(key));
    expect(screen.getByText(message(key), { selector: '.field-error' })).toBeInTheDocument();
    expect(await accessibilityViolations(container)).toEqual([]);
    toggle.focus();
    fireEvent.click(toggle);
    expect(toggle).not.toHaveAttribute('aria-invalid');
    expect(screen.queryByText(message(key), { selector: '.field-error' })).toBeNull();
    // The control was not replaced: the keyboard stays on it.
    expect(toggle).toHaveFocus();
  });

  it('shows the problem of a switch the mode hides', async () => {
    const hidden = 'storage.keepOnlyImages';
    const other = 'storage.productsDir';
    await saveWith([field(other, 'path', 'products'), field(hidden, 'boolean', false)], [hidden], (key) => key === other);
    expect(screen.getByRole('switch', { name: /Keep only images/ })).toHaveAccessibleDescription(message(hidden));
  });

  it('shows the problem of one of the kept kinds beside its checkbox', async () => {
    const key = 'storage.keepEmwinText';
    await saveWith([field('storage.keepDcsFiles', 'boolean', true), field(key, 'boolean', true)], [key]);
    const box = screen.getByRole('checkbox', { name: /EMWIN text/ });
    expect(box).toHaveAttribute('aria-invalid', 'true');
    expect(box).toHaveAccessibleDescription(message(key));
    expect(screen.getByRole('checkbox', { name: /DCS files/ })).not.toHaveAttribute('aria-invalid');
  });

  it.each([
    ['text', 'database.host', 'text', ''],
    ['enumeration', 'database.backend', 'enumeration', 'sqlite'],
  ])('shows the problem of a %s field, linked to it', async (_name, key, type, initial) => {
    const item = field(key, type, initial);
    if (type === 'enumeration') (item as { kind: unknown }).kind = { type, values: ['sqlite'] };
    const { container } = await saveWith([item], [key]);
    const control = container.querySelector('.field .input, .field select');
    expect(control).toHaveAttribute('aria-invalid', 'true');
    expect(control).toHaveAccessibleDescription(message(key));
  });

  it('shows the problem of a list beside the list', async () => {
    const key = 'network.allowedHosts';
    await saveWith([field(key, 'hostNameList', [])], [key]);
    expect(screen.getByRole('group', { name: /Allowed host names/ })).toHaveAccessibleDescription(message(key));
  });

  it('shows the problems of the receivers and raw IQ files, which are edited in another screen', async () => {
    const keys = ['sdr.devices', 'sdr.playbackFiles', 'sdr.remoteSources'];
    await saveWith(
      [field(keys[0] ?? '', 'sdrDevices', {}), field(keys[1] ?? '', 'sdrPlaybackFiles', {}), field(keys[2] ?? '', 'sdrRemoteSources', {})],
      [keys[1] ?? '', keys[2] ?? ''],
    );
    expect(screen.getByText(message('sdr.playbackFiles'), { ignore: '.toast-text' })).toBeInTheDocument();
    expect(screen.getByText(message('sdr.remoteSources'), { ignore: '.toast-text' })).toBeInTheDocument();
  });

  it('shows above the form the problem of a field it keeps without drawing', async () => {
    const key = 'storage.retentionPolicies';
    await saveWith([field('storage.productsDir', 'path', 'products'), field(key, 'retentionPolicies', {})], [key]);
    expect(screen.getByText(message(key), { ignore: '.toast-text' }).closest('[role="alert"]')).not.toBeNull();
  });

  it('says that nothing was saved where Save was pressed, and brings the first marked field into view', async () => {
    const scrolled = vi.spyOn(Element.prototype, 'scrollIntoView');
    const key = 'plugins.goesHritStoreLritFiles';
    const { container } = await saveWith([field('plugins.first', 'boolean', false), field(key, 'boolean', false)], [key]);
    const notice = screen.getByText(/^Not saved\. test\.plugins\.goesHritStoreLritFiles/).closest('.toast');
    expect(notice).toHaveClass('error');
    const marked = container.querySelector('[aria-invalid="true"]');
    expect(marked).toHaveFocus();
    expect(scrolled.mock.contexts).toEqual([marked]);
    scrolled.mockRestore();
  });
});
