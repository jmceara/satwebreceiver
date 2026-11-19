# ADR-023 — Simple reception setup by default, the full editors as the advanced mode

- **Status:** Accepted; extended by [ADR-026](ADR-026-global-interface-mode.md) (the mode became global, its switch moved to *Configuration → Interface*)
- **Date:** 2026-11-14 (decision of the project owner, recorded with tasks 232–234)

## Context

Since tasks 203–207 the station is configured through typed controls only
([ADR-018](ADR-018-no-code-in-the-interface.md)). Two parts of the configuration are still too much for
the main user, an operator who is not a radio or software specialist:

- To receive a satellite the operator must configure the receiver in the *SDR* section, then
  declare a reception in the *Pipelines* section. This means choosing a plugin and a pipeline, naming the
  reception as an identifier, choosing the source and the satellite, and facing every stage
  parameter of the chain (about 30 numeric fields for GOES HRIT). Nothing in that form is needed for
  a normal reception: the defaults of the plugin are the tuned values.
- A saved reception is read only when the application starts
  ([user guide](../../user-guide/goes-hrit-reception.md)), so a new reception does nothing until a
  restart. The products always go to `<dataDir>/products`, and the operator cannot choose the folder
  without moving every other file of the data directory.

The project owner reported on 2026-11-14 that a basic reception could not be configured on a
Windows computer with an RTL-SDR. The immediate defect was fixed by task 231. The owner asked for a simple
mode, used by default, in which a lay operator chooses only the receiver, the satellite and the
folder of the products. The present editors stay available for advanced users.

## Decision

- **Two modes of the reception setup.** *Simple* is the default. *Advanced* is the current
  *SDR* and *Pipelines* editors, unchanged. The mode is a preference of the viewer, kept in the
  browser. It is not a station setting, because it changes nothing on the station. Switching modes never
  changes or loses a setting: both modes edit the same `sdr.devices` and `pipelines.instances`.
- **Simple mode asks for three things.** It asks for the receiver (one of the devices detected
  now), the satellite (the profiles that some available plugin supports) and the folder of the products.
  Everything else is derived, and the derivation is visible on a summary before confirming:
  - the plugin and pipeline, from the plugin that supports the satellite. With more than one
    candidate, the first pipeline the plugin declares, chosen by the station and never typed;
  - the reception name, generated as a valid identifier from the satellite and the receiver
    (`goes-19-rtlsdr`, then `-2`, `-3` when taken);
  - every stage parameter at the plugin's default (nothing is stored);
  - `autostart` on;
  - the receiver settings, when the device is not configured yet: a sample rate that the pipeline
    accepts, chosen from the device's capabilities (the lowest supported rate at or above the pipeline's minimum), and
    the default gain. **Bias-T stays off** unless the operator turns on the one switch the
    simple mode shows for it, with the warning of
    [the SDR configuration guide](../../user-guide/sdr-configuration.md). Powering a cable is never
    implicit.
- **Simple mode shows what the station already does.** It lists the existing receptions with their state and
  offers *Start*, *Stop* and *Remove*. A reception that uses a non-default parameter or
  a playback file is listed as *configured in advanced mode* and is not edited in simple mode.
- **A saved reception applies without a restart.** Saving `pipelines.instances` registers the
  instances that were added, re-registers those that changed and are not running, and removes those
  that were removed and are not running. A running instance that changed keeps running with its old
  configuration and is marked *restart needed* until it is restarted from the interface. A new
  instance with `autostart` starts at once when its source is available. This applies to both modes.
- **The folder of the products is a station setting.** A new option `storage.productsDir` takes an
  absolute path or a path relative to the data directory, with `products` as the default (the current location). It
  follows the path rules of the security baseline (no traversal, no system directory) and is
  applied when no reception is running. It is not a per-reception setting: the products are already
  separated by plugin and satellite below it.
- **The rules stay on the server.** Simple mode adds no validation of its own. It builds the
  same documents and shows the server's problems on its controls. Nothing in it simulates a
  capability the station lacks (AGENTS.md): a receiver
  whose driver is not built in, or a satellite with no available plugin, is shown with its standard
  state and cannot be chosen.

## Consequences

- Three tasks: 232 (applying saved instances without a restart, backend), 233
  (`storage.productsDir`, configuration and product store) and 234 (the simple-mode interface, which depends
  on both).
- `pipelines.instances` stops being a restart-required option. The schema metadata, the hint
  "Receptions are read when the station starts" and the user guide change with task 232.
- The configuration document gains one additive option (`storage.productsDir`) and no
  migration: an absent option means the current location.
- Starting a reception connects its receiver when discovery lists it and it is not connected (found by task 234: until
  then a device was connected only at startup, so a receiver added from the interface needed a restart). The pipeline
  manager gets a source connector injected by the composition root; the plugin contract and the REST API are unchanged.
- The plugin contract gains nothing. The derivation uses what plugins already declare
  (`supportedSatellites`, `availablePipelines`, stage parameter defaults, minimum sample rate).

## Alternatives considered

- **Only make the advanced form shorter** (collapse the parameters, generate the name). Rejected
  as the only change: it still asks for a plugin and a pipeline, which a lay operator cannot choose,
  and it still needs a restart. These improvements may still be made to the advanced form.
- **A per-reception output folder.** Rejected: it changes the product sink contract of every
  plugin, and two receptions of the same satellite would need a rule for collisions. A station-wide
  folder, already split by satellite, covers the request.
- **Restart the application automatically after saving.** Rejected: a restart stops every running
  reception, and the restart capability is not available on every platform.
- **A separate "setup wizard" page outside Configuration.** Rejected: it adds a second place to
  edit the same settings. Simple mode is the default view of the same section.
