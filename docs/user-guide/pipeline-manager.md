# Pipeline Manager

The **Pipeline Manager** (menu *Processing*) shows the pipeline instances of your station. An instance is
one processing chain (a plugin's pipeline) fed by one source, such as a receiver or a raw IQ file, for one
satellite. Instances are created in the *Pipelines* section of the Configuration page: press **New reception**
here to go there ([creating-a-reception.md](creating-a-reception.md)); they are stored under
`pipelines.instances` in `satwebreceiver.json`. This screen starts, stops and restarts them, shows what they
are doing and changes their parameters.

To operate instances without the interface, see
[../operations/configuration.md](../operations/configuration.md#pipeline-instances).

## What you see

- **Instances.** One card per instance: its name, the plugin and pipeline, the source, the satellite (or
  *none*), whether it starts automatically, its state and, when there is one, the reason for the state and
  the last error. **Restart needed** means the reception was saved with a different configuration while it
  was running (or was removed from the configuration): it keeps running as it was, and a restart (or a stop
  and a start) applies what was saved. The list follows the application live. If the live connection is down, a note says so and
  the list is refreshed after each action you take.
- **Details.** Choose an instance to see:
  - the **commands** *Start*, *Stop* and *Restart*;
  - the **last error**, which stays visible until a later run replaces it;
  - the **stages**: identifier, kind, name and version, and the state of each. *not built yet* means the
    instance has not been started since the application began, so the stage has no name, version or state;
  - the **parameters** of each stage, as a form;
  - the **state history**, newest first: when, which stage (or *pipeline* for the whole), the change of state
    and its reason.

## States

The state names are always shown in English, as in the rest of the application.

| State | Meaning |
|---|---|
| `Available` | Ready to start; not running. |
| `Initializing` | Starting. |
| `Running` | Processing a signal. |
| `Warning` | Running, with a problem the reason describes, for example *The input is losing samples* or *Recovering stage X (attempt 2)*. |
| `Stopped` | Stopped by a command. |
| `Error` | Cannot run. The reason says why, for example *The pipeline could not be built from its definition*. |
| `Not Implemented` | The pipeline is declared but not implemented in this version. |
| `Unsupported` | This hardware or platform does not support it. |

## Commands

- **Start** is available unless the instance is `Initializing`, `Running` or `Warning`.
- **Stop** and **Restart** are available at any time. While a command runs, all the buttons are disabled
  and *Working…* is shown.
- If a command fails, the reason is shown above the details. Typical ones: the source is not ready (check
  the device); the source is already used by another instance (the message names it, and two instances cannot
  read the same source); the definition of the instance is not valid (fix it in the configuration).

## Changing parameters

Each stage lists its parameters with the unit and the allowed range. A switch is on or off, a number has
limits, a choice offers its options and a text has a maximum length.

- Change as many values as you like, then press **Save parameters**: only the values you changed are sent,
  and the screen says how many changes are waiting. A value outside its limits is flagged and blocks the
  save; the application checks it again when you save.
- Some parameters can change while the instance runs. Those marked **Applies after a restart** cannot: while
  the instance is `Initializing`, `Running` or `Warning` they are locked. Stop the instance, change them and
  start it again.
- Saved values are kept in the configuration, so they are used on the next start too. If the change was
  applied but could not be written to the configuration, the screen says so.

## When the list is empty

*No pipeline instance is configured* means exactly that: nothing is declared under `pipelines.instances`.
The screen never shows an example instance in its place. Use **New reception** to declare one
([creating-a-reception.md](creating-a-reception.md)).
