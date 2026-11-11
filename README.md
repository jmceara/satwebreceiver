# SatWebReceiver

A platform for receiving, decoding, processing and visualizing weather satellite images and data
with SDR receivers, operated entirely through a web interface.

Signal acquisition, decoding, image reconstruction and storage happen on the machine where the
software is installed; the operator manages the station from the browser.

## Current status

**Phase 0 — Foundation and governance.** The repository contains development rules, the initial
architecture, recorded decisions, requirements by area and the task plan. There is no application
code or reception functionality yet.

Progress: tasks/INDEX.md. Phase and version plan:
[docs/development/roadmap.md](docs/development/roadmap.md).

## Goals

- A complete SDR weather station in a single application, without auxiliary programs.
- First complete pipeline: GOES-R HRIT (functionality of `goesrecv`, `goeslrit` and `goesproc`).
- Modular architecture for new satellites, protocols and receivers.
- 64-bit platforms: Raspberry Pi 3/4/5 (Linux ARM64), Linux x86_64 and Windows x86_64.
- Priority receivers: Airspy Mini, Airspy, RTL-SDR Blog V3 and PlutoSDR.

## Technologies

Backend in Rust (Tokio, Axum, Serde, Tracing, SQLite); frontend in React, TypeScript and Vite;
communication over REST and WebSocket; configuration in `satwebreceiver.json`. Decisions and
rationale: [docs/architecture/decisions/INDEX.md](docs/architecture/decisions/INDEX.md).

## Running

Clone the repository and run the script of the platform from its root; it checks the dependencies,
asks before installing anything that is missing, builds and starts the application:

```bash
./run.sh          # Linux x86_64 / ARM64 (Raspberry Pi OS 64-bit)
```

```powershell
.un.ps1         # Windows x86_64
```

Commands (`check`, `build`, `test`, `clean`, `version`, `help`) and the cross build for Raspberry Pi
from Windows through WSL: [docs/development/setup.md](docs/development/setup.md#run-scripts).

## Documentation

- AGENTS.md — permanent development rules (required reading).
- [docs/INDEX.md](docs/INDEX.md) — index of the technical and user documentation.
- tasks/INDEX.md — pending, blocked and completed tasks.

## License

SatWebReceiver is free software, licensed under the GNU General Public License, version 3 or (at
your option) any later version (`GPL-3.0-or-later`). Full text: [LICENSE](LICENSE). Decision:
[ADR-007](docs/architecture/decisions/ADR-007-project-license.md).

Third-party components and their notices: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) and
[docs/compliance/third-party.md](docs/compliance/third-party.md). Reuse procedure:
[docs/compliance/licensing.md](docs/compliance/licensing.md).
