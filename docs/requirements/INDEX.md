# Requirements — index

What the system must do, by area. They are the functional reference for tasks: a task cites the
file for its area and needs no material from outside the repository. A requirement changes only by
decision of the project owner, recorded in the file itself.

| Document | Area | Consult when |
|---|---|---|
| [platforms.md](platforms.md) | Platforms, hardware profiles, degradation | Startup, performance, Phases 1 and 13 |
| [sdr-hal.md](sdr-hal.md) | SDR receivers and abstraction layer | Phase 4 |
| [signal-processing.md](signal-processing.md) | DSP engine and reproducible processing | Phases 5 and 6 |
| [plugins-satellites.md](plugins-satellites.md) | Plugins, protocols, and satellite profiles | Phases 7 and 8 |
| [goes-hrit.md](goes-hrit.md) | First complete pipeline: GOES-R HRIT | Phase 8 |
| [web-interface.md](web-interface.md) | Web interface: principles and modules | Phase 2 and every new screen |
| [dashboard.md](dashboard.md) | Dashboard information and monitoring | Phases 2 and 3 |
| [spectrum-waterfall.md](spectrum-waterfall.md) | Spectrum analyzer and waterfall | Phase 5 |
| [antenna.md](antenna.md) | Antenna and alignment tools | Phase 11 |
| [image-manager.md](image-manager.md) | Image manager, viewer, and enhancement | Phases 9 and 10 |
| [configuration.md](configuration.md) | JSON configuration file | Phase 3 |
| [logging.md](logging.md) | Logs and diagnostics | Phases 1 and 3 |
| [backup.md](backup.md) | Backup, recovery, and retention | Phase 3 |
| [future.md](future.md) | Future features (do not implement in advance) | When assessing whether the architecture can accommodate an extension |

Related: organization in [../architecture/](../architecture/INDEX.md); sequence in
[../development/roadmap.md](../development/roadmap.md); security in
[../security/baseline.md](../security/baseline.md).
