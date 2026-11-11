# Analysis of the visual reference (`gerencia_eventos`)

Analysis carried out on 2026-11-10, limited to the layout and theme files. There is no need to
repeat it: the adopted patterns are in [design-system.md](design-system.md),
[components.md](components.md), and [navigation.md](navigation.md).

## What the reference project is

Laravel (PHP) application with Blade pages, Alpine.js, and Vite. The entire visual identity lives
in a separate, reusable package, `packages/fearp/laravel-fearp-theme` (MIT license declared), made
of pure token-based CSS, Blade components, and small JavaScript modules. It does not use React, a
CSS framework, or a third-party component library.

## Files consulted

All in `packages/fearp/laravel-fearp-theme/`, unless otherwise noted:

| Subject | File |
|---|---|
| Tokens (colors, typography, spacing, radii, shadows) | `resources/css/tokens.css` |
| Base and utilities | `resources/css/base.css` |
| Structure of the authenticated area | `resources/css/layouts/shell.css`, `resources/views/master.blade.php` |
| Side menu | `resources/css/components/rail.css`, `resources/views/components/rail.blade.php` |
| Top bar and breadcrumb | `resources/css/components/topbar.css` |
| Buttons, forms, cards, badges, alerts, tabs | `resources/css/components/{buttons,form,card,badge,alert,tabs}.css` |
| Tables | `resources/css/components/data-table.css` |
| Modals and confirmation | `resources/css/components/modal.css` |
| Notifications | `resources/css/components/toast.css` |
| Stat tiles | `resources/css/components/stat.css` |
| Layout and navigation rules | `docs/rules/layout-theme.md`, `docs/rules/navigation.md` (project root) |

Other components that exist in the theme and were not analyzed in detail: `meter`, `bar-chart`,
`steps`, `switch`, `popover`, `file-upload`, `empty-state`, `segments`, `multiselect`. Consult the
corresponding file only when the component is implemented.

## Patterns identified

1. **Structure:** two-column grid — fixed 252 px side menu and content; fixed top bar with
   breadcrumb; content as a vertical stack of cards.
2. **Menu:** top-level items and collapsible groups; each item has an icon; only the icon receives
   the group color; footer with account, language, light/dark toggle, and version; collapses to
   icons only on desktop and becomes a drawer below 880 px.
3. **Colors:** bluish neutral surfaces; five accents by semantic role (info, success, attention,
   identity, error); light and dark themes from the same tokens.
4. **Typography:** Sora for headings, Manrope for the interface, JetBrains Mono for numbers and
   codes; fonts served by the application.
5. **Forms:** small label above the field, field with `surface-2` background and 8 px corners, help
   and error per field, two-column grid that becomes one column on mobile.
6. **Tables:** inside a card; header in small uppercase; pill-shaped search; per-column filters;
   sorting; bulk selection; per-row actions with icon buttons; pagination; horizontal scrolling
   inside the card, never of the page.
7. **Notifications:** toasts stacked in the bottom-right corner with a colored stripe on the left;
   inline alerts by semantic role; confirmation dialog for destructive actions.
8. **Modals:** fixed header and footer, only the body scrolls; they close only by explicit action.
9. **Stat tiles:** blocks with a small uppercase label and a value in mono font, with a stripe or
   icon in the role color.
10. **Accessibility:** WCAG AA contrast in both themes, focus ring always visible, "skip to
    content" link, labels on every control.

## What is not copied

Unrelated to the weather system: Senha Única USP tokens and button (`--acc-usp`, `button-usp`),
guided tour, maps (Leaflet), QR Code reader, certificate layout editor, "User/Manager" profiles,
and all the business rules for events, registrations, and certificates.

## Open items

- The theme declares the MIT license in `composer.json`, but the package has no license file and
  names no copyright holder (verified in task 009). The project owner stated authorship on
  2026-11-11; the holder is recorded in [../compliance/third-party.md](../compliance/third-party.md#bundled-assets-frontend).
- The highlight color (blue `#258CCD`) is the institutional identity of the reference project. It
  was kept by instruction to preserve the visual identity; changing it would require an ADR.
