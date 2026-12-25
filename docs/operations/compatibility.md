# Compatibility of satellites and transmissions

What reception the station declares, per satellite transmission, and the test that supports it. A
transmission is **declared compatible** only after a **Level 2** test: a real signal received through
SatWebReceiver with a supported receiver and antenna, recorded with equipment, platform, date and result
([testing.md](../development/testing.md#hardware-two-levels)). Decoding recordings (Level 1) is necessary but not
enough. Receivers have their own record in [../hardware/](../hardware/INDEX.md).

**Platforms of the release archives.** Linux x86_64: the archive starts, serves the interface and streams from
the simulated receiver on clean Debian 11, Ubuntu 22.04 and Debian 13 containers (task 136). Linux ARM64: the same checks on emulated Debian 11 and 13 and on a Raspberry Pi 3 (task 138). Windows x86_64: the archive passed its smoke test on the Windows 11 computer that built it, not on a
clean Windows (task 137). No reception with a real receiver was tested with any of the archives.

**Platforms.** Raspberry Pi 5: expected to run (same 64-bit ARM build as the Raspberry Pi 3 and 4) but **not
tested**; no board is available for tests.

| Satellite and transmission | Plugin | Declared compatible | What was tested | Record |
|---|---|---|---|---|
| GOES-R series, HRIT | `goes-hrit` | See its record | Recordings of the station decoded and compared with Goestools; real reception status in its record | [goes-hrit-compatibility.md](../protocols/goes-hrit-compatibility.md#real-reception-test) |
| Meteor-M N2-3, LRPT (OQPSK 72k, 137.9 MHz) | `meteor-lrpt` | **No** | Level 1 only: a third-party recording of the older Meteor-M N2 (QPSK mode) decoded to channel images and an RGB composite; the OQPSK mode of this satellite decoded only on synthetic passes. No real signal received (no 137 MHz antenna at the station) | [swr-plugin-meteor-lrpt.md](../modules/swr-plugin-meteor-lrpt.md#reference-recording) |
| Meteor-M N2-4, LRPT (OQPSK 72k, 137.9 MHz) | `meteor-lrpt` | **No** | As N2-3 | [swr-plugin-meteor-lrpt.md](../modules/swr-plugin-meteor-lrpt.md#reference-recording) |
| JCSAT-2B, HimawariCast (DVB-S2, 4 148 MHz) | `himawaricast` | **No** | Synthetic signals only; the file layers on datagrams and image segments received by others in 2020. No recording of the signal exists in the project and its station is outside the coverage | [himawaricast.md](../protocols/himawaricast.md#feasibility) |

**Meteor-M, what a Level 2 test needs.** A right-hand circular 137 MHz antenna, a supported receiver
(RTL-SDR Blog V3 or Airspy Mini), the station location and fresh orbital elements; a gated reception of
the satellite ([meteor-lrpt.md](../user-guide/meteor-lrpt.md)) left running over a predicted pass. The
record states the satellite, the pass (predicted rise, set and maximum elevation, and the times the
reception started and stopped), the receiver, the antenna, the platform, the frames and packets decoded,
the channel images and their gaps. Only then is the row changed.

**HimawariCast, what a Level 2 test needs.** A station in the coverage area (Asia, Oceania, Pacific) with the
equipment of the [user guide](../user-guide/himawaricast.md#what-you-need); task
375 says what to record.
