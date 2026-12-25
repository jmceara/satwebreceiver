# Development — index

How to work on the project.

| Document | Purpose | Consult when |
|---|---|---|
| [standards.md](standards.md) | Standards for code, commits, dependencies, refactoring | In every code task |
| [tooling.md](tooling.md) | Configuration of rustfmt, clippy, cargo-deny and the frontend lint | When changing verification tools |
| [setup.md](setup.md) | Environment preparation per platform | Setting up a machine |
| [build.md](build.md) | Build, verification and test commands | Before committing |
| [release-artifacts.md](release-artifacts.md) | The downloadable release archives: how each platform is built and smoke-tested, what they hold, the linkage and baseline decisions | Building or changing a distributed artifact |
| [dependencies.md](dependencies.md) | Pinned toolchain and libraries, with evaluation and verified platforms | Before adding or updating a dependency |
| [testing.md](testing.md) | Testing policy, Rust and frontend conventions, hardware marking, SDR-HAL contract suite, report | When creating a feature, fixing a bug or writing tests |
| public-repository.md | How `publisher/` keeps the publishable copy and guards pushes to the public repository | When publishing or changing what is published |
| [reference-data.md](reference-data.md) | SigMF recordings, reference set manifest, large files outside Git | When recording IQ or creating a reference data set |
| [ci.md](ci.md) | CI workflow jobs, platform matrix, report, main branch protection | When changing CI or the repository rules |
| [documentation.md](documentation.md) | Writing rules for the documentation and the indexes | When creating or changing documents |
| [roadmap.md](roadmap.md) | Phases, batches (L001–L185) and versions | When planning or creating tasks |
| [release.md](release.md) | Version numbering, release requirements, procedure, release notes template | Before tagging a version |
| remote-boards-ssh.md | SSH key login to the Raspberry Pi test boards: adding a board, restoring key access | Adding a board, or a board asks for a password |
| traceability.md | Which tasks cover each part of the specification | Before creating a task; to find the tasks of an area |

Related: global rules in ../../AGENTS.md; tasks in
../../tasks/INDEX.md.
