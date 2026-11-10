# ADR-005 — Visual identity ported from the reference theme

- **Status:** Accepted
- **Date:** 2026-11-10

## Context

The interface must preserve the visual identity and the usability patterns of the `gerencia_eventos`
project. The analysis ([../../frontend/visual-reference.md](../../frontend/visual-reference.md))
showed that it uses neither React nor a third-party component library: it is Laravel + Blade +
Alpine.js, with its own theme (`fearp/laravel-fearp-theme`, MIT license) made of plain CSS based on
tokens (CSS variables). Therefore, there is no ready-made "compatible" React library.

## Decision

- Port the **design tokens** and the **component style rules** of the reference theme to the
  frontend's own CSS, preserving token and class names whenever it makes sense.
- Implement the components as thin React components on top of those classes
  ([../../frontend/components.md](../../frontend/components.md)).
- Do not adopt a CSS framework or a third-party component library.
- Fonts served by the application itself (no CDN): the station must work without internet.
- Do not port what is a business rule or institutional identity of the reference project (tokens
  `--acc-usp`, Senha Única button, guided tour, maps, QR Code, layout editor).
- A change of visual identity (colors, radii, typography, side menu) requires a new ADR.

## Consequences

- High visual fidelity with little code and no heavy dependency — relevant for the Raspberry Pi,
  which serves the files, and for browsers on modest equipment.
- The components need to be written and tested in the project (accessibility included).
- The code ported from the theme is MIT: keep the copyright notice and record the origin in
  [../../compliance/licensing.md](../../compliance/licensing.md).

## Alternatives considered

- Third-party React component library with a custom theme: would come close, but would not
  reproduce the side menu, the badges and the tokens; would add weight and a theme layer.
- Utility CSS framework: would rewrite the styles in another notation, with no gain.
