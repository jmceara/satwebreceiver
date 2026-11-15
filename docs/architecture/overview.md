# Architecture — overview

## Model

Modular monolith ([ADR-002](decisions/ADR-002-modular-monolith.md)): a single process, a single
binary, organized as a Cargo workspace with one crate per module. The frontend is a React application
compiled to static files and served by the binary itself. No microservices.

```
                    Browser (React + TypeScript)
                          │  REST + WebSocket
┌─────────────────────────┴───────────────────────────────────────┐
│ Layer 4  Web API · Authentication and Authorization             │
├─────────────────────────────────────────────────────────────────┤
│ Layer 3  Satellite Manager · Plugin Manager · Pipeline Engine   │
│          Decoder Engine · Image Processing · Image Manager      │
├─────────────────────────────────────────────────────────────────┤
│ Layer 2  Device Manager · SDR-HAL · Signal Processing Engine    │
├─────────────────────────────────────────────────────────────────┤
│ Layer 1  Configuration · Storage · Logging · Monitoring         │
├─────────────────────────────────────────────────────────────────┤
│ Layer 0  Application Core (types, errors, states, events)       │
└─────────────────────────────────────────────────────────────────┘
        SDR (USB/network)                  Disk (JSON, database, files)
```

## Principles

1. **Dependencies point downward.** A module uses only lower layers or its own, through public
   contracts (traits and types). No circular dependencies; no access to the internal structures of
   another module. The binary (`app`) is the composition root: only it knows all the modules.
2. **Isolated acquisition.** IQ acquisition is separated from all later processing and never waits
   for it ([ADR-003](decisions/ADR-003-acquisition-processing-separation.md), [data-flow.md](data-flow.md)).
3. **Vendor independence.** The rest of the system talks to the SDR-HAL, not to drivers
   ([ADR-009](decisions/ADR-009-sdr-hal-native-drivers.md)).
4. **Protocol separated from satellite.** Plugins implement protocols; profiles describe satellites.
   Plugins are internal, compiled with the application, with a versioned contract.
5. **The interface is a client.** The frontend only knows the REST/WebSocket API. Every routine
   operation is possible through the web interface.
6. **State honesty.** Each module exposes one of the standard states
   ([../frontend/navigation.md](../frontend/navigation.md#standard-states)); nothing is simulated.
7. **Hardware adaptation.** The application detects the platform and applies a performance profile
   ([../requirements/platforms.md](../requirements/platforms.md)); under load, it degrades in the order
   defined in [data-flow.md](data-flow.md#controlled-degradation).
8. **Secure by default.** Local listening; remote access requires explicit configuration
   ([../security/baseline.md](../security/baseline.md)).

## Persistence

`satwebreceiver.json` is the source of the settings; the database (SQLite by default, ADR-024) stores metadata, histories and indexes;
images, LRIT/HRIT files and IQ recordings are independent files
([ADR-006](decisions/ADR-006-persistence.md)).

## Planned directory structure

```
crates/      one crate per module (see modules.md)
frontend/    React + TypeScript + Vite application
docs/        modular documentation
tasks/       pending and completed tasks
tests/       integration tests and reference data
```

The Cargo workspace exists since task 011 (`crates/app` and `crates/swr-core`); the other module crates are created by their own tasks, and `frontend/` and `tests/` by theirs.
