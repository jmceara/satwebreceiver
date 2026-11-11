# frontend

Module 17 of [modules.md](../architecture/modules.md): the web interface, in `frontend/`. It consumes
only the Web API and never reads files of the backend. Visual identity, components and navigation:
[../frontend/INDEX.md](../frontend/INDEX.md). Requirements:
[../requirements/web-interface.md](../requirements/web-interface.md).

## Current state

Tool chain only (task 019). The root component renders the product name and nothing else: no screens,
no routes, no sample content. Translation (task 155), design system (task 020), layout (task 021),
navigation (task 022) and the API client (task 024) are added by their tasks.

## Tool chain

| Tool | Version | Role |
|---|---|---|
| Node.js | 24 LTS (`engines.node >= 24.15`, `.nvmrc`) | Build and test time only |
| Vite + `@vitejs/plugin-react` | 8.3.7 / 6.3.0 | Development server and production build |
| React | 19.3.1 | Interface |
| TypeScript | 6.0.3 | Strict type checking (`tsc --build`) |
| ESLint, `typescript-eslint`, `eslint-plugin-react-hooks` | 10.14.0 / 8.72.2 / 7.1.1 | Lint with `strictTypeChecked`, zero warnings allowed |
| Vitest + jsdom | 5.1.0 / 31.0.0 | Unit and component tests |
| Testing Library (`react`, `jest-dom`) | 16.3.3 / 7.0.1 | Component tests and DOM assertions |
| `axe-core` | 4.14.0 | Automated accessibility rules inside component tests |

Versions are pinned exactly in `package.json`; `package-lock.json` is committed and CI installs with
`npm ci`. Evaluation: [../development/dependencies.md](../development/dependencies.md#frontend-phase-2).
No CSS framework, no component library, no CDN, no remote font, script or analytics
([ADR-005](../architecture/decisions/ADR-005-frontend-visual-identity.md)).

## Scripts (run in `frontend/`)

| Script | Command | Purpose |
|---|---|---|
| `npm run dev` | `vite` | Development server on `127.0.0.1:5173` only (fails if the port is taken) |
| `npm run build` | `tsc --build && vite build` | Type check, then production build to `dist/` |
| `npm run preview` | `vite preview` | Serve the production build locally |
| `npm run lint` | `eslint . --max-warnings 0` | Lint; any warning fails |
| `npm run typecheck` | `tsc --build` | Strict type check without output |
| `npm test` | `vitest run` | Unit and component tests |

## Deviations from tool defaults

- `tsconfig.json` is strict and adds `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`,
  `noImplicitOverride`, `noImplicitReturns`, `noFallthroughCasesInSwitch`, unused locals and
  parameters, and `verbatimModuleSyntax`. `types` lists `vite/client` only, which TypeScript 6 needs
  for side-effect CSS imports and `?raw` imports.
- `tsconfig.node.json` covers `vite.config.ts` separately, without DOM types.
- ESLint uses `strictTypeChecked` and `no-explicit-any`; `eslint.config.js` itself is ignored because
  it is plain JavaScript outside the TypeScript project.
- The color-contrast rule of `axe-core` is disabled in `src/test/axe.ts`: jsdom has no layout or
  computed colors, so the rule cannot give a meaningful result there. Contrast is checked on the
  tokens by task 020 and in the browser tests.
- `base: '/'` because the application binary serves the build from its root (embedding: task 024).
- `index.html` has no inline script or style, so the server can apply a strict content security
  policy; a test enforces it.

## Source layout

Directories are created when first used; none is empty.

| Directory | Content | Created by |
|---|---|---|
| `src/app/` | Root component and, later, providers | Task 019 |
| `src/test/` | Test setup and the accessibility helper (not shipped) | Task 019 |
| `src/components/` | Design-system components | Task 020 |
| `src/layout/` | Shell, top bar, side menu | Task 021 |
| `src/modules/<module>/` | Screens, one directory per module | Tasks of each module |
| `src/api/` | REST and WebSocket clients | Tasks 024, 025 |
| `src/i18n/` | Translation catalog | Task 155 |
| `src/styles/` | Tokens and global styles | Task 020 |
| `src/assets/` | Static images | First use |

One component per file named after it; test next to the file (`App.tsx`, `App.test.tsx`).

## Tests

`npm test` runs the root component test (product name, no accessibility violations) and checks of
`index.html` (language, title, no inline script or style). Every later interface task adds component
tests with `accessibilityViolations` from `src/test/axe.ts`. End-to-end tests with Playwright start
with task 023.

## Verification status

| Item | Result |
|---|---|
| Clean `npm ci`-equivalent install, lint, type check, tests, build on Windows x86_64, Node.js 24.19.0 | Executed, passed |
| Deliberate implicit `any`, `any` annotation and `var` | Executed: rejected by type check and lint, then reverted |
| `dist/`: hashed asset, no inline script, no external origin | Executed: only XML namespace identifiers and a React error-message link appear as text, no request |
| `npm audit --omit=dev --audit-level=moderate` | Executed: 0 vulnerabilities |
| `npm audit` including development tools | 10 moderate findings in ESLint's dependency tree (known `minimatch` advisory in [dependencies.md](../development/dependencies.md#evaluation)); accepted for development tools, task 123 reviews |
| CI frontend jobs (Linux x86_64, Linux ARM64, Windows) | Not executed: the repository has no remote yet |
