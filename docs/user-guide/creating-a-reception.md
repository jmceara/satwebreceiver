# Creating a reception

> This page describes the **Advanced mode** (turn on *Advanced mode* in **Configuration → General**). Most operators only need the simple
> setup: choose the receiver, the satellite and the products folder in **Configuration → Reception**
> ([GOES HRIT reception](goes-hrit-reception.md#2-set-up-the-reception)).

A **reception** is one processing chain (a plugin's pipeline) fed by one source, for one satellite. You
create receptions in the **Pipeline Manager**, with lists and switches: you never type JSON or any other code.
The *Pipelines* section of the Configuration page only links there. Brazilian Portuguese version: [creating-a-reception.pt-BR.md](creating-a-reception.pt-BR.md).

## Before you start

- **A source.** Either a receiver you configured (see [sdr-configuration.md](sdr-configuration.md)) or a raw
  IQ file you declared for playback (Configuration, section *SDR*, *Playback files*; see
  [iq-recording.md](iq-recording.md#playing-a-recording-back)). Only configured receivers and declared files
  are offered.
- **A satellite profile**, if you want one ([satellite-manager.md](satellite-manager.md)). It is optional.

## Create one

1. Open **Pipeline Manager** and press **New reception**.
2. **Name.** Lowercase letters, digits and hyphens. It identifies the reception in the Pipeline Manager and
   must be different from the other receptions.
3. **Plugin.** The protocol decoder, for example *GOES-R HRIT*. A plugin that cannot run is listed with its
   state and cannot be chosen.
4. **Pipeline.** One of the processing chains the plugin offers. The list appears after you choose the plugin.
5. **Source.** A configured receiver (shown with its state: *free*, *in use*, *error*, *not detected*) or a
   playback file.
6. **Satellite.** Only the satellites the plugin supports are listed. Choose *none* if the reception does
   not serve a particular satellite.
7. **Start with the application.** Switch it on to start the reception when the station starts.
   **Start and stop with the passes of the satellite** is the alternative for a satellite that is not
   geostationary (Meteor-M): the station starts the reception the chosen number of seconds before each
   predicted pass and stops it the chosen number of seconds after it. It needs a satellite, the station
   location and fresh orbital elements ([Orbit page](antenna-alignment.md#orbit-page)); without them no pass is
   started and the [log](logs.md) says why.
8. **Parameters.** Each stage of the pipeline shows the parameters it accepts, with their unit, range and
   whether a change applies live or needs a restart. The default is already in effect: change only what
   you need. *Reset to default* puts a parameter back; a value equal to the default is not stored. A stage the
   application cannot describe says so and keeps its defaults.
9. Press **Done**, then **Save**. Changes to receptions affect the reception, so you are asked to confirm.

Changing the plugin clears the pipeline, the satellite and the parameters, because they belong to the plugin
you replaced.

## After saving

A saved reception **applies at once**: you do not restart the station. It appears in the
[Pipeline Manager](pipeline-manager.md) within a second, where you start it. With **Start with the
application** on, it starts by itself as soon as its source is connected and configured.

A reception can only start when its source is connected and configured: connect and configure the receiver (or
the playback file) in the SDR page first. Otherwise the Pipeline Manager shows the instance in the *Error*
state with the reason *source is not connected and configured*. A receiver can feed one reception at a time.

## Edit, duplicate and remove

- **Edit**: choose the reception in the Pipeline Manager and open **Settings**
  ([pipeline-manager.md](pipeline-manager.md#changing-the-settings)). Saving applies at once to a reception
  that is not running. A reception that is running is never interrupted by a save: it keeps running as it was
  and is marked **Restart needed**; press **Restart** (or stop it and start it again) to use what you saved.
  The name cannot be changed: renaming a reception is removing it and adding a new one.
- **Duplicate** makes a copy under a free name (`name-copy`) that does not start with the application, since
  it shares the source of the original. Choose another source before using both.
- **Remove** asks for confirmation. A reception that is running or starting cannot be removed: stop it first.
  A removed reception disappears from the Pipeline Manager when it is saved. Products already received are not
  deleted.

If an option is marked, correct it: the page puts each problem the station finds on the control that caused it.
