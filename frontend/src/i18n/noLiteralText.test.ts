// SPDX-License-Identifier: GPL-3.0-or-later

import { ESLint, Linter } from 'eslint';
import { describe, expect, it, vi } from 'vitest';

import noLiteralText from '../../eslint-rules/no-literal-text.js';

// Starting type-aware ESLint on the project takes several seconds.
vi.setConfig({ testTimeout: 60_000 });

const linter = new Linter({ configType: 'flat' });

function lint(code: string): string[] {
  const messages = linter.verify(
    code,
    [
      {
        files: ['**/*.jsx'],
        languageOptions: { ecmaVersion: 2024, sourceType: 'module', parserOptions: { ecmaFeatures: { jsx: true } } },
        plugins: { swr: { rules: { 'no-literal-text': noLiteralText } } },
        rules: { 'swr/no-literal-text': 'error' },
      },
    ],
    'fixture.jsx',
  );
  return messages.map((message) => message.message);
}

describe('rule swr/no-literal-text', () => {
  it('rejects literal text rendered by a component', () => {
    expect(lint('export const A = () => <p>Hello world</p>;')).toHaveLength(1);
  });

  it('rejects literal text next to other children', () => {
    expect(lint('export const A = ({ t }) => <p>{t("x")} and more</p>;')).toHaveLength(1);
  });

  it.each(['aria-label', 'title', 'alt', 'placeholder'])('rejects a literal %s', (attribute) => {
    expect(lint(`export const A = () => <input ${attribute}="Search here" />;`)).toHaveLength(1);
    expect(lint(`export const A = () => <input ${attribute}={"Search here"} />;`)).toHaveLength(1);
  });

  it('rejects a string literal and a plain template literal in an expression child', () => {
    expect(lint('export const A = () => <p>{"Hello"}</p>;')).toHaveLength(1);
    expect(lint('export const A = () => <p>{`Hello`}</p>;')).toHaveLength(1);
  });

  it('names the text in the message', () => {
    expect(lint('export const A = () => <p>Hello</p>;')[0]).toContain('"Hello"');
  });

  it('allows text that comes from the catalog or from a variable', () => {
    expect(lint('export const A = ({ t, label }) => <button aria-label={t("common.close")} title={label}>{t("common.save")}</button>;')).toEqual([]);
  });

  it('allows the product name, punctuation, numbers and identifiers in attributes', () => {
    expect(lint('export const A = () => <h1>SatWebReceiver</h1>;')).toEqual([]);
    expect(lint('export const A = () => <span aria-hidden="true">*</span>;')).toEqual([]);
    expect(lint('export const A = () => <span>{" "}1 / 2 …</span>;')).toEqual([]);
    expect(lint('export const A = () => <div className="card" role="dialog" id="main-content" data-flag="restart" />;')).toEqual([]);
    expect(lint('export const A = () => <div className={"card"} type={"button"} />;')).toEqual([]);
  });

  it('allows a template literal with an expression', () => {
    expect(lint('export const A = ({ n }) => <p title={`${n}`}>{n}</p>;')).toEqual([]);
  });

  it('is enforced on the components of the project by the ESLint configuration', async () => {
    // An existing file path, so that type-aware linting finds the file in the project.
    const eslint = new ESLint();
    const results = await eslint.lintText('export function Bad() {\n  return <p>Literal text</p>;\n}\n', {
      filePath: 'src/components/Card.tsx',
    });
    const rules = results.flatMap((result) => result.messages.map((message) => message.ruleId));
    expect(rules).toContain('swr/no-literal-text');
  });

  it('is not applied to tests and the development page', async () => {
    const eslint = new ESLint();
    for (const filePath of ['src/components/buttons.test.tsx', 'src/showcase/main.tsx']) {
      const results = await eslint.lintText('export function Bad() {\n  return <p>Literal text</p>;\n}\n', { filePath });
      const rules = results.flatMap((result) => result.messages.map((message) => message.ruleId));
      expect(rules, filePath).not.toContain('swr/no-literal-text');
    }
  });
});
