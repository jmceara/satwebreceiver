# Requirements — SDR Hardware Abstraction Layer

## Objective

Independent layer for managing the receivers (SDR-HAL). The rest of the system does not depend on
manufacturer or model.

## Priority devices

1. Airspy Mini · 2. Airspy · 3. RTL-SDR Blog V3. (PlutoSDR support was removed on 2026-11-22 by decision of the project owner (no Bias-T); task 043 was withdrawn; SoapySDR can still reach one.)

Libraries to evaluate: libairspy, librtlsdr, libiio, SoapySDR, and other specific ones when
necessary. Direction: native drivers for the main devices and SoapySDR as an alternative for
additional devices; the final decision is based on compatibility and performance tests
([ADR-009](../architecture/decisions/ADR-009-sdr-hal-native-drivers.md)).

## Standardized interface

Operations of the common contract: Discovery, Connect, Disconnect, Configure, SetFrequency,
SetSampleRate, SetBandwidth, SetGain, SetAGC, SetBiasTee, StartStream, StopStream, ReadSamples,
GetCapabilities, GetDeviceStatus.

Each device reports its actual capabilities. Support for a nonexistent feature is not simulated.

## Bias-T

When supported by the device: identify the support; allow enabling and disabling; report
limitations; block incompatible commands; display the actual state. Do not assume that every device
has Bias-T.

## Additional features

Automatic detection; identification of manufacturer and model; handling of busy devices; automatic
reconnection; handling of unexpected disconnection; temperature monitoring when available; sample
loss monitoring; device-specific settings.

Device management is centralized, avoiding concurrent access to the same SDR.

## Remote receivers

Owner's requirement of 2026-11-21 (tasks 278–286, decision in [ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md)):

- Receivers served over the network are sources like a local device: first rtl_tcp and SpyServer, later SoapyRemote
  and, optionally, SDR++ Server. The host may be the station itself (`localhost`) or another machine.
- Several remote sources on different hosts and protocols may feed different pipelines at the same time (for example
  a pipeline on the SpyServer of host A and another, for another satellite, on the rtl_tcp of host B).
- The host is not always on. A lost connection (network failure, host switched off, silence) and a host that is off
  when the station starts are retried automatically with a configurable policy per source; when the host answers
  again the source reconnects, its settings are re-applied and its pipeline continues without the operator.
- A different receiver behind the same address that is still compatible is accepted with a warning only.
- A SpyServer controlled by another client is connected in read-only mode.
- Remote sources count in the configured limit of connected devices (`sdr.maxConnectedDevices`).

## Tests

Simulated driver and IQ file driver for tests without hardware; tests with real hardware are marked
separately ([../development/testing.md](../development/testing.md#hardware-two-levels)).
