# Design System

Tokens and visual rules of the interface. Origin: theme of the reference project
([visual-reference.md](visual-reference.md)). A change of identity requires an ADR.

## Core rule

No component uses a raw color or measure: always `var(--token)`. The light theme is `:root`; the
dark theme overrides it in `:root[data-theme="dark"]`. Implemented in `frontend/src/styles/`;
`tokens.test.ts` checks that every token exists in both themes with the values below, that component
CSS has no raw color and no raw padding, margin, gap or radius (offsets of 1–2 px for alignment are
allowed; font sizes and control dimensions are component-intrinsic), and that the text pairs below
reach 4.5:1. `--acc-error` is also the solid background of `button-danger-solid` (white-on-accent
contrast is verified, so no `--acc-error-solid` token exists).

## Colors

| Token | Light | Dark | Use |
|---|---|---|---|
| `--bg` | `#F4F6FA` | `#0B0E14` | Page background |
| `--surface` | `#FFFFFF` | `#12161F` | Cards, menu, modals |
| `--surface-2` | `#EEF1F6` | `#1B2130` | Fields, active item, highlight |
| `--surface-3` | `#E4E8F0` | `#232B3D` | Secondary highlight |
| `--border` | `#DDE2EB` | `#262E3E` | Borders |
| `--border-soft` | `#E7EAF1` | `#1A2030` | Internal dividers |
| `--text` | `#2A363B` | `#E8EBF1` | Main text |
| `--text-muted` | `#5B6472` | `#9BA3B7` | Supporting text |
| `--text-faint` | `#616A7B` | `#8189A0` | Subtle labels |

Accents — one per semantic role. `-fg` variant for colored text; `-solid` for a background with
white text; the pure accent only for icons, borders, and fills.

| Role | Token | Light | `-fg` light | Dark | `-fg` dark |
|---|---|---|---|---|---|
| Information / primary | `--acc-info` | `#258CCD` | `#1A6596` | `#63A7DA` | `#9CCBEE` |
| Success | `--acc-success` | `#17925F` | `#0F6B43` | `#3ECF8E` | `#7FE8B9` |
| Attention | `--acc-attention` | `#A9720A` | `#7F5406` | `#F0B22C` | `#F6C863` |
| Identity | `--acc-identity` | `#AE3A83` | `#8E2E6A` | `#DD52A8` | `#EC8CC7` |
| Error | `--acc-error` | `#C93348` | `#A9283A` | `#F2596B` | `#F68C99` |

Solids in the light theme: `--acc-info-solid` `#1D6EA2`, `--acc-success-solid` `#0F6B43`,
`--acc-attention-solid` `#7F5406`; in the dark theme, the accent itself. Text on accent:
`--on-accent` (`#FFFFFF` light, `#0A0D12` dark). Overlay: `--overlay`. Tinted backgrounds use
`color-mix(in srgb, var(--acc-X) 10–14%, …)`.

## Typography

| Token | Family | Use |
|---|---|---|
| `--font-display` | Sora | Headings (`h1`–`h4`), card and modal titles |
| `--font-body` | Manrope (variable) | Interface and text |
| `--font-mono` | JetBrains Mono | Numbers, measures, frequencies, codes |

Body: 15 px, line height 1.55. Page title 26 px/700; card title 16 px/700; field label
12.5 px/600; table header and stat tile label 10.5–11 px/700 in uppercase with letter spacing;
stat tile value 30 px mono. Fonts served by the application, no CDN.

Operational values (frequency, sample rate, SNR, counters) always use the mono font, with an
explicit unit.

## Measures

- Spacing: `--space-1` 4 · `-2` 8 · `-3` 12 · `-4` 16 · `-5` 20 · `-6` 24 · `-8` 32 · `-10` 40 ·
  `-12` 48 (px).
- Radii: `--radius-sm` 8 px (fields, buttons, menu items) · `--radius` 10 px (alerts) ·
  `--radius-lg` 16 px (cards, modals) · `--radius-pill` 999 px (badges, search).
- Shadows: `--shadow` (cards) and `--shadow-lg` (modals, drawer, toasts).
- Focus: `--focus-ring`, a double ring visible on any background. Never remove it.
- Measures of the approved mockups between the steps of the scale: `--fit-N` and `--radius-N` (N in px), used by the dashboard and the public gallery; `--radius-card` 18 px.
- Side menu: `--rail-width` 264 px; `--rail-width-collapsed` 76 px (icons only, added by task 021).

## Themes

Light is the default. Each person's choice is kept in the browser (key `swr.theme`, value `light` or
`dark`; any other value means light) and applied before the first paint by the external script
`public/theme-init.js`. `src/app/theme.ts` reads and changes it; the toggle control is placed by task 022. For prolonged and nighttime operation the dark theme must receive the same care as the light
one: every component is verified in both.

## Responsiveness

