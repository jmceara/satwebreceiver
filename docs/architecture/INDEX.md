# Architecture — index

How the system is organized. The decisions that support these documents are in
[decisions/](decisions/INDEX.md).

| Document | Purpose | Consult when |
|---|---|---|
| [overview.md](overview.md) | Architectural model, layers and principles | First contact; when proposing a structural change |
| [modules.md](modules.md) | The 17 modules, crates, allowed dependencies and conceptual contracts | When creating a module or a dependency between modules |
| [core-concepts.md](core-concepts.md) | `swr-core` concepts: errors, states, event bus, metrics, sample path primitives, platform | When using or extending shared types and primitives |
| [data-flow.md](data-flow.md) | Sample path from the SDR to the interface; queues, backpressure and priorities | When touching acquisition, DSP, queues, data WebSocket |
| [pipelines.md](pipelines.md) | Pipeline model: vocabulary, topology and feeding rules, crate placement and owner of each Phase 7 part | When working on the Pipeline Engine, a plugin's pipeline or a stage |
| [threading.md](threading.md) | Thread map, priorities, communication between threads, Tokio runtime sizing | When creating a thread, a queue or a long-running task |
| [api-conventions.md](api-conventions.md) | REST and WebSocket conventions: paths, versioning, bodies, errors, channels, frames | When adding an endpoint or a WebSocket channel |
| [decisions/INDEX.md](decisions/INDEX.md) | List of ADRs | Before contradicting or revising a decision |

Related: requirements in [../requirements/](../requirements/INDEX.md); documentation of each
implemented module in [../modules/](../modules/INDEX.md).
