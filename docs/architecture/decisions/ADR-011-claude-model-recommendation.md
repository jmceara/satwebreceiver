# ADR-011 — Claude model and effort recommendation per task

- **Status:** Accepted
- **Date:** 2026-11-10

## Context

ADR-008 classified tasks by model category (Economy, Intermediate, Advanced) without naming a model,
unless reliable information about availability existed. The project owner develops with Claude Code and
asked every task to name the Claude model and the reasoning effort to use, always the minimum that does
the task well, to save tokens.

## Decision

- Each task file states **Recommended model** as the Claude model family followed by the category, for
  example `Sonnet (Intermediate)`, and **Reasoning level** as the Claude Code effort level: `low`,
  `medium` or `high`.
- Families are named without version (Sonnet, Opus); on 2026-11-10 they correspond to Claude Sonnet 5.5
  and Claude Opus 5.5. A newer version of the same family replaces them without changing task files.
- Mapping from category, reasoning and difficulty (the minimum that keeps quality):

| Category | Condition | Model | Effort |
|---|---|---|---|
| Economy | — | Sonnet | low |
| Intermediate | reasoning Low / Medium / High | Sonnet | low / medium / high |
| Advanced | difficulty Very high | Opus | high |
| Advanced | reasoning High, difficulty below Very high | Opus | medium |
| Advanced | reasoning Medium or Low | Sonnet | high |

- A session may lower the effort when the task turns out simpler; it raises model or effort only when the
  lower setting failed, and records the reason in the Execution log.
- Efforts `xhigh` and `max` are not used in task files.

## Consequences

- Task files and milestone indexes show the model and effort directly; the category stays for when
  the family names change.
- The mapping is applied when tasks are created or reviewed; a review may override it for one task with a
  justification in the task.

## Alternatives considered

- Category only (ADR-008): requires each session to choose a model; rejected by the project owner.
- Opus for every Advanced task: higher token use without evidence of need.