Mobile-first. Breakpoints: 1040 px (reduces margins and stat tile grids), 880 px (menu becomes a
drawer), 640 px and 560 px (one column). The page never scrolls horizontally; wide tables and
charts scroll inside their own card.

### Touch targets (task 225)

On a touch screen (`pointer: coarse`) and on any window up to 560 px wide, a button, link button, icon
button, switch, text field, filter option and the menu and dialog close buttons are at least
`--touch-target` (44 px) high and wide. The rule is in `src/styles/components/touch.css`, loaded last;
a desktop with a mouse and a wide window keeps the compact sizes. The only controls allowed to be smaller
are links inside a sentence or a table cell (inline text) and visually hidden controls. Below 560 px the
gallery keeps two thumbnail columns and its filters open in a dialog. The rule is checked on every route
of the module registry, in both themes, by `e2e/mobile-layout.spec.ts` at 360 x 740 px with touch: no
horizontal page scroll, targets of 44 px, no `axe-core` violation; a module added to the registry is
audited with no change to the test. Where a new component needs a larger target on touch, add its class to
`touch.css`. The rows and back links of the *levels* layout of collection screens
([layout-styles.md](layout-styles.md#the-four-styles), task 326) are 44 px or more in every window, and the
audit also walks the levels of Plugin Manager (list, item, section) at 360 px.

## Accessibility (WCAG 2.1 AA)

- Minimum contrast of 4.5:1 for text in both themes.
- Every control reachable and operable by keyboard; focus always visible.
- An icon-only button has `aria-label` and `title`; a field has an associated label; a modal is
  `role="dialog"` with `aria-modal` and a title.
- "Skip to content" link and `id="main-content"` in the layout.
- State is never communicated by color alone: always with text or an icon.

## Extensions required by this project

These do not exist in the reference and will be defined, with tokens only, in the corresponding
batch: the peak and average trace colors, and signal level meter. Each one is recorded
here when created.

### Public gallery image area (task 274)

`--gallery-space` (`#000000`, behind a picture), `--gallery-bg`, `--gallery-surface`, `--gallery-surface-2`,
`--gallery-surface-3`, `--gallery-border`, `--gallery-text`, `--gallery-text-muted`, `--gallery-accent`,
`--gallery-on-accent`, `--gallery-scrim` and `--gallery-glass`: the same in both themes (satellite pictures read best on
black), the values of the dark theme. The public viewer maps `--bg`, `--surface*`, `--border*`, `--text*`, `--acc-info*`
and `--on-accent` onto them, so the shared viewer inside it keeps its rules.

### Spectrum and signal tokens

Task 049. They are defined once, in the light rule of `tokens.css`, as references to the theme tokens, so both
themes follow without a second declaration (the canvas reads the resolved value).

| Token | Points to | Use |
|---|---|---|
| `--spectrum-background` | `--surface` | Background of the plot |
| `--spectrum-trace` | `--acc-info` | The current trace |
| `--spectrum-fill` | `--acc-info` at 18% over transparent | Area under the trace (kept for other plots) |
| `--spectrum-fill-top`, `--spectrum-fill-bottom` | `--acc-info` at 55% and 8% over transparent | Gradient under the trace in the *Interface theme* scheme (task 276) |
| `--spectrum-grid` | `--border` | Grid lines |
| `--spectrum-axis` | `--text-faint` | Plot border |
| `--spectrum-label` | `--text-muted` | Axis labels and units |
| `--spectrum-marker` | `--acc-attention` | Center of the device (a dashed line) |
| `--signal-clip` | `--acc-error` | Text of a level close to full scale |
| `--spectrum-peak` | `--acc-attention` | The held-peak line (task 051), drawn thinner than the live trace |
| `--missing-fill` | light `#CBD2DE`, dark `#2C3548` | Fill of the areas of an image that were not received (task 094) |
| `--missing-line` | light `#5B6472`, dark `#8B93A8` | Line of the hatch over those areas; at least 3:1 against the fill and the viewer background, in both themes (checked by `tokens.test.ts`) |

The average and marker traces of tasks 052–053 add their own tokens here.

### Waterfall color maps

The waterfall encodes a level by a color, so its maps are a data palette, the same in the light and dark themes
(they are not surface colors and have no tokens): `receiver` (deep blue, blue, light blue, cyan, yellow, orange,
red; the default since task 276, the map of a desktop SDR receiver), `classic` (dark blue, blue, cyan, yellow, red),
`viridis` (violet, blue, teal, green, yellow), `heat` (black, dark red, orange, yellow, white) and `grayscale`.
Each is 256 steps interpolated between its stops (seven for receiver, two for grayscale), defined in
`src/components/waterfallPlot.ts`. The map is never the only carrier of a reading: the lowest and highest level
are shown in text in the controls, and the time and frequency scales are labeled. The scales and the plot
border take the colors of the spectrum scheme the operator chose (`spectrumPalette.ts`): the receiver scheme is a
fixed dark plot, the same in both themes, like the maps; the theme scheme reuses the `--spectrum-*` tokens.
