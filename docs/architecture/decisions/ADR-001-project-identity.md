# ADR-001 — Project identity

- **Status:** Accepted
- **Date:** 2026-11-10 (language policy revised the same day by the project owner)

## Context

The project needs a stable name and stable identifiers before any code exists: the configuration
file is named after the project, and crates, the binary and paths derive from it. It also needs a
single language policy so that every artifact is written consistently.

## Decision

| Item | Value |
|---|---|
| Project name | SatWebReceiver |
| Binary and main crate | `satwebreceiver` |
| Configuration file | `satwebreceiver.json` |
| Crate prefix | `swr-` |
| Environment variable prefix | `SATWEBRECEIVER_` |

Language:

- **English is the main language for everything:** documentation (`docs/`, `tasks/`, `AGENTS.md`,
  `README.md`), code, identifiers, comments, API and configuration keys, log messages and commit
  messages. File names are English, lowercase, hyphen-separated.
- **User interface:** English is the default language. Brazilian Portuguese (`pt-BR`) is available
  as an option the operator can select. All interface text goes through a translation catalog from
  the first frontend batch; no hard-coded strings in components.
- Module names and standard states (Dashboard, Running, …) are the same in every language.
- The user guide is written in English; a Brazilian Portuguese edition may be added later by
  decision of the project owner.

Artifact identity: technical, professional and neutral, as stated in section 7 of `AGENTS.md`.

## Consequences

- Renaming the project later requires migrating the configuration file and the packages.
- The interface needs translation infrastructure from the Design System batch onward, and every
  new screen ships with both English and Brazilian Portuguese text.
- Technical references (Goestools, SatDump, vendor documentation) can be cited without translation.

## Alternatives considered

- Documentation in Brazilian Portuguese with code in English: the initial choice, replaced by the
  project owner in favor of a single main language.
- Everything in Brazilian Portuguese: identifiers and log messages in Portuguese make technical
  references and tooling harder to use.

## Amendment 2026-12-24 — translated short menu labels

Decision of the project owner, recorded with the dashboard and menu batch (ADR-044).

- The rule "module names and standard states are the same in every language" stays for **module names** (the
  page title, the breadcrumb and the standard states).
- The **short menu labels** of the menu variants (ADR-044 decision 6, for example *Gallery* and *Receivers*) are
  interface text like any other: they have a Brazilian Portuguese translation in `pt-BR.json` and an English one
  in `en.json`, and the menu shows the one of the selected language. Group names were already translated.
- The command palette finds a page by its module name and by its short label, in the selected language.
- Nothing else of this ADR changes: identifiers, code, documentation and log messages stay in English.
- Executed by task 426, after the menu tasks 415 and 416.
