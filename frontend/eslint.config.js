// SPDX-License-Identifier: GPL-3.0-or-later

import js from '@eslint/js';
import { defineConfig, globalIgnores } from 'eslint/config';
import reactHooks from 'eslint-plugin-react-hooks';
import tseslint from 'typescript-eslint';

import noLiteralText from './eslint-rules/no-literal-text.js';

export default defineConfig([
  // This file is plain JavaScript outside the TypeScript project, so type-aware rules skip it.
  globalIgnores(['dist', 'node_modules', 'public', 'test-results', 'playwright-report', 'eslint-rules', 'eslint.config.js']),
  js.configs.recommended,
  tseslint.configs.strictTypeChecked,
  reactHooks.configs.flat.recommended,
  {
    languageOptions: {
      parserOptions: { projectService: true },
    },
    rules: {
      '@typescript-eslint/no-explicit-any': 'error',
      '@typescript-eslint/consistent-type-imports': 'error',
    },
  },
  {
    // No literal interface text in components: it comes from the translation catalog. Tests and the
    // development page are not product screens and may use sample text.
    files: ['src/**/*.tsx'],
    ignores: ['src/**/*.test.tsx', 'src/showcase/**', 'src/test/**'],
    plugins: { swr: { rules: { 'no-literal-text': noLiteralText } } },
    rules: { 'swr/no-literal-text': 'error' },
  },
  {
    // Playwright fixtures: `use` is the fixture callback, not a React hook, and `{}` declares that a fixture uses none.
    files: ['e2e/**/*.ts'],
    rules: { 'react-hooks/rules-of-hooks': 'off', 'no-empty-pattern': 'off' },
  },
]);
