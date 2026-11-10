# Requirements — SDR Hardware Abstraction Layer

## Objective

Independent layer for managing the receivers (SDR-HAL). The rest of the system does not depend on
manufacturer or model.

## Priority devices

1. Airspy Mini · 2. Airspy · 3. RTL-SDR Blog V3 · 4. PlutoSDR.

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

## Tests

Simulated driver and IQ file driver for tests without hardware; tests with real hardware are marked
separately ([../development/testing.md](../development/testing.md#hardware-two-levels)).
