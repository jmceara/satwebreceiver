# Pipeline Manager

The **Pipeline Manager** (menu *Processing*) shows the pipeline instances of your station. An instance is
one processing chain (a plugin's pipeline) fed by one source, such as a receiver or a raw IQ file, for one
satellite. This screen is where they are created (**New reception**), edited, duplicated and removed
([creating-a-reception.md](creating-a-reception.md)); they are stored under `pipelines.instances` in
`satwebreceiver.json`. It also starts, stops and restarts them and shows what they are doing. The *Pipelines*
section of the Configuration page only links here.

To operate instances without the interface, see
[../operations/configuration.md](../operations/configuration.md#pipeline-instances).

## What you see

- **Instances.** One row per instance: its name, the plugin and pipeline, its state and, when there is one,
  the reason for the state. A reception saved but not yet listed by the station says *Not applied yet*. The
  chosen instance shows whether it starts automatically, by hand or with the passes, its commands and, when
  there is one, its last error. When the receiver is not ready (not detected, failed or disconnected), the
  alert says so and **Open the receiver** goes to it in the SDR Manager. **Restart needed** means the reception was saved with a different configuration while it
  was running (or was removed from the configuration): it keeps running as it was, and a restart (or a stop
  and a start) applies what was saved. The list follows the application live. If the live connection is down, a note says so and
  the list is refreshed after each action you take.
- **Details.** Choose an instance; its sections are:
  - **Overview**: plugin, pipeline, receiver (a link, with its state), satellite, how it starts, its state and
    since when, and the last error, which stays visible until a later run replaces it. The flow *Receiver →
    Demodulation → Decoding → Products* shows the state of the receiver;
  - **Settings**: the reception and the parameters of its stages (see below);
  - **Stages**: name and version, kind and state of each. *not built yet* means the instance has not been
    started since the application began, so the stage has no name, version or state;
  - **State history**, newest first: when, which stage (or *pipeline* for the whole), the change of state
    and its reason.
- The commands **Start**, **Stop** and **Restart**, and **Duplicate** and **Remove**, are next to the name.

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
- **Stop** and **Restart** are available at any time. While a command runs, all the buttons are disabled.
- If a command fails, the reason is shown above the details. Typical ones: the source is not ready (check
  the device); the source is already used by another instance (the message names it, and two instances cannot
  read the same source); the definition of the instance is not valid (fix it in the configuration).

## Changing the settings

The **Settings** section has the group **Reception** (plugin, pipeline, receiver, satellite, and **Start**: by
hand, with the station, or with the passes of the satellite and its margins), the group **Products** (*Fill
missing lines* and, for a reception started with the passes, *Record the IQ of each pass*) and one group per
stage with its parameters. In the Simple mode only *Reception* and *Fill missing lines* are shown, and a line
says how many more settings the Advanced mode shows; the Advanced mode also shows the key of each parameter.

Each parameter shows its description, its unit and, in the help, its default. A number has limits, a choice
offers its options and a text has a maximum length.

- Change as many values as you like, then press **Save**: the bar says how many changes are waiting and
  **Discard** drops them. A value outside its limits is flagged and blocks the save; the application checks it
  again when you save, and puts a problem it finds on its field.
- Parameters that can change while the instance runs apply at once. A parameter whose help says *a change
  applies when it restarts*, or any change of the reception, is saved in the configuration after you confirm;
  a running instance keeps running as it was and shows **Restart needed**: press **Restart** to apply it.
- Choosing another plugin takes its first pipeline and puts the stage parameters (and a satellite it does
  not support) back to their defaults.
- Saved values are kept in the configuration, so they are used on the next start too. If the change was
  applied but could not be written to the configuration, the screen says so.

## When the list is empty

*No pipeline instance is configured* means exactly that: nothing is declared under `pipelines.instances`.
The screen never shows an example instance in its place. Use **New reception** to declare one
([creating-a-reception.md](creating-a-reception.md)).
