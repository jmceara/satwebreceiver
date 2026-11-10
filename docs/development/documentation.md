# Documentation rules

## Structure

- The documentation is hierarchical: [../INDEX.md](../INDEX.md) → section `INDEX.md` → document.
- A subject has a single document. The others point to it; they do not repeat it.
- Concentrating the documentation in a single file is forbidden. A document that exceeds about 200
  lines or covers two subjects must be split.
- The structure may evolve: a new section goes into the general index; a new document, into the
  section index.

## Indexes

Each `INDEX.md` contains, briefly: a description of the section; the list of documents; the purpose
of each one; when to consult it; relations with other sections. An index contains no technical
content.

A document that is planned and does not exist yet appears in the index as "Planned", with the task
or phase that creates it. Do not create empty files.

## Writing

- English; file names in English, lowercase, hyphen-separated.
- Direct and verifiable: what it is, how it works, where it is. No history of how it got there (that
  belongs in the ADRs and in the commits).
- Relative links between documents. References to code by file path.
- External information subject to change (frequencies, operational status of satellites, licenses)
  carries the source and the verification date.
- Estimates and demonstrative data are identified as such.
- Neutral identity: no references to automated tools or development agents.

## When to document

Every implementation or change updates, in the same task: the module document (`docs/modules/`), the
affected contract, the user guide when something visible to the operator changes, and the indexes.

## User documentation

In `docs/user-guide/`, written in English for operators who do not program. It must cover:
installation, first access, initial configuration, SDR connection, frequency configuration, Bias-T
activation, satellite configuration, antenna pointing, reception, image viewing and processing,
administration and troubleshooting.

## Lookup

Before implementing: `AGENTS.md` → `tasks/INDEX.md` → `docs/INDEX.md` → relevant documents.
Open only what is necessary. No global searches without a technical justification.
