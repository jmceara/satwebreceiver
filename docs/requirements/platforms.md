# Requirements — platforms and hardware

## Required platforms

Raspberry Pi 3, Raspberry Pi 4, Raspberry Pi 5, Linux ARM64, Linux x86_64, and Windows x86_64. All
with a 64-bit operating system. There is no 32-bit support.

## Performance profiles

The system identifies the platform it runs on and adapts the performance settings. Specific
profiles for: Raspberry Pi 3, Raspberry Pi 4, Raspberry Pi 5, Linux computers, and Windows
computers.

Differences to consider: processing capacity, number of cores, available memory, SIMD instructions,
memory bandwidth, storage performance, and resources for parallel processing.

- Do not assume that Raspberry Pi 5 resources exist on the Raspberry Pi 3.
- The application works properly on limited hardware, prioritizing continuity of reception.

## Controlled degradation

Under high load, prioritize: (1) SDR sample acquisition; (2) preservation of the reception
buffers; (3) processing and decoding; (4) storage of the received data; (5) updating of the
operational information; (6) secondary visual updates.

Non-essential features may reduce their update rate. The interface never compromises reception.
Implementation: [../architecture/data-flow.md](../architecture/data-flow.md#controlled-degradation).

## Support declaration

Support for a platform is declared only after validation on that platform itself (Phase 13);
compiling on another platform does not count.
