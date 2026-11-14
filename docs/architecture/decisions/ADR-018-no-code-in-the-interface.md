# ADR-018 — No code typed in the interface

- **Status:** Accepted
- **Date:** 2026-11-14 (decision of the project owner, recorded by task 203)

## Context

The Configuration module (task 034) generates its forms from the field metadata of `swr-config`.
Scalar options have typed controls, but structured options fell back to text: lists as one item per
line, maps as `name=value` lines and the SDR devices, playback files and pipeline instances as raw
JSON in a text area. An operator who configures a weather station is not expected to write JSON or
any line syntax, and a typing mistake in such text is only caught when the server refuses the whole
section. The project owner made a friendly configuration interface a condition for M1 to be usable
(tasks 203–207).

## Decision

- **Typed controls only.** Every option is edited through controls that match its type: switches,
  selects, numeric inputs with their unit and range, lists with add and remove rows, tables of keys
  and typed values, frequency inputs with a unit select. The operator never has to type JSON, a
  `name=value` line or any other syntax for the interface to accept the value.
- **Choices come from the system.** A key or value that names something the station knows (a
  performance profile parameter, a satellite profile, a transmission, a pipeline) is chosen from a
  list read from the existing endpoints, not typed. While such a list loads or fails, the standard
  states are shown — never an empty select that looks valid.
- **The metadata describes the items.** The field descriptor of a list or map option describes its
  items (kind of key and value, source of choices, unit, range, length), so the controls are generic
  and a new option reuses them without a new code path. The description is an additive, versioned
  part of `GET /api/v1/config/schema`.
- **JSON stays the storage and transport format.** `satwebreceiver.json`
  ([ADR-006](ADR-006-persistence.md)) and the REST representation are unchanged. Raw JSON may be
  shown read-only (export, diagnostics) but is never required as input.
- **Validation stays on the server.** The controls only prevent malformed shapes (an empty row, a
  repeated key, a number that is not a number) and show the limits the metadata carries; the server
  decides, and its problems are shown on the row and control that caused them.
- **Transition (completed).** The text-area fallback remained only for `sdr.devices`, `sdr.playbackFiles` and
  `pipelines.instances` until tasks 205, 206 and 207 replaced it; task 207 removed it (with `parseObject` and
  the `badJson` reason). A field the server does not describe well enough for a control is shown as unavailable and
  its stored value is kept: no text control stands in for it. A test asserts that no field of the schema is
  unavailable.

## Consequences

- Every new structured option comes with its item metadata and, when it needs a control that does
  not exist, with that control; a task that adds an option edited as text is not accepted.
- The configuration screen depends on the endpoints that supply the choices (platform, satellites);
  their loading and failure states are part of the screen.
- Hand-editing the JSON file stays possible for administrators and is still validated at load.

## Alternatives considered

- **Keep the text formats with better help texts.** Rejected: the syntax is still code, and errors
  are found only on save.
- **A JSON editor with schema completion.** Rejected: it is still code typed by the operator, and it
  adds a large dependency.
- **One dedicated screen per option.** Rejected for now: it multiplies code paths; the generic
  controls cover the options that exist. Dedicated screens remain possible where the domain needs
  them (SDR devices, pipeline instances).
