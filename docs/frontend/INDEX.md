# Frontend — index

Visual identity, components, and navigation of the web interface. The identity comes from the
reference project `gerencia_eventos` ([ADR-005](../architecture/decisions/ADR-005-frontend-visual-identity.md)).

| Document | Purpose | Consult when |
|---|---|---|
| [visual-reference.md](visual-reference.md) | Result of the analysis of the reference project: what was consulted, what is adopted, and what is not copied | When questioning the origin of a visual pattern; to avoid repeating the analysis |
| [design-system.md](design-system.md) | Tokens (colors, typography, spacing, radii, shadows), themes, responsiveness, accessibility | In every styling task |
| [components.md](components.md) | Catalog of components to implement and their rules | When creating or using a component |
| [i18n.md](i18n.md) | Translation catalog: structure, key naming, typed keys, plurals, formatting, the no-literal-text rule, storage keys | When adding or changing any interface text |
| [simple-forms.md](simple-forms.md) | The Simple and Advanced interface modes: the rule every screen follows, the checklist of a simple form, and the classification of every module, section and option | When adding a screen, a Configuration section, a panel or an option |
| [simple-app.md](simple-app.md) | The Simple mode as an application of its own (ADR-046): addresses, gate, frame, first run, antenna and *Settings* |
| [layout-styles.md](layout-styles.md) | The collection screens: screen description, detail body, the four layout styles the viewer chooses, routes, and the full-screen Point and Signal modes on the phone (ADR-038) | When building or changing a screen that lists records, its settings, or the phone field views |
| [dashboard-styles.md](dashboard-styles.md) | The four dashboard styles, the widget catalogue with what has real data today, the default layouts, the menu variants, and the behaviour on PC, tablet and phone (ADR-044; specified, not implemented) | When building or changing the dashboard, a widget, or the menu (tasks 406 to 417) |
| [schemas/README.md](schemas/README.md) | JSON Schema and example of the preference document of a user, and the script that checks them | When reading or writing the interface preferences or a dashboard layout (tasks 407 and 408) |
| [../../branding/README.md](../../branding/README.md) | Logo, icons and colour of the program: every file, where each is used today and which one to use in any future place | Before adding or changing a logo, an icon of the program, a favicon, an installer picture or a social image |
| [navigation.md](navigation.md) | Layout, side menu, groups, the 16 modules, and standard states | When adding a screen, menu item, or state indicator |
| mockups/README.md | List of the mockups, with the four of the dashboard and the menu (invented data) | Before opening a mockup |
| mockups/antenna-alignment-phone.html | Interactive reference mockup (demonstration data) of the phone coarse-alignment screen (compass, elevation gauge) and the field signal screen (large quality readout, Viterbi, per-receiver gain buttons), English and Brazilian Portuguese | When implementing tasks 113–115 and the follow-up phone alignment tasks |
| mockups/public-gallery.html | Approved interactive reference mockup (procedurally generated demonstration images) of the public gallery page: hero with the latest false colour, latest by product, filtered grid grouped by day, dark viewer with zoom, map layers, cursor values and export, desktop and phone, both themes, English and Brazilian Portuguese | When implementing or changing the public gallery (task 274) |

Related: interface requirements in [../requirements/web-interface.md](../requirements/web-interface.md);
coding standards in [../development/standards.md](../development/standards.md).
