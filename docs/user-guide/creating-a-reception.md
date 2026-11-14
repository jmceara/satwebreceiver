# Creating a reception

A **reception** is one processing chain (a plugin's pipeline) fed by one source, for one satellite. You
create receptions in the **Configuration** page, section **Pipelines**, with lists and switches: you never
type JSON or any other code. Brazilian Portuguese version: [creating-a-reception.pt-BR.md](creating-a-reception.pt-BR.md).

## Before you start

- **A source.** Either a receiver you configured (see [sdr-configuration.md](sdr-configuration.md)) or a raw
  IQ file you declared for playback (Configuration, section *SDR*, *Playback files*; see
  [iq-recording.md](iq-recording.md#playing-a-recording-back)). Only configured receivers and declared files
  are offered.
- **A satellite profile**, if you want one ([satellite-manager.md](satellite-manager.md)). It is optional.

## Create one

1. Open **Pipeline Manager** and press **New reception**, or open **Configuration**, section **Pipelines**,
   and press **Add a reception**.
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
8. **Parameters.** Each stage of the pipeline shows the parameters it accepts, with their unit, range and
   whether a change applies live or needs a restart. The default is already in effect: change only what
   you need. *Reset to default* puts a parameter back; a value equal to the default is not stored. A stage the
   application cannot describe says so and keeps its defaults.
9. Press **Done**, then **Save**. Changes to receptions affect the reception, so you are asked to confirm.

Changing the plugin clears the pipeline, the satellite and the parameters, because they belong to the plugin
you replaced.

## After saving

Receptions are read when the station starts, so a saved reception **applies after the next restart** (the
Configuration page tells you when one is pending). After the restart it appears in the
[Pipeline Manager](pipeline-manager.md), where you start it.

A reception can only start when its source is connected and configured: connect and configure the receiver (or
the playback file) in the SDR page first. Otherwise the Pipeline Manager shows the instance in the *Error*
state with the reason *source is not connected and configured*. A receiver can feed one reception at a time.

## Edit, duplicate and remove

- **Edit** opens the same form. Saving applies after the next restart.
- **Duplicate** makes a copy under a free name (`name-copy`) that does not start with the application, since
  it shares the source of the original. Choose another source before using both.
- **Remove** asks for confirmation. A reception that is running or starting cannot be removed: stop it in the
  Pipeline Manager first. Products already received are not deleted.

If an option is marked, correct it: the page puts each problem the station finds on the control that caused it.
