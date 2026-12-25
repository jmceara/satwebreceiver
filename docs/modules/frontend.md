# frontend

Module 17 of [modules.md](../architecture/modules.md): the web interface, in `frontend/`. It consumes
only the Web API and never reads files of the backend. Visual identity, components and navigation:
[../frontend/INDEX.md](../frontend/INDEX.md). Requirements:
[../requirements/web-interface.md](../requirements/web-interface.md).

## Current state

Tool chain (task 019), design system (task 020), translation infrastructure (task 155), main layout
(task 021), navigation (task 022), the interface state and error patterns (task 026), the Dashboard (task 023), the Satellite Manager (task 165), the Plugin Manager (task 164) the Pipeline Manager (task 074), the Image Gallery (task 089), the Image Viewer (task 090), the Product Catalog (task 218, `frontend/src/modules/product-catalog/`) and the Spectrum Analyzer (task 049). The interface has the shell, the menu built from the module
registry, and one `Not Implemented` screen per module; no module has real content yet. The REST client
(task 024) and the WebSocket client (task 025) are in `src/api/`; the first content is added by the
module tasks (the dashboard, task 023, is the first).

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
| `@testing-library/user-event` | 14.6.9 | Keyboard and pointer interaction in component tests (task 020) |
| `lucide-react` | 1.71.0 | Stroke icons, imported one by one (task 020) |
| `@fontsource/sora`, `@fontsource-variable/manrope`, `@fontsource/jetbrains-mono` | 5.3.0 | Self-hosted fonts (task 020) |
| `@playwright/test`, `@axe-core/playwright` | 1.65.0 / 4.14.0 | End-to-end tests and their accessibility scan (task 023) |
| `@types/node` | 24.19.2 | Types for the end-to-end support code, which runs in Node.js (task 023) |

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
| `npm run e2e` | `playwright test` | End-to-end tests against the real binary (see [End-to-end tests](#end-to-end-tests)) |
| `npm run icons` | `node scripts/render-icons.ts` | Renders the PNG icons of the installable web app from `public/icons/icon.svg` with Playwright (task 225); run on demand, the PNGs are committed |

## Design system

Tokens, base styles and the nine base components (task 020). Token names, values and rules:
[../frontend/design-system.md](../frontend/design-system.md); component catalog and status:
[../frontend/components.md](../frontend/components.md). Origin and license of the ported CSS:
[../compliance/third-party.md](../compliance/third-party.md#incorporated-code).

- **Styles** (`src/styles/`): `tokens.css`, `fonts.css`, `base.css`, `components/*.css`, gathered by
  `index.css` (imported by `main.tsx`). Component CSS uses only `var(--token)`; tests enforce it.
- **Components** (`src/components/`, one component per file, flat directory, tests grouped by area in
  `*.test.tsx`): `Card`, `CardHeader`, `CardBody`, `CardFooter`, `Button`, `IconButton`, `Field`,
  `FormGrid`, `Input`, `Select`, `Textarea`, `ListEditor`, `KeyValueTable`, `FrequencyInput`, `Switch`, `Badge`, `Chip`, `Alert`, `Modal`,
  `ConfirmDialog`, `Tabs`, `TabPanel`, `SectionNav`, `Icon`, `SpectrumCanvas`.
- **No text of their own.** Every label, help, error, `aria-label` and title comes from the caller (the
  translation catalog of task 155). `Field` takes a render function so the label, help and error are
  wired to any control through `id`, `aria-describedby`, `aria-invalid` and `required`.
- **Modal** is `role="dialog"` with `aria-modal`, rendered in a portal; the rest of the page becomes
  `inert` while it is open, focus enters, cycles inside and returns to the trigger; Esc and clicks on
  the backdrop do nothing, only the close button and the footer actions close it. `ConfirmDialog`
  starts focus on the safe choice and sits above any open modal.
- **Tabs** follow the WAI-ARIA tab pattern (roving tabindex; arrows, Home, End).
- **Theme** (`src/app/theme.ts`, `public/theme-init.js`): light by default, stored under `swr.theme`,
  applied before the first paint by the external script; the toggle control belongs to task 022.
- **Development page**: `npm run dev`, then `/showcase.html` lists every component in both themes. It
  is not an input of the production build and its texts are demonstration content.
- **Components exist before they are used**: the production bundle contains none of them until a screen
  imports them (tree-shaking), so the build size stays that of task 019 plus styles and fonts.

## Internationalization

Catalog `en`/`pt-BR`, typed keys, plurals, interpolation, formatting, storage rules and the
`swr/no-literal-text` lint rule are described in [../frontend/i18n.md](../frontend/i18n.md). Every
component and screen takes its text from `useI18n().t`; the design-system components take it from
their callers.

## Layout and routing

Task 021. Components in `src/layout/`, routes in `src/app/`; layout rules in
[../frontend/navigation.md](../frontend/navigation.md#layout).

- **Public gallery search** (task 393): `src/public/PublicSearch.tsx` (search box and filter builder), `src/public/searchTree.ts` (the tree, its checks, the summary line and the address form) and `searchPublicGallery` in `src/api/publicGallery.ts`. A smaller builder than the private text search (`modules/text-search`) on purpose: sharing it would pull the authenticated client into the public bundle. The page ANDs its own conditions (text, chips, region, period) around the visitor's tree, so the builder offers at most the server depth minus one and the server conditions minus four.
- **Public gallery** (task 274): `src/main.tsx` renders the path `/public` (and below it) with its own root,
  `src/public/PublicRoot.tsx`, loaded as a separate chunk: the language provider and `PublicGalleryApp` only — no
  session, WebSocket, menu or error reporting. It talks only to `/api/v1/public/gallery` (`src/api/publicGallery.ts`)
  and reuses `ImageViewer` with a `TileSource.tileUrl` of the public tiles. Styles in
  `src/styles/components/public-gallery.css`; the always-dark image area uses the `--gallery-*` tokens, which the viewer
  maps onto the interface tokens. Reference: `docs/frontend/mockups/public-gallery.html`. Since task 392 the animations
  the administrator published (selectors `animation:<rule>`) are an **Animations** section (`src/public/PublicAnimations.tsx`):
  a card with the first frame, nothing of the file loaded until it is opened, a `<video>` (MP4) or `<img>` (GIF) player,
  no automatic playback under `prefers-reduced-motion`, and a download; the image grid, the chips and the viewer take
  images only.
- **Router**: `react-router` 8.5.1 with path-based routes (the server falls back to `index.html`, task
  024). `src/app/routes.tsx` has one layout route (`AppLayout`) wrapping every page in the shell and,
  until task 022 adds the module routes, the index page, which only has a page header.
- **Page metadata contract**: a page route sets `handle: { page: { titleKey, crumbs } }` (`RouteHandle`
  in `src/layout/pageMeta.ts`), both as catalog keys; a crumb with `to` is a link, the last one is the
  current page. `AppLayout` sets `document.title` to `<title> · SatWebReceiver`, builds the breadcrumb
  and moves focus to the main region after each navigation (not on first load).
- **Shell**: `Shell` renders the skip link (first focusable element), the menu area (`menu` slot inside
  `nav` named "Main menu"), the `TopBar` (banner: menu button, breadcrumb, `end` area for later
  indicators) and `main#main-content`. `menuCollapsed` selects the icon-only width; the control and the
  stored choice belong to task 022.
- **Drawer** below 880 px: CSS decides the layout; `useMediaQuery` mirrors the breakpoint only for
  behavior. Open, the menu area is `role="dialog"` with `aria-modal`, has its own close control, focus
  enters and cycles inside, the content column is `inert`, the body does not scroll, and it closes with
  the control, the overlay, Esc and navigation, returning focus to the menu button. Unlike the design
  system modal, Esc and the overlay close it. Its state is not stored.
- **Text**: group `layout` in the catalogs (skip link, menu, open and close menu, breadcrumb).
- **Styles**: `shell.css`, `topbar.css`, `page-header.css`; the top bar and page header expose areas
  (`topBarEnd`, `actions`) that later tasks fill without changing the components.

## Navigation and module registry

Task 022. `src/app/modules.ts` is the only source of the menu, the routes, the breadcrumb and the page
titles; routes are generated from it in `src/app/routes.tsx`, and a test fails if a route exists outside
the registry or an entry has none. The route of each module is in
[../frontend/navigation.md](../frontend/navigation.md#groups-and-modules).

**Adding or delivering a module**

1. Add (or edit) its entry in `MODULES`: `id`, `path` (lowercase, hyphenated, stable), `labelKey` (the
   name is the same in every language: key in the `modules` group), `icon` (distinct), `group`, `order`,
   `permission` (`null` until authorization exists), `state` and `inMenu`. The `id` must first get a mode in
   `MODULE_MODES` of `src/shared/interfaceMode/registry.ts` (task 254, rule in
   [../frontend/simple-forms.md](../frontend/simple-forms.md)); the entry takes its `mode` from there.
2. Replace the `ModulePage` element for that route with the real screen in `src/app/routes.tsx` (a
   `moduleRoute` that maps the entry to its page) and set the real `state`; the screen text goes to the
   catalog in both languages (group named after the module).
3. Update the State column of `navigation.md` and the registry test if the group list changes.

- **Rail** (`src/layout/Rail.tsx`): brand, collapse button, groups from the registry, footer. Group names
  are in the `groups` catalog group; groups are buttons with `aria-expanded`, the group of the current page
  opens by itself on navigation, and the open state is not stored. Items are `NavLink`s, so the active one
  has `aria-current="page"`; only the icon takes the group color (`accent-*`), the text stays neutral.
- **Collapse** to icons (desktop only): stored under `swr.menu` (`collapsed`/`expanded`; anything else
  means expanded); names stay in the DOM (visually hidden) and are the `title` tooltip. The drawer is
  always expanded and has no collapse button.
- **Footer** (`RailFooter`): the account item while someone is signed in ([below](#session-and-sign-in)),
  language selector (`LANGUAGE_NAMES`), light/dark toggle (`swr.theme`), and the version, injected at
  build time as `__APP_VERSION__` from `package.json` (`vite.config.ts` `define`).
- **Interface mode** (task 254): `visibleModules` also takes the mode and leaves out the advanced modules in the Simple
  mode; every route is wrapped in `ModeGate`, which shows the *Advanced screen* banner above an advanced module opened
  in the Simple mode ([../frontend/components.md](../frontend/components.md#interface-mode)). The routes under `/simple` are outside
  `AppLayout`, in the frame of ADR-046 ([../frontend/simple-app.md](../frontend/simple-app.md)).
- **Permissions**: `visibleModules(modules, granted, mode)` filters by `permission` and `inMenu`; the granted set
  comes from `PermissionsProvider` (`src/app/permissions.tsx`), empty by default: nobody is signed in and
  no entry requires a permission yet. Task 117 fills the provider.
- **Module screens**: `ModulePage` shows the page header, a badge with the state as text and the
  statement that the module is not available; nothing of the future module is simulated. `NotFoundPage`
  handles unknown paths inside the shell. Since task 026 the screen is the empty state with the module icon, the
  standard state badge and one sentence.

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
- The color-contrast rule of `axe-core` is off in jsdom (no layout), so contrast is checked on the token
  values instead (`tokens.test.ts`); the `region` rule is off because a component is not a page.
- `eslint-rules/no-literal-text.js` is a local ESLint rule (with a `.d.ts` so tests can import it);
  `eslint-rules/` is outside the type-aware project and is ignored by lint.
- `tsconfig.json` sets `resolveJsonModule` for the catalogs; `tsconfig.node.json` also for `package.json`, whose version `vite.config.ts` injects.
- `vite.config.ts` sets `test.css.include` for `?raw` imports: by default Vitest replaces CSS files with
  an empty string, which would make the token tests read nothing.
- `base: '/'` because the application binary serves the build from its root (embedding: task 024).
- `index.html` has no inline script or style, so the server can apply a strict content security
  policy; a test enforces it.

## Source layout

Directories are created when first used; none is empty.

| Directory | Content | Created by |
|---|---|---|
| `src/app/` | Root component and, later, providers | Task 019 |
| `src/test/` | Test setup, accessibility and token helpers (not shipped) | Tasks 019, 020 |
| `src/components/` | Design-system components | Task 020 |
| `src/layout/` | Shell, top bar, side menu | Task 021 |
| `src/modules/<module>/` | Screens, one directory per module | Tasks of each module |
| `src/api/` | REST and WebSocket clients | Tasks 024, 025 |
| `src/i18n/` | Translation catalog, provider, formatting | Task 155 |
| `src/styles/` | Tokens, fonts, base and component styles | Task 020 |
| `src/assets/` | Static images | First use |

One component per file named after it; test next to the file (`App.tsx`, `App.test.tsx`).

## Tests

`npm test` runs the root component test, checks of `index.html` (language, title, no inline script or
style, external theme script), the token, raw-value and contrast checks of `src/styles/tokens.test.ts`,
the theme tests, and the component tests (rendering of every variant, keyboard operation, disabled
state, label and error association, modal focus and closing rules, confirmation, tabs), each also run
through `axe-core` in the light and dark themes. Every later interface task adds component
tests with `accessibilityViolations` from `src/test/axe.ts`. End-to-end tests with Playwright: see
[End-to-end tests](#end-to-end-tests).

## Verification status

| Item | Result |
|---|---|
| Clean `npm ci`-equivalent install, lint, type check, tests, build on Windows x86_64, Node.js 24.19.0 | Executed, passed |
| Deliberate implicit `any`, `any` annotation and `var` | Executed: rejected by type check and lint, then reverted |
| `dist/`: hashed assets, no inline script, no external origin, fonts bundled | Executed: only XML namespace identifiers and a React error-message link appear as text, no request |
| `npm audit --omit=dev --audit-level=moderate` | Executed: 0 vulnerabilities |
| `npm audit` including development tools | 10 moderate findings in ESLint's dependency tree (known `minimatch` advisory in [dependencies.md](../development/dependencies.md#evaluation)); accepted for development tools, task 123 reviews |
| CI frontend jobs (Linux x86_64, Linux ARM64, Windows) | Not executed: the repository has no remote yet |

## Verification status of the design system (task 020)

| Item | Result |
|---|---|
| Unit and component tests (112), lint, type check, production build, Windows x86_64, Node.js 24.19.0 | Executed, passed |
| Token, raw-value and contrast checks, both themes | Executed, passed; every text pair reaches 4.5:1 |
| Manual check in the built-in browser (Chromium) on the development page: fonts loaded from the local server, light and dark themes, theme applied before first paint after reload, 560 px width with no horizontal overflow and one-column form, modal opens with focus inside, page inert, Esc does not close it | Executed, passed |
| Manual keyboard and screen reader pass, other browsers (Firefox, Safari), 640, 880 and 1040 px breakpoints visually | Not executed |
| Automated color-contrast rule of `axe-core` in a browser | Not executed (jsdom has no layout); contrast checked from token values |

## Verification status of the translation infrastructure (task 155)

| Item | Result |
|---|---|
| 175 tests in total (63 new): catalog parity and invariant names, language default and persistence, corrupted and blocked storage, interpolation, plurals, missing keys, error codes, number and date formats, provider switching, `lang` attribute with `axe-core`, lint rule fixtures and project configuration | Executed, passed (Windows x86_64, Node.js 24.19.0) |
| Unknown key rejected by the type check | Executed: `@ts-expect-error` line in `translate.test.ts` stays valid only while typing works |
| Production build with the provider and both catalogs | Executed, passed; JavaScript 223.6 kB (70.0 kB gzip), +4.0 kB over task 020 |
| Language switch and reload in a real browser | Not executed in a browser; covered by component tests that remount the provider |
| Review of the Brazilian Portuguese texts by a native technical reader | Not executed: the catalog has only a handful of Portuguese texts so far |

## Verification status of the main layout (task 021)

| Item | Result |
|---|---|
| 195 tests (20 new): landmarks, slot, breadcrumb from metadata, skip link, drawer open/close by control, overlay, Esc and navigation, focus trap and return, aria attributes, not a drawer when wide, title and focus after navigation, Portuguese text, `axe-core` in both themes at wide and narrow widths | Executed, passed (Windows x86_64) |
| Built-in browser (Chromium): no horizontal scroll at 1040, 880, 640 and 560 px; grid 252 px + content at 1040; single column and menu button from 880 px down; drawer opens as a fixed 252 px dialog with focus inside, overlay and scroll lock; Esc closes it; body zoom 2 at 560 px with no horizontal scroll | Executed, passed |
| Keyboard-only walkthrough by a person, screen reader pass, real browser zoom at 200% | Not executed |

## Verification status of the interface state and error handling (task 026)

| Item | Result |
|---|---|
| 347 tests in total (52 new): toast roles, stacking limit, automatic dismissal and persistence of errors with controlled timers, keyboard dismissal, live regions; the eight states, type-level rejection of an unknown state and of a missing reason; empty state, loading delay, error block with retry, boundary recovery; value rules; error presentation (known code, class and generic fallback, fields, network, timeout, server, no internal detail, request identifier); request helper (success, error, reload, cancellation); connection conditions and stale; `Not Implemented` screens; `axe-core` in both themes | Executed, passed (Windows x86_64, Node.js 24.19.0) |
| Lint, type check and production build | Executed, passed |
| Manual check that every state is understood without color | Not executed in a browser: by construction every state has its exact name as text and the connection indicator has icon and text |
| Keyboard-only walk and screen reader pass on the toast stack | Not executed |

## Verification status of the Dashboard (task 023)

| Item | Result |
|---|---|
| 361 unit and component tests (14 new on the Dashboard: the five values, absent values, `Warning` with its reason, days, live state, uptime advancing and corrected, stale marking and frozen uptime, loading, error with retry, cancellation, Portuguese, three `Not Implemented` blocks, route and `aria-current`, `axe-core` in both themes), lint, type check, production build | Executed, passed (Windows x86_64, Node.js 24.19.0) |
| 6 end-to-end tests against the real binary (`target/debug/satwebreceiver.exe`) in Microsoft Edge (Chromium engine, `SWR_E2E_CHANNEL=msedge`): version equals the API, connection `Connected`, uptime advances, language switch, `axe-core` with the contrast rule in both themes | Executed, passed (Windows x86_64) |
| The browser scan found a real defect, fixed in this task: the theme toggle's accessible name did not contain its visible text (WCAG 2.5.3) | Executed, fixed |
| Screenshots at 1280 px and 600 px: tiles in one column below 640 px, no horizontal overflow, blocks stacked | Executed (visual check) |
| Downloaded Chromium (`playwright install chromium`), Firefox, WebKit, Linux and ARM64 runs | Not executed here; the CI job installs Chromium on Linux x86_64 |
| Hardware model shown on a Raspberry Pi ("Requires real hardware") | Not executed: no Raspberry Pi in this session |

## Verification status of the navigation (task 022)

| Item | Result |
|---|---|
| 242 tests (47 new): registry shape, groups and colors, unique routes and icons, permission filtering, routes generated from the registry, each module screen, unknown route, breadcrumb, active item, group opening, icon-only color, collapse persistence and tooltips, drawer, language, theme, version, `axe-core` on the rail expanded, collapsed and as a drawer in both themes | Executed, passed (Windows x86_64) |
| Built-in browser (Chromium): menu with groups and colored icons, collapsed width 72 px with 16 icon links and no horizontal scroll, dark theme toggle, collapse stored, drawer at 640 px always expanded without the collapse button | Executed, passed |
| Keyboard-only walk through the whole menu by a person, screen reader pass | Not executed |

## Interface state and error handling

Task 026. Patterns, rules and texts are in [../frontend/components.md](../frontend/components.md#notifications).

- **Providers** (`src/app/Providers.tsx`, outermost first): `I18nProvider`, `ConnectionProvider` (starts
  the shared socket, takes the client as a prop so tests pass a simulated one) and `ToastProvider`.
- **Components** (`src/components/`): `ToastProvider` with `useToast` (`toastContext.ts`), `EmptyState`,
  `LoadingIndicator`, `ErrorBlock`, `ErrorBoundary`, `StateBadge`, `Value`. `ConnectionIndicator` is in
  `src/layout/` and fills the top bar's `end` area; `AppLayout` wraps the page outlet in the boundary.
- **API helpers** (`src/api/`): `presentApiError` and `presentStateReason` (`present.ts`), `useRequest`
  (`useRequest.ts`), `useConnection` and `connectionFromState` (`connection.ts`). The translator gained
  `has(key)` so the error presentation can tell a missing text from a present one.
- **Catalog**: new groups `toast`, `loading`, `errorBlock`, `boundary`, `values`, `stateBadge`,
  `connection` and `errorClasses`; `errors` has the nested codes of the backend (`api.*`, `config.*`) and
  of the client (`client.*`). State names stay English in both languages (ADR-001). Each module task adds
  its own error codes to `errors` in both languages.
- **Styles**: `toast.css`, `empty-state.css` (ported from the reference theme) and `feedback.css`
  (original: loading, error block, state badge, value, connection indicator). Tokens only; the spinner
  stops under `prefers-reduced-motion`.
- **Tests** (`src/test/providers.tsx` has `TestProviders` and `fakeSocketClient`): `feedback.test.tsx`
  (toast roles, limit, timers, error persistence, keyboard, live regions; the eight states; empty,
  loading delay, error block, boundary; value rules), `present.test.ts`, `useRequest.test.tsx`,
  `connection.test.tsx`. Every component is also checked with `axe-core` in both themes.
- **Limitation**: the first connection attempt (`connecting`) is shown as "Reconnecting" with current
  values; the three conditions are the contract of the requirement.

## Monitoring store

Task 031. `useMonitor({ api, socket })` (`src/modules/dashboard/useMonitor.ts`) is the store of the
monitoring: `GET /api/v1/monitor/snapshot` when a screen opens, the `monitor.snapshot` channel
afterwards; the snapshot with the higher `sequence` wins, so a late REST answer never replaces a newer
pushed one. It returns `measurement(name)` and the stale flag of the connection. `MeasurementValue`
(`src/components/MeasurementValue.tsx`) presents a measurement through `Value`: an `estimate` carries
the "estimated" mark, an `unavailable` value is "—" (never zero), measured and calculated values are
plain; units `percent` and `celsius` are written as `%` and `°C`. The Dashboard general block keeps its
sources (`system/info` and `system.status`); the System Monitor screen (task 157) and the resource
blocks (tasks 032, 033) use the store. Tests: `src/api/monitor.test.ts` (guards, client, shared
samples) and `src/modules/dashboard/useMonitor.test.tsx` (real, unavailable and estimated values in both
languages, newest snapshot wins, stale marking, unsubscribe).

## Meter and the resources block

Task 032. `Meter` (`src/components/Meter.tsx`): label, value with unit, a bar and, from a threshold, a
text mark ("warning level reached", "error level reached") next to the value; the bar color repeats the
text and is never the only signal. A value is exposed as `role="meter"` with `aria-valuemin`,
`aria-valuemax`, `aria-valuenow` and `aria-valuetext`; an unavailable value cannot be a meter (the role
requires a value), so the bar becomes an image labelled "<label>: No value available" and the value is
"—". `meterLevel(value, thresholds)` is the single rule: at or above `error`, at or above `warning`,
else normal. The fill width is set through the style object (CSSOM, allowed by the content security
policy). `ResourcesBlock` (`src/modules/dashboard/ResourcesBlock.tsx`) shows CPU (with the share of this
application and the core count), memory (in bytes and application memory), temperature (with the
throttling state only when the platform reports it) and storage (task 033: one meter per volume with the available and total space, and the list of the space used per category, with an estimate labelled and a missing directory shown as "—"; `formatBytes` in `src/components/bytes.ts` writes sizes with binary units). The thresholds
come from the backend (`thresholds` of each measurement), never from constants in the interface; the
temperature scale is 100 °C or the error threshold, whichever is larger. Tests:
`src/components/meter.test.tsx`, `src/components/bytes.test.ts`, `src/modules/dashboard/resources.test.tsx`.

## Configuration module

Task 034. `ConfigurationPage` (`src/modules/configuration/`) reads the schema (`GET /api/v1/config/schema`)
and the document (`GET /api/v1/config`) and shows one page per section in a `SectionNav`; a section with no
field says `Not Implemented`. `SectionForm` generates the controls from the metadata: switch for a
boolean, select for an enumeration, text for a path, address or whole number (the server owns the range);
each shows its translated label and description, the range and unit, the flags *Needs a restart* and
*Affects the reception*, and a *Default* button. No option is typed as code
([ADR-018](../architecture/decisions/ADR-018-no-code-in-the-interface.md)), task 203: `editorOf` (in
`fieldModel.ts`) picks the editor from the kind and the `items` metadata — a `ListEditor` for the network
and host lists, a `KeyValueTable` for the profile overrides (parameter select from
`GET /api/v1/system/platform`, a whole number or an on/off select, with the unit, the range, *a power of
two* and the profile value), the satellite selection (pipeline and profile selects from
`GET /api/v1/satellites`) and the frequency overrides (profile then transmission selects, a
`FrequencyInput` in MHz or kHz stored in hertz, the verified frequency and *Use the verified frequency*).
`StructuredField.tsx` (`ListField`, `MapField`, `useChoiceData`) reads each choice list once per section and
shows the loading indicator or the error block with a retry while it is not available; a stored value that
no list has stays selectable, marked *(not available)*. A list or map field is a `fieldset` (`Field`
`group`) and does not repeat the option's range and unit (the rows show their own). `fieldModel.ts` keeps
the drafts as rows and only refuses an empty row, a missing or repeated key, a value that is not a whole
number or a frequency, each on its row. There is no JSON text area any more (task 207 removed the last one, with
`parseObject` and `configuration.badJson`): a field the server did not describe is shown as unavailable with its
stored value kept, and a test over the backend schema sample asserts that none is. The playback files are edited
in the Receivers screen (task 328; the editor of Configuration → SDR, `PlaybackFilesEditor`, task 206, was removed):
each declared file is a receiver with a form whose formats, ranges and
limits are read from the `options` of the field metadata (`playbackFiles.ts` keeps the rows and the checks of a
row; a server of metadata version 2 or less sends no `options`, and the field is then shown as unavailable). The
row checks only refuse an empty or repeated name, an empty path and a missing number; the problems of the server
are placed on the control by their path (`<name>.sampleRate`). Tests: `playbackFiles.test.tsx` (model and the link of Configuration → SDR), `sdrManager.test.tsx` (the screen).

Save flow: shape check, `POST /config/validate` (problems shown next to each field, translated by code with
the parameters of the rule; `locateProblem` puts `option[index]` on that list row and `option.<key>` on the
map row with that key — the server cuts keys at 64 characters — and anything else of a field on the field),
confirmation when a changed
option `affectsReception`, `PUT /config/sections/{section}` with `If-Match: "<revision>"`, a toast, and the
list of saved options that need a restart. A `409` shows that someone saved meanwhile and offers to load
the current configuration; nothing is merged silently. Saving `interface.language` switches the language
at once; `useServerLanguage` (in `AppLayout`) takes the server language when the browser has no choice of
its own. Since task 254 the interface mode decides the sections listed and the options shown
([../frontend/simple-forms.md](../frontend/simple-forms.md)); the *Interface* section holds the *Advanced mode*
switch. Tests: `interfaceMode.test.tsx` (Simple and Advanced lists, hidden options saved unchanged, a problem shows a
hidden option, the deep-link banner, accessibility of both modes in both themes). The restart button appears only when `GET /api/v1/system/restart` says it is available, behind a
confirmation. Translation keys: `configuration.*`, `configLabel.<section>.<option>`,
`config.<section>.<option>` (the `descriptionKey` of the metadata), `configuration.parse.*`,
`configuration.structured.*` and `configIssue.*`. Tests: `src/modules/configuration/configuration.test.tsx`,
`structuredFields.test.tsx` (round trip of every converted field against the parsers of the previous text
editors, the guard that no field is unavailable, the choice states, rows, server problems by row, accessibility of the
Network, Processing and Satellites sections in both themes) over the shared samples `config-schema.json`,
`system-platform.json` and `satellites-list.json`.

**Since task 330** the receptions are edited in the Pipeline Manager, a collection screen
([layout styles](../frontend/layout-styles.md#pipeline-manager-task-330)): `PipelineInstancesEditor` was removed, its dialog is
`ReceptionDialog` (*New reception* and *Duplicate*), and Configuration no longer lists a Pipelines section (owner correction 2026-12-24). The paragraph
below describes the form, which is unchanged.

**Since task 339** the retention policies are the module *Retention Policies* (`src/modules/retention-policies/`:
`RetentionPoliciesPage`, `policySettings.ts`, `RetentionDialogs.tsx`), a collection screen
([layout styles](../frontend/layout-styles.md#retention-policies-task-339)): `RetentionPanel` was removed, Configuration → Storage
shows one sentence with a link (`RetentionMoved`), and `APPLICATION_RETENTION` moved to `applicationRetention.ts`. The editor
(`RetentionPolicyForm`), its model (`retentionModel.ts`), the lists (`useRetentionChoices`) and the Simple panel stay in
`src/modules/configuration/`. Texts: groups `retention` and `retentionPolicies`. Tests: `retention.test.tsx` and
`retentionForm.test.tsx` (the former panel tests on the screen), `retentionPolicies.test.tsx` (the four styles, the Settings
section, both languages).

**Since task 340** the rules of the automatic enhanced products are the module *Enhanced Product Rules*
(`src/modules/enhanced-product-rules/`: `EnhancedProductRulesPage`, `ruleModel.ts` with the editor model moved from the panel
(`buildRule`, `formOf`, `utcOf`) and the Settings groups, `RuleDialogs.tsx` with the *New rule* editor, the back-fill dialog and
`BackfillProgress`), a collection screen ([layout styles](../frontend/layout-styles.md#enhanced-product-rules-task-340)).
`EnhancedProductsPanel` of Configuration → Images keeps the state, the counters and the back-fill progress and links to the screen.
Texts: groups `enhancedProducts` and `enhancedProductRules`. Tests: `enhancedProducts.test.tsx` (the panel, and the former panel
tests on the screen), `enhancedProductRules.test.tsx` (the four styles, the Settings section, the model, both languages); fixtures
in `rulesFakes.ts`.

**Pipeline instance editor (task 207).** `PipelineInstancesEditor` and `PipelineInstanceForm` (`src/modules/configuration/`)
edit `pipelines.instances` as a table and a guided form ([components](../frontend/components.md)); `pipelineInstances.ts`
keeps the rows and their checks and `fieldModel.ts` the `pipelineInstances` editor kind. Plugin, pipeline, source,
satellite and parameters come from `GET /api/v1/plugins`, `/plugins/{id}` (whose stages carry the parameter descriptors,
[swr-api.md](swr-api.md#plugins)), `/sdr/devices`, `/satellites` and `/pipelines` (the state that refuses removing a running
instance); the declared playback files come from the document being edited. The parameters reuse `ParameterFields` with a
*Reset to default* per parameter; a stage whose descriptors are `null` says so and keeps its defaults. *New reception* on
the Pipeline Manager opens `/configuration?section=pipelines&new=reception` (`ConfigurationRoute` in `app/routes.tsx` reads
it once). Translation keys: `configuration.instances.*`, `configuration.parse.*` (instance reasons) and `pipelines.newReception`,
`pipelines.resetToDefault`. Tests: `src/modules/configuration/pipelineInstances.test.tsx` (the model; creating a GOES HRIT-like
reception from lists with the saved JSON compared; dependent selects reset on a plugin change; descriptor validation; reset to
default; unknown stage parameters; running instance refused removal; duplicate; server problems on their controls; the error
state; accessibility in both themes) over mocked endpoints and the shared sample `config-schema.json`. Verified in a browser
against the real station on a scratch configuration (see the execution log of task 207).

**Applied when saved (task 232).** The station applies a saved `pipelines.instances` without a restart
([swr-pipeline.md](swr-pipeline.md#applying-a-saved-list)): the form's hint (`configuration.instances.appliesWhenSaved`)
and the remove confirmation say so, and a row whose instance reports `restartNeeded` shows the *Restart needed* badge
beside its state. The Pipeline Manager shows the same badge in the list and an attention alert
(`pipelines.restartNeeded`, `pipelines.restartNeededText`) in the detail; the detail is read again when the flag changes.
`restartNeeded` is optional in `PipelineSummary` (absent from an older server) and checked as a boolean by
`isPipelineList`. Tests: `pipelineInstances.test.tsx` (the badge on the marked row only; the hint says a save applies at
once and no longer mentions a restart; the remove text) and `pipelineManager.test.tsx` (the guard; the badge and the
alert on the marked instance only).

## Satellite Manager module

Task 165. `SatelliteManagerPage` (`src/modules/satellite-manager/`) reads `GET /api/v1/satellites` and shows the
active satellite of each pipeline (a configured selection, or the first-use suggestion marked as not
applied), the profiles as the items of a collection screen since task 329 (`satelliteDescription.tsx`: status as the
state, *Active* or *Suggested*, *Synthetic example, not real data*) and, for the chosen profile, its sections Overview,
Transmissions and Receptions: the operator, version, orbit and
status with the **source and verification date of every verified value**, and a table of transmissions
with the frequency in effect (an operator override is badged and shows the verified value next to it).
**Select as active satellite** sends `PUT /api/v1/satellites/selection/default` with the revision of the
list; a `409` offers to load the current state, a satellite that is not transmitting raises an attention
alert with its status, other failures show the translated reason. Profile files that were not accepted and
overrides that match nothing are listed in alerts. With no profile the screen is the empty state *No
satellite profiles are included in this version*: nothing is simulated. The Configuration page edits the
two satellite options with selects and a frequency input ([Configuration module](#configuration-module));
the SDR device entries (`sdrDevices`, task 205) and the declared raw playback files (`sdrPlaybackFiles`, task 206) have their own editors; the pipeline instances (`pipelineInstances`) have theirs (task 207, below), every rule other than the shape being the server's. Translation keys: `satellites.*`, the labels and descriptions of the two options and
`errors.satellite.*`; both languages have the same keys (tested). Tests:
`src/modules/satellite-manager/satelliteManager.test.tsx`, `src/modules/configuration/structuredFields.test.tsx`;
the API samples are the shared ones of `tests/data/api/`.

## Plugin Manager module

Task 164; a collection screen since task 325 ([layout-styles.md](../frontend/layout-styles.md)).
`PluginManagerPage` (`src/modules/plugin-manager/`) reads `GET /api/v1/plugins` and builds a screen
description (`pluginDescription.tsx`) drawn by `CollectionScreen`: one row per registered plugin, valid or
not, with name, protocol · version and its standard state (`Available`, `Running`, `Error` with its first
reason, `Unsupported`; the state name is never translated), and the plugin contract of the server in the
page subtitle. The chosen plugin (`/plugin-manager/<plugin>/<section>`, the first one by default) is read
from `GET /api/v1/plugins/{id}` and shown in four sections: *Overview* (description, reasons, identifier,
version, protocol, hardware requirements, dependencies, compatibility: contract versions in the mono font,
the validated platforms or *Not validated on any platform yet*), *Capabilities* (supported satellites,
capabilities, output formats as chips), *Settings* (the declared configuration parameters with default,
unit, type and limits, live or restart; read only: each pipeline instance sets its own) and *Pipeline*
(the stages of each declared pipeline with their port kinds, and its links with their capacity). A plugin
whose metadata was refused has only *Overview* with its reasons; a plugin without an identifier gets the
route id `unnamed-<position>` and shows its reasons. Each reason shows a translated summary of its code
(`plugins.reason.*`), the field, and the technical text in English. With no plugin the screen is the empty
state *No plugins are included in this version*: nothing is listed for demonstration. Loading and errors
use `LoadingIndicator` and `ErrorBlock` (with retry). Translation keys: `plugins.*` and `errors.plugin.*`;
both languages have the same keys (tested). Styles: `src/styles/components/plugins.css` (tokens only).
Tests: `src/modules/plugin-manager/pluginManager.test.tsx` (guards on the shared samples, list, the
address of a plugin and section, refused plugin, plugin without identifier, every former field in its
section, unknown plugin or section, each state, empty state, list and detail errors, Brazilian Portuguese,
key parity, accessibility in both themes with and without plugins).

## SDR Manager module (Receivers)

A collection screen since task 327 ([layout-styles.md](../frontend/layout-styles.md#receivers-task-327)):
`/sdr-manager/<receiver>/<section>`. `SdrManagerPage` (`src/modules/sdr-manager/`) reads the device list
(`useSdrDevices`, with the `sdr.devices` channel), the configuration (`GET /api/v1/config` and its schema,
only with `config.view`) and, for the chosen receiver, its capabilities and its status (`sdr.status`
channel). The sections are built by `receiverSections.tsx` (Overview, Capabilities, History),
`receiverSettings.ts` (the Settings groups, the save mapping and the placement of the server's problems)
and `ControlsCard.tsx` (the live controls, drawn without a card of its own); `connectionHistory.ts` keeps
the connection changes seen meanwhile. The per-item save is shared with Configuration (`useItemSave.tsx`).
The services (`services.ts`) add to the device control `getConfig`, `getConfigSchema`,
`validateConfigSection`, `saveConfigSection`, `testRemoteSource`, `getPlugins` and `getPlugin`.
Translation keys: `sdrManager.*`, `receivers.*` and the `sdr.*` keys of the receiver dialog. Tests:
`sdrManager.test.tsx` (list, sections, live controls, Bias-T, owner pipeline, remote sources, settings in
groups with the save and its confirmation, a refusal on its field, the Simple mode, the gain modes, a
configured receiver not detected, remove, history, levels style, accessibility, Brazilian Portuguese),
`receiverSettings.test.ts` (one fixture per driver kind, modes, facts, checks, save mapping, problems),
`connectionHistory.test.ts`, and the browser tests `e2e/sdr-manager.spec.ts` and `e2e/remote-sources.spec.ts`.

## Spectrum Analyzer module

Task 049. `SpectrumPage` (`src/modules/spectrum/`) takes `services` (`{ api, socket }`, the application's by
default). It lists the detected devices (`useSdrDevices`, the `sdr.devices` channel) and shows, for the chosen one
(the first that is already open, else the first), the card that fits its state: **Connect** for a device that is
not open (`POST .../connect`), the **first configuration** for an open device that was never configured (the
settings request needs the frequency, the sample rate and the gain together: the operator gives the frequency and
`firstConfig.ts` chooses the sample rate nearest 2.4 MS/s and a modest gain in the form the device supports, from
its capabilities), and the analyzer. The status comes from `useDeviceStatus` (`GET .../status`, the `sdr.status`
channel, read again when the life cycle changes).

The analyzer (`AnalyzerCard`) draws the frames of `useSpectrumStream`, which subscribes to the binary
`spectrum.frames` channel (width 1 024) only while the screen is not paused and the page is visible, keeps the
newest frame in a ref and refreshes the readout (state, center, span, frame rate, peak level) twice a second, so
React does not render once per frame. Controls: the center frequency (`FrequencyInput`, checked against the
capabilities; **Tune** sends `PUT .../settings` with `frequencyHz`; refused with the owner named when a pipeline
reads the device), the FFT size (powers of two within the platform profile), the window and the update rate
(`PUT .../spectrum`, shared by every viewer of the device and not persisted), the reference level and range of the
plot (local to the screen) and **Pause** / **Resume** (pausing releases the subscription; the last frame stays).
Server refusals are translated by code (`errors.device.*`, `errors.sdr.*`, `errors.dsp.*`, `errors.api.*`).

**Clipping.** Neither the frames nor the device status carry an overload count, so the warning is an estimate from
the spectrum: a frame whose strongest bin is at or above -3 dBFS (`NEAR_FULL_SCALE_DB`) shows the *Close to full
scale* badge and a *Possible overload* alert that says it is an estimate. A device overload indicator needs a
backend field and is recorded in the task log.

**Socket client.** `SocketClient.subscribeSpectrum(subscription, subscriber)` asks for the channel with its
`params`, sets `binaryType = 'arraybuffer'`, takes the `binaryId` from `subscribed`, decodes the binary messages of
that id (`api/spectrumFrame.ts`, format version 1 of [swr-api.md](swr-api.md#spectrum-frames); a damaged or
foreign frame is dropped) and asks again after a reconnection. The server allows one spectrum subscription per
connection, so a new call replaces the previous one. The frame's bins are a view of the received message.

Types, guards and client functions: `getSdrDeviceStatus`, `connectSdrDevice`, `changeSdrSettings`, `getSpectrum`,
`changeSpectrum` (the `sdr.status` channel is `SDR_STATUS_CHANNEL`). Translation keys: `spectrum.*` and the error
codes above; both languages have the same keys (tested). Styles: `src/styles/components/spectrum.css` and the
`--spectrum-*` tokens. Tests: `src/api/spectrumFrame.test.ts`, `spectrumSocket.test.ts`, `spectrumApi.test.ts`,
`src/components/spectrumPlot.test.ts` (axis mapping, ticks, a tone drawn at the x of its frequency and following
the center), `src/modules/spectrum/spectrum.test.tsx` (screen, controls, pause, hidden tab, clipping, refusals,
both languages, accessibility in both themes) and the end-to-end `e2e/spectrum.spec.ts` (the simulated receiver
through the real binary: connect, first configuration, live spectrum, the tone at 137.125 MHz before and after a
retune, pause, phone width). The end-to-end support can write the configuration file of the server it starts
(`test.use({ serverConfig })`). User description: [../user-guide/spectrum-waterfall.md](../user-guide/spectrum-waterfall.md).

**Waterfall (task 050).** The waterfall is a card of the same screen, fed by the one spectrum subscription:
`useSpectrumStream` takes an optional `onFrame` listener (kept in a ref, so changing it never resubscribes) that
`AnalyzerCard` uses to push every frame into a `WaterfallHistory`. Since task 271 there is no `/waterfall` menu entry: the
route redirects to the analyzer, which already shows the waterfall (a second page with its own subscription would be refused, one per connection).
Component and rules: [../frontend/components.md](../frontend/components.md#waterfall-task-050). Translation keys
`spectrum.waterfall.*`. Tests: `src/components/waterfallPlot.test.ts` (color maps, history bound and row rate,
zoom mapping, painting), the waterfall block of `src/modules/spectrum/spectrum.test.tsx` (shared subscription,
pause and resume, bounds, controls, both languages) and the end-to-end `e2e/spectrum.spec.ts` (the tone of the
simulated receiver at its frequency in the image). The left margin of the plots grew from 52 to 62 px to fit the
clock times of the time scale.

**Desktop-receiver layout (task 276).** `AnalyzerCard` is one card with the spectrum above the waterfall
(`.spectrum-stack`), a toolbar (the inline tuner, or the frequency in large figures while a reception owns the
receiver; zoom and position; *Pause*, *Auto scale*, *Display*, *Receiver*), the readout (with the noise floor) and,
below, only `MarkersCard`, `QualityCard` and the constellation. `DisplayDialog` (tabs Spectrum, Waterfall, Analysis
with the FFT settings and `AverageCard`, Peak hold with `PeakHoldCard`) and `ReceiverDialog` (frequency, read-only
while owned, and `GainCard`) hold the options. `displaySettings.ts` keeps the display choices in `localStorage`
(`swr.spectrum.display.v1`, every field validated on load, a browser that keeps nothing still works) and computes
`autoScale` (applied once on the first frame until the operator chooses a scale). `runningReceptionOf` (`markers.ts`)
finds the reception of the device (the instance the device names as owner, in any state, else a running instance
of the device; `usePipelines`, so `getPipelines` joined the services) and gives its satellite and downlink markers.
`GainCard` keeps the controls enabled while owned when `owner.liveSettings` lists `gain` or `agc` (ADR-029).
`MarkerOverlay` turns a press that moves 4 px into a drag (`onDrag`, hertz moved), which retunes to a whole
kilohertz through `PlotView.setPan` (the plots follow the pointer until a frame of the new center arrives, at most
3 s) or, while owned and zoomed, moves the zoom; the click that ends a drag places no marker. The frequency strip
under the spectrum tunes to the frequency clicked. Tests: `spectrumSmoothing.test.ts` (smoother, palettes, view),
`displaySettings.test.ts`, `waterfallPlot.test.ts` (scrolling, line height, strongest bin), `markers.test.ts`
(reception) and the screen tests (dialogs, drag and strip tuning, lock, live gain, level axis, auto scale).

## Antenna Alignment module (task 107)

`src/modules/antenna-alignment/`: `PointingPage`, `PointingSummary`, `pointingModel.ts`, `pointingText.ts` (task 113: the Pointing tab. It reads the configuration (the target and the antenna), `GET /api/v1/antenna/orbital` (the tracked satellites for the viewing-only select), `GET /api/v1/satellites` (the first frequency of the profile, for the beamwidth estimate, which reuses `estimateBeamwidthDeg`) and `GET /api/v1/antenna/pointing`; it never reads or shows `antenna.station`; the select saves nothing; errors are translated by code (`errors.pointing.*`) with a button to the Station, Satellite or Orbit tab where that is the cure; an optional UTC time, *Refresh* and an *Update every 10 seconds* switch (off by default, skipped while the document is hidden, stopped when the tab is left); the summary dialog prints through `window.print()` with `@media print` rules in `alignment.css` and copies as text, with a message when the clipboard is not available. Tests: `pointingPage.test.tsx`, `src/api/pointing.test.ts`, `src/components/indicators.test.tsx`), `AntennaAlignmentPage` (tabs *Station*, *Antenna*, *Satellite*, *Orbit*, *Pointing*, *Passes* (task 208), *Phone*, *Signal*, *Assistant* (task 115, below)), `PassesPage`, `PassSkyPlot` and `passesModel.ts` (task 208: the Passes tab. It reads only `GET /api/v1/antenna/passes`, every satellite first, then one when chosen (the filter list keeps every satellite seen), with an optional minimum elevation and an optional Doppler frequency in MHz; a countdown to the next rise or the set of the pass in progress, redrawn every second while the tab is mounted; the satellites with their status and the age of their elements (the standard `Warning` state when old); the passes table in the browser's local time; the sky plot of the chosen pass with its rise, highest point and set; every value labelled as an estimate; errors translated by code (`errors.passes.*`) with a button to the Station tab. Tests: `passesPage.test.tsx`), `OrbitPage`, `OrbitUpload`, `OrbitSatellites`, `OrbitReports` and `orbitModel.ts` (task 110: the Orbit tab. It loads the configuration and `GET /api/v1/antenna/orbital`; the switch saves `antenna.orbitalData.enabled` with the whole `antenna` section kept as stored and the other keys of the option kept; *Refresh now* is disabled with its reason while the fetch is off, unsupported or running, and a running refresh re-reads the overview every 3 s; the upload reads the file in the browser, picks `omm-json` for `.json` and `tle` otherwise and refuses over 60 KiB before any request; each satellite shows its age next to the epoch, `Fresh` or the standard `Warning` state, an `Error` state for an invalid stored set, the original text, *Position now* with an optional UTC time and a confirmed delete; errors are translated by code (`errors.orbital.*`, English and Brazilian Portuguese). Tests: `orbitPage.test.tsx`, `src/api/orbital.test.ts`), `SatellitePage` (task 109: it loads the configuration and `GET /api/v1/satellites`, lists the built-in profiles and the operator satellites as cards, saves the target and the operator satellites in `antenna.pointing` with the whole `antenna` section kept as stored, and flags a selected satellite that is below the horizon or not transmitting), `satelliteModel.ts` (candidates, the form to the stored object with the limits of the server, `geostationaryElevationDeg` on a spherical Earth with the station altitude ignored, and `visibilityOf`; tests in `satellitePage.test.tsx`), `AntennaPage` (task 108: the antenna form and the front-end chain; it saves the whole `antenna` section with the station kept as stored, shows the beamwidth of a dish labelled *Estimate* for a frequency typed on the page), `antennaModel.ts` (the form to the `antenna.antenna` object with the limits of the server and `estimateBeamwidthDeg`; tests in `antennaPage.test.tsx`), `StationPage` (the registration form: it loads `GET /api/v1/config`, and saves the whole `antenna` section with `PUT /api/v1/config/sections/antenna` and the revision it loaded; a conflict asks to reload, a
problem of the server is shown at its field with the translated code; removing the station asks for a confirmation), `stationModel.ts` (the form to the `antenna.station` object with the limits of the server, an
empty form saves `{}`, one coordinate without the other is refused) and `dms.ts` (degrees, minutes and seconds: `formatDms` and `parseCoordinate`, which refuses text that is not a coordinate of the axis and never
guesses). **Browser geolocation** is an explicit action (*Use this device's location*): nothing asks the browser for a position until the button is pressed, the values only fill the form, and a refusal or a
browser without the service is said in words. The page takes its location service as a property so tests use a fake one. Tests: `dms.test.ts`, `stationPage.test.tsx` (model, save, wrong values, removal,
conflict, geolocation, Brazilian Portuguese, `axe` in both themes).

**Signal page (task 114).** `SignalPage` (mounted only while its tab is shown, so nothing is read once it is left): the receiver and band selection (`BandCard`: the downlink of the selected profile or a typed Task 271: `BandCard` reads the pipelines (`usePipelines`) and, while one runs on the receiver, selects once the downlink of its satellite profile (`runningBandOf` in `runningBand.ts`: the first transmission at its effective frequency, 100 kHz wide, because a profile names the frequency and not the width) and shows no form; with no reception running the choice lists the downlinks of every real profile (`allProfileMarkers`) and the typed frequency, and a spectrum estimate that has no value shows a standard state (`Initializing`, `Stopped` or `Not Implemented`) with the reason.
frequency and width, through `PUT /api/v1/sdr/devices/{id}/signal-quality`), the readout (`Readout`: the SNR of the spectrum estimate with its level, trend, best value of the session and channel power, labelled
*Calculated estimate*; the decoder values labelled *Estimate*, with a synchronization state from the growth of the frame counter between two different monitor samples of it: `lockAfter` keeps the verdict over readings that repeat a sample, because the page polls faster than the monitor samples the pipeline metrics, task 264), the history chart of the SNR and the opt-in tone (`alignmentTone.ts`, a sine
oscillator started by the switch itself, 200 to 1 200 Hz over 0 to 30 dB, silence for no value). `useAlignmentSignal` reads `GET /api/v1/antenna/alignment/signal` at the interval the answer names, stops when the
page is hidden or closed, backs off when a reading fails and keeps the spectrum measuring with a `spectrum.frames` subscription of 16 bins and 4 frames a second whose frames it ignores. `signal.ts` holds the pure
logic (trend with a 0.5 dB threshold over the latest values against the ones before, best value, history limit of 300, tone pitch, synchronization). `AlignmentLog` records, lists, compares (two entries, the second
minus the first, a missing value is not compared) and deletes (after a confirmation) the entries of the alignment log; the positions are the operator's, the readings are the server's. Contract:
[swr-api.md](swr-api.md#antenna-alignment).

**Alignment assistant (task 115).** The *Assistant* tab (`AlignmentAssistant`, mounted only while shown) is the eight steps of `docs/requirements/antenna.md` over the pages of the earlier tasks, with no logic of
their own: step 4 embeds `PointingPage` (new optional `satellite` prop, the first satellite shown) and step 5 `SignalPage` (new `hideLog` prop, because the log has its own step), step 6 embeds `AlignmentLog` (new
`defaultSatellite` prop) and the phone pages are opened through `onOpenTab` / `onOpenField` (the field mode is `SignalPage`'s `initialField`). On a screen of 640 px or less (`matchMedia`, or the `compact` prop) steps 4 and
5 open the Phone page and the field mode instead of embedding the wide pages. **Place:** `GET`, `PUT` and `DELETE /api/v1/antenna/alignment/assistant` keep the step, the satellite and the start and completion
times (migration 16); every move calls `PUT`, a refused save is shown and the steps keep moving, and an account without `antenna.manage` moves locally and nothing is saved or recorded. `assistantModel.ts` is the pure
part: the step ids, the quality of an entry (`scoreOf`: the decoder error rate as Viterbi corrections per frame, else the spectrum SNR, with `decoderPercent` and `spectrumPercent` shared with `fieldQuality.ts`; no
reading, no score), the positions of the session (`sessionEntries`: the chosen satellite, recorded since the session started, not the assistant's summaries), the best (`bestOf`: highest score, most recent of equals,
never an entry with no score) and the checks (`stationCheck`, `pointingChecks`, `receiverChecks`: states `ok`, `info`, `warning` and `blocked`, each written in words). A blocked pointing step (no station, no pointing,
a satellite below the horizon or the mask) disables *Next* and says why. `AssistantChecks.tsx` reads the receivers, the status of the open one and the alignment signal (all `GET`) for the receiver checks; it never
changes the receiver, the gain or the Bias-T. Step 6 shows `LiveQuality` (`AssistantLive.tsx`): the server takes the spectrum reading of an entry only while somebody watches the device, so it keeps the spectrum measuring with the same subscription as the Signal page (`useAlignmentSignal`) and shows the quality the entry would get, or says it would have none. The completion summary is an alignment log entry whose notes start with `[assistant]`, sent without a device so it carries no reading of its own. Tests:
`assistantModel.test.ts`, `alignmentAssistant.test.tsx`, `src/api/alignmentAssistant.test.ts`, the browser test `e2e/antenna-assistant.spec.ts` (the real binary and the simulated receiver, Edge; no IQ playback) and the contract tests of `swr-api` and `swr-storage`. Not seen on a phone.

**Phone coarse alignment (task 259; screen rebuilt after the mockup in task 272).** The first card of the tab is the screen of mockups/antenna-alignment-phone.html: the satellite, `HeadingDial` (the fixed pointer of the heading and the target needle on the turning dial, with the tolerance band and the turn arc), the target azimuth (magnetic, large; the true azimuth and the declination used beside it), `TiltGauge`, the target elevation beside the current tilt with the *Raise*/*Lower* instruction, the state of the sensors as a standard state badge (`Running`, `Stopped`, `Initializing`, `Unsupported`) and the actions (*Start sensors*, *Calibrate phone* and *Check my location*, which move the focus to the calibration and location cards below, and *Go to signal*); a station without a position shows a `Stopped` state and no target. The *Phone* tab (`PhoneAlignment`, mounted only while shown, so the sensors and the screen lock run only while it is open) reads the configuration, the tracked satellites, the profiles and
`GET /api/v1/antenna/pointing`, as the Pointing tab does, and adds no server API. Parts: `PhoneLocation` (the browser geolocation behind `PositionService`; a detected position lives in component state only, is shown with its accuracy
and is saved as `antenna.station` (the other station fields are kept) only after *Use as my station*, with the revision of the document; the failures are `denied`, `unavailable`, `timeout`, `insecure` and `unsupported`, each with its text),
`PhoneOrbit` (the age of the elements, the labelled fall-back to the nominal longitude, and *Update orbital data* = `POST /api/v1/antenna/orbital/refresh`, blocked with the reason of the Orbit page when the build has no HTTP client,
the operator has not enabled the network or a refresh runs, with a button to the Orbit tab for the file upload) and `PhoneCalibrationCard`. Sensors: `phoneSources.ts` has the two browser adapters behind interfaces
(`OrientationSource`: `deviceorientationabsolute` first, then `deviceorientation` with the iOS `webkitCompassHeading` and `webkitCompassAccuracy`, at most 10 readings a second, the permission asked only by `requestPermission` from a click;
`PositionService`), `useOrientation` is the state machine (`insecure`, `unsupported`, `idle`, `requesting`, `denied`, `waiting`, `live`, `noData` after 3 s without a reading) and `phoneSensors.ts` holds the maths with no browser
API: the heading and the elevation of the chosen **edge** of the phone from the W3C rotation (Z alpha, X beta, Y gamma, applied to the edge vector; no heading within 5 degrees of the vertical), the **filter** (`HeadingFilter`: an
exponential moving average of the unit vector with a weight of 0.25 per reading, so 359 and 1 average to 0; `ValueFilter` the same for the tilt), `shortestTurn`, the guidance (`turnGuidance`, `tiltGuidance`), the compass quality from the
reported accuracy (up to 15 degrees good, up to 30 fair, above poor; none reported is *unknown* and never guessed) and the calibration kept in `localStorage` under `swr.antenna.phoneCalibration` (edge, tilt zero, a declination typed
here; every access is in `try`/`catch`, nothing is sent). The magnetic target is the server's when the configuration has a declination, otherwise the true azimuth minus the declination typed in the browser, labelled. The tolerance is half
the beamwidth estimate of the Pointing page, or 3 degrees labelled as a default. The wake lock moved from `FieldSignal` to `useWakeLock.ts`, shared by both. Tests: `phoneSensors.test.ts`, `phoneSources.test.ts`, `phoneAlignment.test.tsx`.
Not run on a real phone: the iOS heading, the Android absolute heading and the behaviour near a dish are unverified.

**Full-screen Point view (task 334).** `AntennaAlignmentPage` renders `PointField` alone, over the module, when the *Full screen* button of the Phone tab is pressed; the shell (`FieldView`, `FieldSheet`, `useFieldSession`), the model shared with the tab (`phonePointing`) and the specification are in [../frontend/layout-styles.md](../frontend/layout-styles.md#full-screen-field-modes-phone).

**Field mode (task 260).** A view of the Signal page (*Field mode*, back with *Full page*; `SignalPage` takes `initialField` to open in it) for a phone in one hand. Its styles (`alignment.css`) use the root class `.field-mode` and `.field-mode-label`, never `.field` or `.field-label`, which belong to the shared form component `Field` (task 265: the shared names had centred and capped every form). The shared button row `.form-actions` wraps, and a button alone wider than the line breaks its label. `FieldSignal` shows the quality score of
`fieldQuality.ts` very large with its word and a bar (a `meter` with the thresholds marked), the Viterbi figure (`viterbiPerFrame`: the decoder's channel error rate times the 16 384 channel symbols of a GOES
HRIT frame, as Goestools counts it; goal below 500) and the spectrum SNR, each with its source; trend (threshold 2 points) and best of the session over the scores; *Record position* (the server stores the
gain with the entry); opt-in tone (200 to 1 200 Hz over 0 to 100 %) and vibration (a pulse when the word improves), both off; the screen kept on with the Screen Wake Lock API (asked again when the page
returns to the front, said in words when the browser cannot or refuses); thresholds of the words kept in this browser (`localStorage`, defaults 35, 65, 90). It reuses the readings of the page
(`useAlignmentSignal`), so the field mode adds no polling. A chosen receiver that is not open (lifecycle other than `connected` or `streaming`) scores 0 % with the source
*The receiver is not open* and shows no Viterbi figure, whatever the decoder last held (task 301).

**Full-screen Signal mode (task 335).** The field mode is drawn in the shell of the full-screen view (`FieldView`; [../frontend/layout-styles.md](../frontend/layout-styles.md#implementation-of-signal-task-335)): `FieldSignal` is its content, `FieldGauge.tsx` has the arc gauge and the line of the last minute, the gain, the record button and the refusals are in the dock, and the tone, vibration, stage choice, AGC and Bias-T switches and thresholds are in `FieldSheet`. `SignalPage` shows it from the first render (`FieldSignalWaiting` while the receivers load), takes `onOpenPoint`, and `AntennaAlignmentPage` swaps it with `PointField`. The testids of the earlier field mode are kept; the switches and the thresholds moved into the sheet.

Score (`qualityOf`): with a decoder, 100 % at 100 Viterbi corrections per frame or fewer down to 0 % at 2 000, held below *fair* while the decoder does not synchronize; otherwise the spectrum SNR, 0 % at
0 dB to 100 % at 15 dB; otherwise no score. It is an indicator, not a calibrated measurement, and the page says so and names the source.

**Live gain.** `liveGain.ts` derives the control from the capabilities of the open device and the gain it reports as applied: the overall gain, one named stage (in dB or as an index; a choice when the
receiver applies several) or the index of a preset, with its minimum, maximum and step. `nextValue` moves to the next value the receiver accepts (the neighbour in a list, the next point of a stepped
range, 1 dB on a continuous range without a declared step, stated on screen) and is `null` at a limit. Locks, each with its reason and where to change it: no receiver, not open, capabilities unknown, no
settable gain, never configured, AGC on, streaming with a driver that does not accept a gain change while streaming, and a running pipeline that does not let the gain change now (task 262: the
device's `owner.liveSettings` lacks `gain`, or the server predates ADR-029). With the gain in `liveSettings` the buttons work under the pipeline and the message says the change applies to its running
reception.
`useLiveGain` sends one `PUT /api/v1/sdr/devices/{id}/settings` at a time (hold to repeat: first step at once, then after 450 ms and every 200 ms after each answer, at most five a second); the value shown
is the one the device answers with, a refusal shows the API's reason and reads the status again. Its own readings (the first read and each answer) are the authority: a push of `sdr.status` is ignored while a
command is in flight and for 2 s after a reading (the channel publishes at most once per interface interval and repeats its latest message on subscription, so it can be older than the answer).
*Restore previous* sends the gain before the latest change; *Keep this gain* keeps the applied one; otherwise leaving the field mode or the page (unmount, `pagehide`) sends the gain it opened with
back, and a page opened next waits for that restore before reading the device. The device manager saves every applied setting, so a tried gain the page could not send back (browser closed, connection
lost) stays saved; the page says so. Tests: `liveGain.test.ts`, `fieldQuality.test.ts`, `fieldSignal.test.tsx`, and the browser test `e2e/antenna-field.spec.ts` (real binary, simulated receiver).

**AGC and Bias-T switches (task 262, [ADR-029](../architecture/decisions/ADR-029-live-gain-of-a-pipeline-owned-device.md)).** `ReceiverPanel` (`FieldSignal.tsx`) is the gain panel of the
field mode and of the full Signal tab (card *Receiver gain, AGC and Bias-T*), with `ReceiverSwitches` below the gain. `liveSwitches.ts` derives each switch from the capabilities and the status:
`Unsupported` without the feature (no AGC mode, no controllable Bias-T), the state the device reports (`settings.agc`, `status.biasTee.enabled`), and the lock with its reason (not open, capabilities
unknown, never configured, a driver that refuses the change while streaming, a pipeline whose `liveSettings` lacks it). `useLiveGain` sends the switch commands on the same one-at-a-time path
(`{agc: {mode}}` with the first declared mode, `{biasTee}`), keeps the AGC it opened with and puts it back on leaving with the gain (the AGC first; with the configured AGC on no gain is sent back),
and never sends the Bias-T on its own. Switching the Bias-T on asks for the confirmation of the SDR Manager with the driver's declared limits. The SDR Manager (`ControlsCard`) keeps frequency, sample
rate, bandwidth and disconnect locked under a pipeline and unlocks the gain, AGC and Bias-T controls named in `liveSettings`; Apply is refused while the change holds a field the pipeline does not allow.
The Reception Quality screen reads `GET /api/v1/receptions/setting-changes` for its range (`settingChanges.ts`, refreshed every 30 s on Live), lists the start values and changes in words, and passes
the instants of the changes to `TimeSeriesChart` (`markers`: a dashed vertical line drawn by a uPlot draw hook). Tests: `liveSwitches.test.ts`, `liveGain.test.ts`, `fieldSignal.test.tsx` (switches,
confirmation, restore, refusal, pipeline, Brazilian Portuguese, axe in both themes), `sdrManager.test.tsx`, `receptionQuality.test.tsx`, and the browser test `e2e/antenna-live-gain.spec.ts`
(real binary, a GOES HRIT instance receiving from the simulated receiver).

## Pipeline Manager module

Task 074. `PipelineManagerPage` (`src/modules/pipeline-manager/`) takes `services` (`{ api, socket }`, the
application's by default). `usePipelines` reads `GET /api/v1/pipelines` and subscribes to the
`pipelines.state` channel (`PIPELINES_CHANNEL`, validated by `isPipelineList`); a pushed list is shown
until the next request answers, and the channel is optional: without a connection the screen works from
the requests and a note says the list refreshes after each action. The list shows one button per instance
(name, plugin / pipeline, source, satellite or *none*, autostart, the standard `StateBadge`, the reason
translated from `reason.key` or its `code` when the key is unknown, and the last error). With no instance
it is the empty state that names `pipelines.instances` in `satwebreceiver.json`; nothing is listed for
demonstration.

Since task 330 the screen is a collection screen and `PipelineDetailCard` was replaced by its sections (`instanceSections.tsx`,
`instanceSettings.ts`; [layout styles](../frontend/layout-styles.md#pipeline-manager-task-330)): the stage parameters are a group of
the Settings section, and a parameter that is not live is saved in the configuration while the instance runs (instead of being
locked) and applies at the next restart. `PipelineServices` adds the configuration, plugins, receivers and satellites endpoints;
the dashboard takes `PipelineListServices`. Tests: `pipelineManager.test.tsx` and `receptions.test.tsx` over
`src/test/pipelineFixtures.tsx` and `src/test/receptionFixtures.ts`. Before task 330, `PipelineDetailCard` read
`GET /api/v1/pipelines/{name}` and reads it again whenever the state of the
instance changes in the live list. It shows the state, the **Start**, **Stop** and **Restart** buttons
(`POST .../{command}`; all are disabled while a request runs, Start also while the instance is
`Initializing`, `Running` or `Warning`), the last error, the stage table (a stage that was never built
shows *not built yet*, never an invented name or version), one form per stage and the state history,
newest first. The forms are generated from the parameter descriptors (`ParameterFields`): a switch, a number
field with its limits, step and unit, a list or a text field with its length limit. A parameter that needs a
restart is locked and marked while the instance runs. One *Save parameters* button sends only the values
that changed in one `PUT .../parameters`; `parameters.ts` checks the limits lightly, and the server decides.
Failures go through `presentPipelineError`: the codes `pipeline.*` have texts under `errors.pipeline.*`, and
`pipeline.source_in_use` also shows the server text because it names the owner of the source.

Types, guards and client functions are in `src/api/` (`getPipelines`, `getPipeline`, `commandPipeline`,
`changePipelineParameters`). Translation keys: `pipelines.*` (including `pipelines.reason.*`) and
`errors.pipeline.*`; both languages have the same keys (tested). Styles:
`src/styles/components/pipelines.css` (tokens only). Tests:
`src/modules/pipeline-manager/pipelineManager.test.tsx` (guards on the shared samples and bad shapes, client
requests, list, reasons, states, empty and error states, channel updates and detail refresh, commands and
their failures, the parameter form for every kind, locked parameters, saving only the changes, Brazilian
Portuguese, key parity, accessibility in both themes). User description:
[../user-guide/pipeline-manager.md](../user-guide/pipeline-manager.md).

## Remote SDR sources (task 283)

[ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md). The server describes a remote source in the `remote`
part of each device of `GET /api/v1/sdr/devices` and of its status (`SdrDevice.remote`, `SdrDeviceStatus.remote` and
`readOnly`; the guards accept an older server that sends none). The screens hold no logic of the protocols.

- **Editor.** `sdr.remoteSources` is edited in the Receivers screen since task 328 (the SDR section of Configuration shows a
  link; `RemoteSourcesEditor.tsx` keeps the connection fields, `remoteSources.ts` the rows; [mode registry](../frontend/simple-forms.md)): the draft is one `RemoteSourceRow` per entry, times typed
  in seconds, the options of the protocol only (`rtltcp.biasTeeFork`, `spyserver.format`; an option this version does
  not know is kept), the identifier free only while the source is new. The row checks refuse only an empty or repeated
  identifier, an empty name or host, a port or a time that is not a number; the problems of the server (`<row>.host`)
  are put on their control. *Test connection* calls `POST /api/v1/sdr/remote-sources/{id}/test` and is offered to a
  user with `config.change` for a row equal to the saved one (the test opens the saved source). The bandwidth estimate
  (`estimateBitsPerSecond`) follows ADR-034 decision 8 and is labelled *Estimate*.
- **States.** `modules/sdr/remote.tsx` derives the one line of state from the list entry (`remoteStateOf`): a driver the
  build cannot open shows its standard state (`Not Implemented`, `Unsupported`), never *Connected*; `Reconnecting` shows
  the attempt, the failure in plain words (`remoteReasonKey` gives a busy or silent server and a lost connection their
  own texts, apart from a dongle open in another program) and a countdown. The countdown (`useCountdown`) runs on the
  interface's clock from the time announced (`nextAttemptInMs`) and starts again when the server announces another.
  The SDR Manager shows Disconnect for a reconnecting source (it cancels the reconnection) and treats the
  `device.reconnecting` answer of a Connect as the new state, not as a refusal. `RemoteLive` adds the data rate and the
  read-only notice to the detail; `ControlsCard` disables every control while `status.readOnly` and shows the server's values.
- **Dashboard and receptions.** The SDR block names the source, shows `RemoteFacts` in the state tile, the data rate and
  the read-only mark; the reception instance editor offers a remote source whether or not it has an entry in
  `sdr.devices`, with its protocol, address and state.
- **Tests.** `remoteSources.test.tsx` (model, editor, test action, axe), `sdrManager.test.tsx` and `dashboard/sdr.test.tsx`
  (states, countdown with fake timers, identity warning, read only), `pipelineInstances.test.tsx`, `api/sdr.test.ts`, and the
  browser test `e2e/remote-sources.spec.ts` (a Node stand-in for an rtl_tcp server: add, test, connect, stop, see
  *Reconnecting*, start again, see *Connected* without a click).

## Alerts module (task 316)

`src/modules/alerts/` (`AlertsPage`, `useAlerts`, `alertsModel`) and `src/layout/AlertIndicator.tsx`; the client in `src/api/alerts.ts`
(types, guards, `getAlerts`, `acknowledgeAlert`). The list reads `GET /api/v1/alerts` with the filters severity, source, state,
acknowledgment and a UTC period (50 a page) and follows `alerts.events`: every notice reads the history again, because a notice carries
no acknowledgment. The acknowledgment (`POST /api/v1/alerts/{id}/acknowledge`, only with `alerts.acknowledge`) shows who acknowledged and
when, and fires the window event `swr:alerts-changed` so the indicator counts again. The indicator reads the active alerts waiting for an
acknowledgment (up to 500, so the highest severity is exact below that) and refreshes on each notice. Both say when the live connection is
lost or refused. Source names come from the catalog (`alerts.source.*`); a name the interface does not know is shown as it is. Tests:
`alerts.test.tsx` (indicator count and severity, live arrival, permission, filters, detail, acknowledgment and its failure, no acknowledge
button without the permission, English and Brazilian Portuguese, axe).

### Rule editor (task 317)

`RulesPanel.tsx` and `rulesModel.ts` under the list. The rules and the noise settings come from `GET /api/v1/alerts/rules`
(`getAlertRules`, `revision` = configuration sequence). Every change (create, edit, enable or disable with the switch, delete, noise)
saves the whole `alerts` section with `saveConfigSection('alerts', { rules, noise }, revision)`, so the version check of the
configuration refuses a save made over a newer document (`conflict`: the rules are read again and a warning is shown). The server
validates; its messages (`issueMessage`, falling back to the server text) are shown in the form and the form stays open. The form
offers only the conditions a source accepts, the threshold with its unit and accepted range, and the duration where the condition has
one; a source this version does not read (none since task 314) would be disabled in the source list (and marked `Not Implemented` in the table). `rulesModel.ts`
mirrors `AlertSource::spec()` and `is_connected` of `swr-config` for the form only (the server remains the authority; keep both in
step). Editing needs `config.change` (the rules change with the configuration, not with `alerts.manage`); without it the table and
noise form are read-only. Tests: `rules.test.tsx` (list and `Not Implemented`, create, edit, toggle, server message for an invalid
threshold, conflict, noise with a quiet period, read-only, Brazilian Portuguese, axe). The section is saved whole, so a save reads it
first and keeps the channels.

### Delivery channels (task 318)

`ChannelsPanel.tsx`, under the rules, only with `alerts.manage` (its settings are read-only without `config.change`). The webhook
settings are saved in the `alerts` section over the rules as they are at that moment; a channel changed by someone else since it was
read is not overwritten. The secret is a password field that is emptied once stored: the page only knows whether one is set.
The test uses the saved address and shows its outcome (30 s limit); the counters and the last delivery come from
`getAlertChannels`. Tests: `channels.test.tsx`.

## Text Search module (task 379)

`frontend/src/modules/text-search/`, route `/text-search` (menu *Reception*, after Reception Quality; permission `receptions.view`; the Advanced mode,
like the reception history). It sits on the API of [task 378](swr-api.md#text-search-api-task-378) and reads every field, type, operator, enumeration
value and limit from `GET /api/v1/text-search/catalog`, so a field added to a source needs no change of the screen but its two label texts.

| File | What it holds |
|---|---|
| `textSearchApi.ts` | The types and guards of the answers, and `createTextSearchApi(client)`: the calls go through the `request` of the API client (session, time limit, cancellation, error presentation); the export is the one exception, a POST whose answer is a file, read with its own `fetch` and handed to the browser as an object URL (`saveFile`) |
| `filterTree.ts` | The pure part: the typed tree of the filter (`DraftGroup`, `DraftCondition`, values kept as typed), its reducer (add and remove with the rule *a subgroup left with no condition goes too, the root only becomes empty*; a change of field resets the operator and value unless the type is the same; a change of operator drops the values it cannot use), `toWire` and `fromWire` (the request filter, with the problems of each condition found before sending), `nodeAtPath` (the path of a server refusal to the condition), the address (`parseView`, `viewParams`), `nextSort`, `effectiveColumns`, `moveColumn` and `summarize` (the filter in words) |
| `FilterBuilder.tsx`, `ColumnChooser.tsx`, `ResultsTable.tsx`, `PageControls.tsx`, `SavedFilters.tsx`, `TextSearchExport.tsx`, `RecordDetail.tsx` | The controlled components; every control is a native, labelled one |
| `TextSearchPage.tsx` | The page: catalogue, source, builder (a draft that *Search* applies to the address), results, states and the detail |

The address holds the view: `source`, `f` (the filter in the wire form of the API, JSON), `cols`, `sort` (`field:asc,other:desc`, up to three), `size`, `page` and
`saved` (the saved filter it came from). A value that is not valid is left out, never an error. The columns of a source are also remembered in the browser
(`swr.textSearch.columns.<source>`; the address wins). The draft of the builder is not in the address until the search is run. A refused filter (`400`) keeps the draft
and marks the failing condition by the error path (`filter.children[1].value`), a busy server (`429`) says so with a retry, a source with no data shows its empty
state, and a station without the text index (`501`) shows `Not Implemented`. A stale answer never replaces a newer one (`useRequest` cancels the superseded request),
there is no polling, and the optional auto-refresh (30 s) is off until the person turns it on.

Gaps of the API found while building the screen (recorded, not worked around): there is **no route that serves the stored file** of a bulletin (`file_id` is its name),
so the detail shows the name and says when the file is gone; the sources offered are the two the catalogue lists (`bulletins`, `dcs`), and the GOES
administrative/text messages are not indexed by task 376, so no source is offered for them. The export is disabled above the 100 000 rows of the server's limit with the reason, although the
server itself would cut the file there.

Tests: `filterTree.test.ts` (reducer, request mapping, address round trip, sort and columns, summary), `textSearchApi.test.ts` (guards, calls, export), `textSearch.test.tsx`
(the screen: states, builder by mouse and keyboard, column chooser, pages, sort, detail, saved filters, export, Brazilian Portuguese, both themes with the accessibility rules).
User guide: [text-search.md](../user-guide/text-search.md).

## Dashboard

Task 023. `src/modules/dashboard/`; the route is the index route (`/`), delivered through `SCREENS` in
`src/app/routes.tsx` (a module absent from `SCREENS` keeps the `Not Implemented` page). Its registry state is
`available`. User description: [../user-guide/dashboard.md](../user-guide/dashboard.md).

- **`DashboardPage`** takes `services` (`{ api, socket }`, the application's by default) so tests pass
  typed fakes at the module boundary. It renders the page header, the *General information* card and three
  `NotImplementedBlock`s (System resources, SDR, Processing): title, the `Not Implemented` state badge and one
  sentence, with no fields, dashes, empty meters or sample values.
- **`useSystemOverview`** reads `GET /api/v1/system/info` when the screen opens (`useRequest`, cancelled when
  it is left) and subscribes to `system.status` for the state and the uptime. The newer of the two sources
  decides. The uptime is the last value received plus the whole seconds elapsed on the local clock, ticked
  every `UPTIME_TICK_MS`, and corrected at each update; the tick stops while `useConnection().stale`, so the
  uptime freezes and its value is marked outdated. After a reconnection the first event of the channel
  replaces the local count.
- **`GeneralInformation`** shows the five values with `StatTile` and `Value`: system state (`StateBadge`, the
  reason through `presentStateReason`, or a stated absence when the backend sent none), uptime
  (`hh:mm:ss`, `D d hh:mm:ss` after one day), operating system (name and version, the name alone, or "—"),
  hardware model and software version. A field absent in the response is "—" through the value component;
  the screen holds no default or literal system value.
- **Stat tile** (`StatTile`, `StatGrid`, `stat.css`, ported from the reference theme): small uppercase label,
  mono value, stripe in the role color; four columns, two below 1040 px, one below 640 px. Five tiles leave
  the fifth alone on the second row at the widest layout.
- **Loading and error**: `LoadingIndicator` while the first answer is pending, `ErrorBlock` with retry when it
  fails; the three blocks stay on the screen.
- **Text**: group `dashboard` in both catalogs.

## Touch and installable web app

Task 225; rules in [../frontend/design-system.md](../frontend/design-system.md#touch-targets-task-225) and
[../frontend/navigation.md](../frontend/navigation.md#installable-web-app).

- **Viewer gestures** (`src/components/useViewGestures.ts`, the pointer handling of task 091; `ImageViewer`
  passes its `navigation` prop to it). Touch and pen only: at "fit" a swipe (at least 60 px, under 500 ms,
  at least twice as far horizontally as vertically, one finger) calls `navigation.next` (left) or
  `navigation.previous` (right); a swipe at an end of the list does nothing, and never happens while
  zoomed in (the drag pans). Two taps within 350 ms and 40 px (each under 300 ms and 12 px) toggle fit and
  100 %; going to 100 % puts the tapped point at the center of the area. Pinch, drag and wheel are
  unchanged. `touch-action: none` stays on the image surface only (`.viewer-stage-zoom`).
- **Gallery filters** (`FilterBar`): below 880 px the criteria are in a panel opened by the **Filters**
  button; up to 560 px (`PHONE_QUERY` in `src/layout/useMediaQuery.ts`) the same button opens them in a
  `Modal`.
- **Layout styles** `e2e/layout-styles.spec.ts` (task 336): the collection screens in the four styles, both themes, 1440 x 900 and 360 x 740, and one receiver's settings saved in each style ([layout-styles.md](../frontend/layout-styles.md#tests)).
- **Text search** `e2e/text-search.spec.ts` (task 401): bulletins written in the database of the text search (`support/textIndex.ts`; the station is started again, because it reads the last identifier when it starts).
- **Public gallery** (task 401): `public-gallery.spec.ts` (layout, answers given to the browser) and, with synthetic scans of which the station makes the pictures and the animations (`support/publicGallery.ts`), `public-gallery-settings`,
  `-chips`, `-animations`, `-search` and `-watermark`. The last compares the pixels of every file served with the original; ask with `cache: 'no-store'`, because the browser keeps the pictures of the gallery for five minutes.
- **Texts on a phone** `e2e/phone-layout.spec.ts` (task 447): every module, tab of the antenna and section of the configuration at
  360 x 740, in both modes and both languages, on a station with a receiver running, images and rules. `support/layoutAudit.ts` reports a
  page wider than the screen asked for, a text wider than its button, a text past the side and two texts drawn over each other. Never compare
  with `window.innerWidth`: a phone browser widens it to fit what overflows; the tests use `window.screen.width`.
- **Audit** `e2e/mobile-layout.spec.ts`: every route of `MODULES`, both themes, 360 x 740 with touch;
  also the manifest, its icons and the page links, and the gallery and the viewer with synthetic products
  (two columns, filters dialog, swipe, double tap). Component tests of the gestures are in
  `src/components/imageViewerZoom.test.tsx`, of the dialog in `galleryFilters.test.tsx`
  (`src/test/matchMedia.ts` can simulate a screen width).
- **Fixes the audit required**: touch sizes in `touch.css`; the Satellite Manager and Plugin Manager list
  buttons take their name from their visible content (the longer "Show details of" text is now the
  `title`), and their scrollable detail tables are keyboard focusable (`tabindex="0"`).

## End-to-end tests

Task 023. Playwright (`@playwright/test` 1.65.0, ADR-004) with `@axe-core/playwright` for the accessibility
scan in a real browser, where the contrast rule runs too. Files in `frontend/e2e/`; configuration in
`frontend/playwright.config.ts`; the support code has its own `tsconfig.e2e.json` (Node and DOM types).

- **The real binary, no mocks.** `e2e/support/server.ts` starts the application once per worker with a
  temporary data directory (deleted at the end) and a free local port (`SATWEBRECEIVER_NETWORK_PORT`), waits for
  `GET /api/v1/system/info`, and stops it. The fixture in `e2e/fixtures.ts` sets `baseURL` to it.
  A worker, and so its server and data directory, is reused by the next spec file with the same options, so it keeps what the
  files before it stored. A file that writes a store or expects an empty one declares `test.use({ serverTag: '<file>' })`
  to get a server of its own.
- **Order of a local run.** The interface is embedded in the binary at build time, so build it first:

  ```bash
  cd frontend && npm run build
  cd .. && cargo build
  cd frontend && npx playwright install chromium   # once; the browser is never committed
  npm run e2e
  ```

  `SWR_E2E_BINARY` selects another binary; `SWR_E2E_CHANNEL` (for example `msedge` or `chrome`) uses a browser
  already installed instead of the downloaded Chromium.
- **Rate limit guard** (task 121). An automatic fixture fails any test in which an answer is `429
  api.rate_limited` or `api.sign_in_throttled`: normal use of every module must pass the default limits.
  `SWR_E2E_REQUEST_LOG=<file>` appends every request of the page (time, method, path, test) to the file, the
  profile the limits are measured against ([rate-limiting.md](../security/rate-limiting.md#measured-request-profile)).
  WebSocket handshakes are not page requests and are not seen by the guard.
- **Tests** (`e2e/dashboard.spec.ts`): the version in the Dashboard equals the one of `GET /api/v1/system/info`,
  state shown, three `Not Implemented` blocks and `aria-current` on the menu item; the connection indicator
  reaches `Connected` through the WebSocket; the uptime advances; the language switch to Brazilian Portuguese
  changes the labels; no `axe-core` violation in the light and dark themes.
- **CI**: job `e2e` on Linux x86_64 ([../development/ci.md](../development/ci.md)). The other platforms are
  reported in the test report as "Not executed", with the reason.

## API client

Task 024. `src/api/` is the only code that talks to the backend: components never call `fetch`
([api-conventions.md](../architecture/api-conventions.md)).

- **`createApiClient(options)`** returns `{ request, getSystemInfo }`; `api` is the instance of the
  interface (same origin as the page). `request(path, accept, options)` sends a request under
  `/api/v1/` (any other path is a programming error and throws `TypeError`), with `Accept:
  application/json`, `cache: no-store`, same-origin credentials, a JSON body when `body` is given, a
  time limit (15 s by default, per request with `timeoutMs`) and cancellation with `signal`.
- **Typed responses.** The caller passes a type guard (`accept`); the body is returned only when it
  passes. `src/api/guards.ts` has the guard of `GET /api/v1/system/info` (types in `src/api/types.ts`).
  Unknown extra fields are accepted: within a major version the backend only adds fields. A value the
  backend could not determine is `null` and stays `null`.
- **One error type, `ApiClientError`**, with `kind`, `code`, `message`, `status`, and, from the backend,
  `errorClass`, `requestId` and `fields`. `kind` is `api` (the backend sent an error body; `code` and
  `message` are its own), `network` (no answer), `timeout`, `aborted` (the caller cancelled) or
  `malformed` (an answer that is not JSON, not the expected shape, or an error status with no error
  body, as from a proxy). Codes of the client's own errors start with `client.`
  (`CLIENT_ERROR_CODES`) and are never sent by the backend. The screens show the translated text for
  `code` and fall back to `message`; presentation belongs to task 026.
- **Development proxy**: `npm run dev` forwards `/api` to `http://127.0.0.1:8790` (the default backend
  port; `SWR_BACKEND_URL` overrides it), so the page and the API share an origin as in production and
  the backend's `Host` and `Origin` checks pass. Start the backend first (`cargo run`).
- **Tests** (`src/api/client.test.ts`): success, API error with and without field problems, network
  failure, timeout (the underlying request is aborted), cancellation, malformed answers, request shape.
  They read the shared samples in `tests/data/api/`, which the backend contract tests verify. The test
  that the version in the sample equals `package.json` and `__APP_VERSION__` keeps the interface and
  the binary on one version.
- The production build does not inline assets as `data:` URIs (`assetsInlineLimit: 0`) because the
  backend's content security policy allows fonts only from the same origin.

## Interface preferences (task 407)

`src/shared/preferences/` and `src/api/uiPreferences.ts`; the contract is [ADR-044](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md) decision 4 and the API is
[swr-api.md](swr-api.md#interface-preferences-task-407). It is **not** `swr.layoutStyle` (ADR-038) or `swr.interfaceMode` (ADR-026), which stay per browser and are not read or moved here.

- `model.ts`: the names (`DASHBOARD_STYLES`, `THEME_CHOICES`, `DENSITIES`, `MENU_VARIANTS`, `DASHBOARD_PRESETS`), the document type, `sanitize` (keeps only what this build understands) and
  `effectiveOf` (person → station default → built-in).
- `browserCopy.ts`: the copy `swr.uiPreferences` (the last effective values, the document, its revision, the user it belongs to, the keys changed here and not yet sent, and the explicit theme the
  browser had before). `public/theme-init.js` reads its `effective.theme` before the first paint (`system` follows `prefers-color-scheme`), then the older `swr.theme`; the service keeps writing
  `swr.theme` with the resolved `light` or `dark`. A damaged copy is ignored.
- `service.ts` (`PreferencesService`, no React): `attach(user)` reads the server (a copy of another user is discarded; the changes made signed out or offline are laid over the server document and sent),
  `update(patch)` keeps a change in the copy at once and sends the whole document 2 s after the last change, `flush()` sends now (the end of a layout edit; dragging sends nothing), and a `409` takes
  the current document, lays again only the keys changed on this device (for `dashboards`, only the styles) and sends once more; a second `409` is the state `conflict`, answered with
  `resolveConflict('mine' | 'theirs')`. An unreachable station is `offline` and tried again after 30 s; a refused document is `rejected`; signed out the choices stay `local`. A choice made while nobody
  was ever signed in on the browser belongs to the first user who signs in (the browser has no other owner to send it to).
- `PreferencesProvider` (outside the session provider, so the sign-in screen has the theme) and `PreferencesSessionBridge` (inside it, tells the service who is signed in) are in `Providers`. The hook other
  tasks use is `useUiPreferences()`: `{state: {effective, document, defaults, status, conflict}, update, flush, resolveConflict}`. `useOptionalPreferencesService()` is `null` outside a provider (component tests).
- *Configuration → General → My interface* (`InterfacePreferencesPicker`) holds the person's four choices, each with *Use the station default (…)*, and the status line. The administrator defaults are the
  generated fields of *Configuration → Interface*. The theme toggle of the rail goes through the service.
- Only the theme is applied so far; the dashboard style, density and menu variant are kept and returned for tasks 408 to 417.
- Tests: `src/shared/preferences/preferences.test.ts` (fallback order, first paint, sign-in sync, debounce, conflict, offline), `bridge.test.tsx`, `src/modules/configuration/interfacePreferences.test.tsx`
  and the `theme-init.js` cases of `src/app/theme.test.ts`.

## Session and sign-in

Task 116. The interface reads the session once, before the shell renders, and shows the sign-in
screen instead of the shell while authentication is active and nobody is signed in. The rule of when
authentication is active and the server side are in [swr-auth.md](swr-auth.md) and
[../security/authentication.md](../security/authentication.md); the screen and the rail footer in
[../frontend/navigation.md](../frontend/navigation.md#sign-in-gate).

- **API client functions** (`src/api/client.ts`; types `AuthSession`, `SessionUser`, `UserRole`,
  `SignInRequest`, `SignedIn`, `PasswordChangeRequest` in `types.ts`; guards `isAuthSession`,
  `isSignedIn`, `isNoContent` in `guards.ts`): `getSession()` (`GET /api/v1/auth/session`),
  `signIn({ userName, password })` (`POST /api/v1/auth/sign-in`, only the two members are sent),
  `signOut()` (`POST /api/v1/auth/sign-out`, 204) and `changePassword({ currentPassword, newPassword })`
  (`PUT /api/v1/auth/password`, 204). The session token travels only in the `HttpOnly` cookie the
  server sets; the client never reads or stores it and relies on same-origin `fetch` credentials. The
  password is passed to the request and kept nowhere else. Task 173 adds `setupAdministrator`
  (`POST /api/v1/auth/setup`, the code sent only when there is one), `getUsers`, `createUser`, `setUserRole`,
  `setUserEnabled`, `resetUserPassword`, `deleteUser`, `revokeUserSessions`, `getSessions`, `revokeSession` and
  `revokeOtherSessions`, with their types (`UserSummary`, `UserList`, `SessionSummary`, `SetupState`, …) and guards.
- **Ended session**: `ApiClientOptions.onNotAuthenticated` is called when any request answers
  `401 auth.not_authenticated` (`NOT_AUTHENTICATED_CODE`); the error is still thrown to the caller. The
  shared `api` passes `reportSessionEnded` (`src/api/sessionEvents.ts`), which the session state
  listens to with `onSessionEnded`. The sign-in failure (`401 auth.sign_in_failed`) is not an ended
  session. Image bytes fetched outside the client (`useImageContent`, the frame preloader of the
  animation) do not report it; the next JSON request of the screen does.
- **Session state** (`src/app/SessionProvider.tsx`; context and hooks in `src/app/session.ts`): placed in
  `Providers` inside `I18nProvider` and outside `ConnectionProvider`, so while the sign-in screen is
  shown no module renders, no module request starts and the WebSocket is not opened (its handshake
  also needs the session while authentication is active). States: loading (the `LoadingIndicator`),
  failed (an `ErrorBlock` with *Try again*; the interface is not shown while the server cannot say
  whether a session is needed), and ready. Ready with authentication active and no user renders
  `SignInScreen`; otherwise the children. `useSession()` gives `authenticationActive`, `user`, `ended`,
  `signIn` and `signOut`; `useOptionalSession()` returns `null` outside the provider (component tests
  that render the shell alone). A reported ended session sets authentication active and the user to
  `null` with `ended`, which shows the notice *Your session ended* on the sign-in screen; a sign-out
  chosen by the user does not. Sign-in replaces the screen with the interface; sign-out calls the
  server first and, when that fails, stays in the interface with an error toast.
- **Sign-in screen** (`src/app/SignInScreen.tsx`, styles `styles/components/session.css`): `Field`,
  `Input`, `Button` and `Alert`, tokens only. `validateSignIn` checks before any request that both
  values are present and not longer than the server limits (`USER_NAME_MAX_LENGTH` 64,
  `PASSWORD_MAX_LENGTH` 128, counted in Unicode code points); there is no `maxlength` attribute, so a
  value is never cut, and the message says what is wrong. The form has `noValidate`; field problems of an
  `auth.invalid_request` answer go to their fields with the same messages. A failure shows one message
  in an error `Alert` (`role="alert"`), translated from the code (`errors.auth.*`; the generic
  `auth.sign_in_failed` never says which value was wrong), clears the password and moves the focus to
  the first field with a problem, else the password. While waiting, the submit button is disabled and
  says *Signing in…* and the form has `aria-busy`. The focus starts on the user name; the document
  title is *Sign in · SatWebReceiver*.
- **First access, password change and administration** (task 173, screens in
  [navigation.md](../frontend/navigation.md#first-access-and-administration)). `SessionProvider` keeps `setup` (the
  `setup` member of the session answer while the flow is open) and offers `setupAdministrator(request)` (signs the
  new administrator in without remounting the page) and `changePassword(change)` (clears `mustChangePassword` of
  the user); a user with `mustChangePassword` gets `PasswordChangeScreen` instead of the children.
  `ChangePasswordForm` (`app/`) is shared by that screen and the Account page; `validateNewPassword` mirrors the
  server rules (12 to 128 code points, not the user name, both entries equal). The module is
  `src/modules/administration/`: `AdministrationPage` (first-access form, or the users as a collection screen
  since task 333, [layout-styles.md](../frontend/layout-styles.md#administration-users-task-333)),
  `FirstAccessPanel`, `UsersScreen`, `UserSessions` (the *Sessions* section of a user), the dialogs of `UserDialogs.tsx` and the rules of `userRules.ts`;
  every panel takes its API as a prop (`AdministrationApi`) so tests use simulated clients. `layout/SetupBanner.tsx`
  is the notice of every page; `modules/account/AccountPage.tsx` is the Account route (declared in `app/routes.tsx`
  outside the module registry, so the registry keeps its twenty-one modules). Styles:
  `styles/components/administration.css` (the tables reuse `.playback-table`). Texts: groups `administration`,
  `account`, `password`, `layout.setupBanner`, `session.passwordChange`, `pages.accountTitle` and `errors.auth.*`.
- **Account item** (`src/layout/AccountItem.tsx`, in `RailFooter`, styles in `rail.css`): a group named
  *Account* with the user name, the translated role (`session.role.*`) and *Sign out* in the error
  color; nothing is rendered without a signed-in user, which is always the case while authentication
  is not active. In the collapsed menu only the icons show; the names stay for assistive technology.
- **Texts**: group `session` (`signIn`, `account`, `role`) and `errors.auth.*`, in both catalogs. The
  reason `network.remote_requires_authentication` of the system `Warning` state is translated in
  `errors.network`.
- **Tests of task 173**: `src/modules/administration/administration.test.tsx` (users and sessions tables, the add and
  reset dialogs with their checks, confirmations, the last administrator, the first access with and without the code,
  both languages, axe in both themes), `src/app/firstAccess.test.tsx` (password rules, the notice, the setup through
  the provider, the forced change, the Account page, the menu entry), `src/api/auth.test.ts` (the new requests),
  end-to-end `e2e/administration.spec.ts`.
- **Tests**: `src/api/auth.test.ts` (request shape of the four functions, guards, generic failure,
  field problems, ended-session report and its absence for other refusals), `src/app/signIn.test.tsx`
  (labels and autocomplete, focus, client-side checks of empty and over-long values in code points, no
  truncation, Enter, busy state, generic announced failure with the password cleared, busy server,
  server field problems, Brazilian Portuguese, axe in both themes with and without errors),
  `src/app/session.test.tsx` (the whole application with the backend simulated at `fetch`: interface
  unchanged and no account item while authentication is not active; only the session request and no
  WebSocket before sign-in; sign-in opens the shell with the account; a valid session opens it at once;
  a `401 auth.not_authenticated` brings back the sign-in screen with the notice; sign-out; failed
  session read with retry; account item absent without a user, failed sign-out toast, Brazilian
  Portuguese, axe in both themes), `src/api/present.test.ts` (the authentication texts and the reason
  `network.remote_requires_authentication` in both languages). No browser test has run against a
  backend with authentication active.

## WebSocket client

Task 025. `src/api/socket.ts` is the only code that opens the WebSocket of the backend
(`/api/v1/ws`; protocol, channels and limits in [swr-api.md](swr-api.md#websocket)). `socket` is the
shared instance of the interface: one connection for all screens. Nothing connects at import time;
the application calls `socket.connect()` when it needs real-time data (the first use is task 023).

- **`createSocketClient(options)`** returns `{ connect, close, getState, onStateChange, subscribe,
  subscribeSystemStatus }`. `subscribe(channel, accept, subscriber)` takes a type guard for the data
  of the channel and a subscriber `{ onEvent, onStale?, onError? }`, and returns the function that
  unsubscribes. Several subscribers of one channel share one subscription of the connection; a
  late subscriber receives the last event at once. A message whose data fails the guard is ignored.
- **Connection state** (`ConnectionState`): `closed` (before `connect()` and after `close()`),
  `connecting` (first attempt), `open`, `reconnecting` (connection lost or attempt failed; a new
  attempt is scheduled or in progress). `onStateChange` notifies every change. The indicator
  presented to the operator belongs to task 026.
- **Reconnection**: the delay before retry *n* is `min(500 ms × 2ⁿ, 30 s)` reduced by a random share
  of up to 50 % (`reconnectDelay`, `DEFAULT_BACKOFF`). The counter starts over after the connection
  stayed open for 10 s, so a server that accepts and drops at once does not reset the delays.
- **Subscriptions are state.** They are sent again on every new connection. Nothing is queued while
  the connection is down: a subscribe or unsubscribe made then only changes the local state.
- **Stale data**: when an open connection is lost (or `close()` is called), every subscriber receives
  `onStale()` and the last event of each channel is forgotten. After reconnecting, the server sends
  the current value of a state channel first.
- **Server errors** of a subscribe request (unknown channel, subscription limit) reach the subscribers
  of that channel through `onError`.
- **Development proxy**: the `/api` entry of `vite.config.ts` has `ws: true`, so the WebSocket
  goes through the same proxy and origin as the REST calls.
- **Tests** (`src/api/socket.test.ts`, simulated socket and fake timers): state transitions,
  subscribe and unsubscribe messages, shared subscriptions, late subscriber, guard filtering,
  resubscription after reconnecting, backoff growth, maximum delay and jitter bounds, reset after a
  stable connection, stale notification, server errors, `close()` and no queuing while disconnected.
  They run without a backend; against the real server the endpoint is covered by
  `crates/swr-api/tests/websocket.rs`.

## Explanation of a coloured image (task 449)

`src/shared/imageMeaning/`: `meaningOf` chooses the text from the recipe the image was really made with (gradient, two-channel table, composite) and only
without a recipe from the identifier of the built-in rule; `ImageMeaning` draws it (`imageMeaning.*` of the catalogs). The figures are those of the built-in
tables of `swr-image-proc`: who changes a table changes its text. A test compares the list with the Rust sources, so a new gradient or built-in rule without
a text fails. The public gallery and the animation know only the rule: a built-in rule whose recipe the owner edited keeps the built-in text there.
