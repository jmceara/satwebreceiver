# Hardware — index

SDR receivers, the particularities of each device and the record of tests with real hardware.

| Document | Purpose |
|---|---|
| [platform-detection.md](platform-detection.md) | Runs of the platform detection test (task 153) on real machines |
| [sdr-overview.md](sdr-overview.md) | Overview of the SDR-HAL and driver table: device, library, license, feature, real-hardware test status |
| [airspy.md](airspy.md) | Airspy family over libairspy: library, thread safety, identification, capabilities with sources, sample type, loss, Bias-T, errors, real-hardware record (Airspy R0/R2 and Airspy Mini, with the comparison table) |
| [rtl-sdr.md](rtl-sdr.md) | RTL2832U receivers (priority: RTL-SDR Blog V3) over the RTL-SDR Blog library: library variant, return values, thread safety, identification, capabilities with sources, sampling input, loss, Bias-T (raw, forced by EEPROM), errors, real-hardware record |

Planned for Phase 4:

| Document | Purpose | Created in |
|---|---|---|
| `plutosdr.md` | PlutoSDR: capabilities, limits, tests performed | L033 |

Each document records the tests with real hardware (equipment, platform, date, result);
compatibility is declared only with that record.

Related: requirements in [../requirements/sdr-hal.md](../requirements/sdr-hal.md); decision in
[../architecture/decisions/ADR-009-sdr-hal-native-drivers.md](../architecture/decisions/ADR-009-sdr-hal-native-drivers.md).
