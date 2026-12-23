# Satellite Manager

The **Satellite Manager** (menu *Processing*) lists the satellite profiles the application knows and
selects the satellite the reception uses. A profile describes one satellite: who operates it, its orbit,
whether it is transmitting, and each of its transmissions (frequency, polarization and the protocol that
decodes it).

## What you see

- **Active satellite.** One line per pipeline (today only the pipeline called `default`): the satellite,
  its status, and whether it was selected by you or is only a suggestion.
- **Satellite profiles.** One row per profile with the operator and the status; *Active* marks the one a pipeline uses. *Suggested* marks the
  profile the application would propose; *Synthetic example, not real data* marks an invented example
  that is never real information.
- **Details.** Choose a profile to see its values in three sections: *Overview*, *Transmissions* (one block per transmission) and *Receptions* (the pipelines that use it). **Every verified value shows where it was checked and
  the date of the check** (*Source* and *Checked on*). If a value is old or you doubt it, the source tells
  you where to look.

This version includes GOES-16, GOES-18 and GOES-19, Meteor-M N2-3 and N2-4 ([guide](meteor-lrpt.md)) and JCSAT-2B, which relays the
Himawari images ([guide](himawaricast.md)). GOES-19 (East) and GOES-18 (West) are marked
*Transmitting*; GOES-16 is the on-orbit spare, marked *Standby*, and is never suggested. Their status was
checked on the NOAA OSPO pages on 2026-11-12 and can change: the *Source* and *Checked on* fields of each
profile say where and when. If the list says *No satellite profiles are included in this version*, there
is nothing to select; the application never shows a satellite it has no verified data for.

## First use

Nothing is selected when the application starts for the first time. The Satellite Manager suggests the
first profile, in alphabetical order of its identifier, whose status is *Transmitting*. The suggestion is
only shown: nothing is stored or used until you press **Select as active satellite**. A satellite that is
not transmitting is never suggested.

## Selecting a satellite

1. Choose the profile in the list.
2. Press **Select as active satellite**. The choice is saved with the rest of the configuration.

You can select a satellite that is not transmitting (for example a standby satellite you want to watch).
The page then says *This satellite is not transmitting* and shows its status, because no signal is
expected from it.

If someone else saved a configuration change after you opened the page, nothing is saved and the page
asks you to load the current state and select again.

## Corrected frequencies

If a published frequency is wrong for your station, correct it in *Configuration → Satellites →
Satellite frequency overrides*, one `profile/transmission=hertz` line per correction, for example
`example-geo-1/main=1700123000`. The Satellite Manager then shows the corrected frequency marked
**Operator override**, next to the verified one. The profile itself is not changed, and removing the line
brings the verified value back.

## Messages you may meet

| Message | Meaning |
|---|---|
| *Some profile files were not accepted* | A profile file included with the application failed its check and is skipped; the rest work. The technical reasons are in English; report them to the project |
| *Some overrides match nothing* | A frequency override names a profile or transmission that does not exist; it is stored but not used |
| *The stored selection ... is no longer available* | The selected profile is not part of this version any more; the suggestion is shown instead |

Reference for the options and for how the profiles are stored:
[configuration reference](../operations/configuration.md) and
[swr-satellite](../modules/swr-satellite.md).
