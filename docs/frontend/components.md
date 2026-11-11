# Components

Catalog of the reusable components, ported from the reference theme as React components on top of
CSS classes ([ADR-005](../architecture/decisions/ADR-005-frontend-visual-identity.md)). The
"Status" column is updated when the component is implemented; a component marked Planned does not
exist yet. Implemented components live in `frontend/src/components/` ([frontend.md](../modules/frontend.md#design-system)).

| Component | Source classes | Use | Status |
|---|---|---|---|
| Shell | `app-shell`, `app-main`, `app-content` | Menu + content structure | Implemented (task 021): `Shell`, with the menu slot, the drawer below 880 px and the collapsed-width support |
| Rail | `rail`, `nav-group`, `nav-link`, `rail-foot` | Side menu | Implemented (task 022): `Rail`, `NavGroup`, `NavLink`, `RailFooter` |
| Topbar and breadcrumb | `topbar`, `crumbs` | Top bar | Implemented (task 021): `TopBar`, `Breadcrumb` |
| Page header | `page-header` | Title, subtitle, and actions | Implemented (task 021): `PageHeader` |
| Card | `card`, `card-header`, `card-body`, `card-footer` | Group content | Implemented (task 020): `Card`, `CardHeader`, `CardBody`, `CardFooter` |
| Buttons | `button button-primary\|secondary\|ghost\|success\|danger\|danger-solid\|outline`, `button-small\|large`, `icon-button` | Actions | Implemented (task 020): `Button`, `IconButton` |
| Field | `field`, `field-label`, `input`, `field-help`, `field-error`, `form-grid` | Forms | Implemented (task 020): `Field`, `FormGrid`, `Input`, `Select`, `Textarea` |
| Switch | `switch` | On/off (AGC, Bias-T) | Implemented (task 020): `Switch` |
| Badge and chip | `badge`, `chip` | States and markings | Implemented (task 020): `Badge`, `Chip` |
| Alert | `alert info\|success\|attention\|error` | Inline notice | Implemented (task 020): `Alert` |
| Toast | `toast-stack`, `toast` | Action confirmation, transient error | Planned (L016) |
| Modal and confirmation | `modal`, `modal-backdrop`, `confirm-*` | Create/edit; confirm destructive action | Implemented (task 020): `Modal`, `ConfirmDialog` |
| Tabs | `tabs`, `tab`, `section-nav` | Sections of a screen (e.g., Configuration) | Implemented (task 020): `Tabs`, `TabPanel`, `SectionNav` |
| Stat tile | `stats`, `stat` | Dashboard numbers | Planned (L013) |
| Meter | `meter` | CPU, memory, disk usage | Planned (L013) |
| Data table | `table`, `table-toolbar`, `table-search`, `pager` | Listings (history, logs, images) | Planned (Phase 3) |
| Empty state | `empty-state` | List with no items; `Not Implemented` module | Planned (L016) |
| Icon | Stroke SVG, 24×24, `stroke: currentColor` | Menu and buttons | Implemented (task 020): `Icon` (with `lucide-react`) |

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
