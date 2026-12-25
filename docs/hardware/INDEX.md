# Hardware — index

SDR receivers, the particularities of each device and the record of tests with real hardware.

| Document | Purpose |
|---|---|
| [platform-linux-arm64.md](platform-linux-arm64.md) | Validation of the workspace on Linux ARM64 (task 126): environment, builds native and cross, level 1 report, differences from x86_64, issues |
| [platform-detection.md](platform-detection.md) | Runs of the platform detection test (task 153) on real machines |
| [sdr-overview.md](sdr-overview.md) | Overview of the SDR-HAL and driver table: device, library, license, feature, real-hardware test status |
| [airspy.md](airspy.md) | Airspy family over libairspy: library, thread safety, identification, capabilities with sources, sample type, loss, Bias-T, errors, real-hardware record (Airspy R0/R2 and Airspy Mini, with the comparison table) |
| [rtl-sdr.md](rtl-sdr.md) | RTL2832U receivers (priority: RTL-SDR Blog V3) over the RTL-SDR Blog library: library variant, return values, thread safety, identification, capabilities with sources, sampling input, loss, Bias-T (raw, forced by EEPROM), errors, real-hardware record |
| [soapysdr.md](soapysdr.md) | Devices without a native driver over SoapySDR (optional): library, thread safety, discovery, identity and precedence, capabilities taken from the module, Bias-T settings, stream and loss, errors, tests and what was not tested |
| [rtl-tcp.md](rtl-tcp.md) | RTL-SDR served by `rtl_tcp` (remote source, ADR-034): protocol read from the osmocom and RTL-SDR Blog sources, command codes, server variants, capabilities from the greeting, identity, loss, errors, bandwidth, real-server record |
| [spyserver.md](spyserver.md) | Receivers served by Airspy SpyServer (remote source, ADR-034): protocol 2.0.1700 read from public clients, handshake and validation, capabilities from `DEVICE_INFO`, read-only mode and hand-over, identity, loss, errors, bandwidth by decimation, real-server record |
| [results/README.md](results/README.md) | Result files of the hardware campaign (task 045), one JSON file per run; summarized in [sdr-overview.md](sdr-overview.md#campaign-results) and in the device documents |

Planned for Phase 4:

| Document | Purpose | Created in |
|---|---|---|
| [performance-389.md](performance-389.md) | Figures of task 389 on the Pi 3, the Pi 4, the PC and WSL |

Each document records the tests with real hardware (equipment, platform, date, result);
compatibility is declared only with that record.

Related: requirements in [../requirements/sdr-hal.md](../requirements/sdr-hal.md); decision in
[../architecture/decisions/ADR-009-sdr-hal-native-drivers.md](../architecture/decisions/ADR-009-sdr-hal-native-drivers.md).
