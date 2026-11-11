# Components

Catalog of the reusable components, ported from the reference theme as React components on top of
CSS classes ([ADR-005](../architecture/decisions/ADR-005-frontend-visual-identity.md)). The
"Status" column is updated when the component is implemented; until then, none exists.

| Component | Source classes | Use | Status |
|---|---|---|---|
| Shell | `app-shell`, `app-main`, `app-content` | Menu + content structure | Planned (L011) |
| Rail | `rail`, `nav-group`, `nav-link`, `rail-foot` | Side menu | Planned (L012) |
| Topbar and breadcrumb | `topbar`, `crumbs` | Top bar | Planned (L011) |
| Page header | `page-header` | Title, subtitle, and actions | Planned (L011) |
| Card | `card`, `card-header`, `card-body`, `card-footer` | Group content | Planned (L010) |
| Buttons | `button button-primary\|secondary\|ghost\|success\|danger\|danger-solid\|outline`, `button-small\|large`, `icon-button` | Actions | Planned (L010) |
| Field | `field`, `field-label`, `input`, `field-help`, `field-error`, `form-grid` | Forms | Planned (L010) |
| Switch | `switch` | On/off (AGC, Bias-T) | Planned (L010) |
| Badge and chip | `badge`, `chip` | States and markings | Planned (L010) |
| Alert | `alert info\|success\|attention\|error` | Inline notice | Planned (L010) |
| Toast | `toast-stack`, `toast` | Action confirmation, transient error | Planned (L016) |
| Modal and confirmation | `modal`, `modal-backdrop`, `confirm-*` | Create/edit; confirm destructive action | Planned (L010) |
| Tabs | `tabs`, `tab`, `section-nav` | Sections of a screen (e.g., Configuration) | Planned (L010) |
| Stat tile | `stats`, `stat` | Dashboard numbers | Planned (L013) |
| Meter | `meter` | CPU, memory, disk usage | Planned (L013) |
| Data table | `table`, `table-toolbar`, `table-search`, `pager` | Listings (history, logs, images) | Planned (Phase 3) |
| Empty state | `empty-state` | List with no items; `Not Implemented` module | Planned (L016) |
| Icon | Stroke SVG, 24×24, `stroke: currentColor` | Menu and buttons | Planned (L010) |

## Rules

- **Buttons:** one primary action per context (`button-primary`). A destructive action uses
  `button-danger` and goes through confirmation. An icon-only button carries `aria-label` and
  `title`.
- **Forms:** label above the field; help below; error per field, next to the field; validation
  before saving; a field that requires a restart or affects the reception in progress is flagged.
- **Tables:** always inside a card; server-side pagination and sorting; horizontal scrolling inside
  the card; per-row actions on the right; explicit empty state.
- **Modals:** fixed header and footer, scrollable body; they close only by explicit action (close,
  cancel, primary action) — clicking outside and Esc do not close them, so that edits are not lost.
- **Notifications:** toast for the result of an operator action; inline alert for a persistent
  condition of the screen; operational events of the station go to the Logs module, not to toasts.
- **Real-time data:** a missing value appears as "—", never as zero; an estimated or demonstration
  value carries a visible marking.

## New components (no equivalent in the reference)

Spectrum chart, waterfall, signal meter, image viewer with zoom and pan, image comparator, and
pointing indicator. They are designed in the corresponding batches, with tokens only, and recorded
on this page.

## Icons

The reference uses stroke SVG icons drawn on a 24×24 grid. For the React frontend, use
`lucide-react` (ISC license, same stroke style and grid; version in
[../development/dependencies.md](../development/dependencies.md)), imported per icon so only the
used icons are bundled, no CDN.
