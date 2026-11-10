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

## Required modules

1. Dashboard · 2. SDR Manager · 3. Spectrum Analyzer · 4. Waterfall · 5. Antenna Alignment ·
6. Satellite Manager · 7. Plugin Manager · 8. Pipeline Manager · 9. Image Gallery · 10. Image
Viewer · 11. Image Enhancement · 12. Reception History · 13. System Monitor · 14. Logs ·
15. Configuration · 16. Administration.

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
