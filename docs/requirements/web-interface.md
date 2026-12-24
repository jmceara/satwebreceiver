# Requirements — web interface

## Principle

The system is operated exclusively through the web interface. Routine operations do not require
local access to the computer. The interface allows controlling all available features.

## Visual reference

The interface preserves the visual identity and usability patterns of the `gerencia_eventos`
project, adapted to the weather system, without copying unrelated features or business rules.
Analysis and patterns: [../frontend/INDEX.md](../frontend/INDEX.md).

## Characteristics

Modern, responsive, intuitive, professional, organized, consistent, suited to prolonged operation,
and compatible with different resolutions.

- Interface language: English by default, with Brazilian Portuguese available as an option
  ([ADR-001](../architecture/decisions/ADR-001-project-identity.md)).
- Fully usable on desktop computers and on phones (owner decision of 2026-11-14): every screen
  works from 360 px wide, touch targets of at least 44 × 44 px, no horizontal page scroll, gestures
  where the screen shows images or charts; installable through a web app manifest (task 225).
- Selectable menu (owner decision of 2026-12-24): several arrangements of the same pages, the former menu among them, chosen by each user, on computers, tablets and
  phones ([ADR-044](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md)).

## Required modules

1. Dashboard · 2. SDR Manager · 3. Spectrum Analyzer · 4. Waterfall · 5. Antenna Alignment ·
6. Satellite Manager · 7. Plugin Manager · 8. Pipeline Manager · 9. Image Gallery · 10. Image
Viewer · 11. Image Enhancement · 12. Reception History · 13. System Monitor · 14. Logs ·
15. Configuration · 16. Administration · 17. Product Catalog (task 218) · 18. Latest Images
(task 220) · 19. Image Animation (task 221) · 20. Reception Quality (task 227).

Menu position and state of each one: [../frontend/navigation.md](../frontend/navigation.md).

## Progressive availability

- The interface starts in the first batches and evolves together with the backend; it does not wait
  for the decoders.
- Each module appears as soon as it has a functional implementation.
- Do not create screens that simulate nonexistent features.
- A module not yet implemented clearly presents its state.
- Standard states: Available, Running, Stopped, Initializing, Warning, Error, Not Implemented,
  Unsupported.
- Demonstration data is identified as such.

## Communication

REST for queries and commands; WebSocket for real time; JSON for configuration and structured
communication. Security: [../security/baseline.md](../security/baseline.md).
