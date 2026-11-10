# Architecture — index

How the system is organized. The decisions that support these documents are in
[decisions/](decisions/INDEX.md).

| Document | Purpose | Consult when |
|---|---|---|
| [overview.md](overview.md) | Architectural model, layers and principles | First contact; when proposing a structural change |
| [modules.md](modules.md) | The 17 modules, responsibilities and allowed dependencies | When creating a module or a dependency between modules |
| [data-flow.md](data-flow.md) | Sample path from the SDR to the interface; queues, backpressure and priorities | When touching acquisition, DSP, queues, data WebSocket |
| [decisions/INDEX.md](decisions/INDEX.md) | List of ADRs | Before contradicting or revising a decision |

Planned (task 002): `threading.md` — thread model and runtime; detailed contracts in `modules.md`.

Related: requirements in [../requirements/](../requirements/INDEX.md); documentation of each
implemented module in [../modules/](../modules/INDEX.md).
