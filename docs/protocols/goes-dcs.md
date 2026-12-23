# GOES DCS file (HRIT, type 130)

The Data Collection System relays the messages of environmental platforms (DCP: river gauges, weather
stations, buoys) through the GOES satellites. Since 2019 the GOES-R HRIT broadcast carries them in LRIT
files of **file type 130**, virtual channel 32, with the internal type `DCSH`. This document is the byte
layout the decoder of task 377 reads (`crates/swr-plugin-goes-hrit/src/dcs.rs`). All multi-octet binary
fields are **little-endian**, unlike the LRIT headers (big-endian).

## Sources and status

| Source | Used for |
|---|---|
| "HRIT DCS File Format", Microcom Design Inc. (revision 1, 2019), as summarized by the DCS handler of goestools in the fork by Carl Reinemann (`src/dcs/hrit_dcs.cc`) | the layout below; the design (CRC rules, filter, heard table) |
| 312 real files (14 915 messages) stored by this project's own reception of GOES-19 on 2026-11-18 | verification: every block CRC matched (see [Verification](#verification)) |

The layout was written from those two sources in our own words and parsed by our own code. The credit to
the authors is in [THIRD-PARTY-NOTICES.md](../../THIRD-PARTY-NOTICES.md).

## File

```text
FILE := FILE_HEADER(64)  BLOCK*  FILE_CRC32(4)
```

| Offset | Size | Field |
|---|---|---|
| 0 | 32 | File name, ASCII, space or NUL padded |
| 32 | 8 | Total file size, ASCII decimal, left justified, space padded (the size of the data field) |
| 40 | 4 | Source code (ASCII) |
| 44 | 4 | Internal type: `DCSH`. Anything else is not this format (the old LRIT DCS format ended in 2019) |
| 48 | 12 | Reserved |
| 60 | 4 | CRC-32 of octets 0 to 59 |

The last four octets of the file are the CRC-32 of everything before them. CRC-32 is the IEEE one used by zlib
(reflected polynomial `0xEDB88320`, initial value and final XOR `0xFFFFFFFF`).

## Block

```text
BLOCK := ID(1)  LENGTH(2)  HEADER  DATA  CRC16(2)
```

`LENGTH` is the size of the whole block, identifier and CRC included. The CRC-16 is CCITT-FALSE (polynomial
`0x1021`, initial value `0xFFFF`, no reflection, no final XOR) over the block without its own CRC. A block
with a length under 5 or beyond the end of the file ends the reading: nothing after it can be located.

| ID | Meaning | Header after the 3 octets of ID and length |
|---|---|---|
| 1 | DCP message | 36 octets |
| 2 | Missed message | 24 octets |
| other | Unknown | counted and skipped |

### DCP message header (offsets from the start of the block)

| Offset | Size | Field |
|---|---|---|
| 3 | 3 | Sequence number |
| 6 | 1 | Flags: bits 0–2 data rate (1 = 100, 2 = 300, 3 = 1200 baud, else undefined), bit 3 certification standard 2, bit 4 parity errors, bit 5 no end-of-transmission |
| 7 | 1 | Abnormal-message flags (ARM): bit 0 address corrected, 1 address uncorrectable, 2 address invalid, 3 PDT incomplete, 4 timing error, 5 unexpected message, 6 wrong channel |
| 8 | 4 | Platform (DCP) address, as corrected by the ground system; shown as 8 hexadecimal digits |
| 12 | 7 | Carrier start, BCD time |
| 19 | 7 | Message end, BCD time |
| 26 | 2 | Bits 0–9: signal strength in tenths of dBm (EIRP) |
| 28 | 2 | Bits 0–13: frequency offset in tenths of Hz, 14-bit two's complement |
| 30 | 2 | Bits 0–11: phase noise in hundredths of a degree RMS; bits 14–15: modulation index (1 normal, 2 high, 3 low, 0 unknown) |
| 32 | 1 | Share of good phase, in half percent |
| 33 | 2 | Channel word: bits 0–9 channel number, bits 12–15 spacecraft code (1 East, 2 West, 3 Central, 4 Test) |
| 35 | 2 | Source code of the ground system (`UP`, `NP`, `XE`, …) |
| 37 | 2 | Reserved |
| 39 | n | Message data, up to the CRC: the **first octet is a message type code** (low six bits), the rest is the platform's data, as received with the parity bit still set |

The *spacecraft code* names the GOES satellite that relayed the platform's message (East or West), not the
satellite of this reception: a GOES-19 station hears both because the HRIT stream carries them all.

### Missed message header

| Offset | Size | Field |
|---|---|---|
| 3 | 3 | Sequence number |
| 6 | 1 | Flags (data rate as above) |
| 7 | 4 | Platform address |
| 11 | 7 | Start of the window in which the message was due, BCD time |
| 18 | 7 | End of the window, BCD time |
| 25 | 2 | Channel word |

A missed-message block says the ground system expected a message and did not receive it; it is counted and
never stored in the message table.

### BCD time

Seven octets, fourteen digits **least significant digit first** (the low nibble of each octet comes first):
`mmm` (milliseconds, three digits), `SS`, `MM`, `HH`, `DDD` (day of the year, 1 to 366), `YY` (year since
2000). A digit above 9 or a field out of range makes the time absent (`NULL` in the database), not an error
of the message.

## Text form of the data

The database keeps the data as received (`payload`) and a printable form (`text`): the type code is
skipped, the parity bit (bit 7) is removed, carriage return, line feed and tab are kept and every other
control character is shown as `?`. Platforms send either **ASCII** text or **pseudo-binary** (six data
bits per character, shown as the character that carries them); the text of a pseudo-binary message is
readable only by the decoder of the platform's own network, which is out of scope: the message is stored as
sent.

## What the decoder does with damage

| Case | Result |
|---|---|
| Data shorter than 68 octets, or internal type other than `DCSH` | The file is counted as *unparsed*; nothing else happens |
| Block CRC mismatch | The block is counted (`crc_errors`) and skipped; the rest of the file is read |
| Header or whole-file CRC mismatch | The file is counted (`file_crc_errors`); each message is still judged by its own block CRC |
| Unknown block ID, or a block shorter than its header | Counted (`bad_blocks`) and skipped |
| Impossible block length, or the file ends inside a block | The file is counted truncated; the blocks before it are kept |

No input panics (a test feeds random and damaged data), and a file that does not parse never stops the
file handler: the raw file is delivered as before.

## Verification

- Synthetic files built by `dcs::testing` cover every field, its limits, each damage in the table above and a
  filter, in the tests of the plugin and of the application.
- **Real DCS:** the 312 files (624 files with their records) of the data directory of the owner's reception
  of GOES-19 (2026-11-18, 14 915 messages) were decoded with `tests/dcs_real.rs` (an ignored test, run by
  hand with `SWR_DCS_DIR`): every block CRC matched, every header CRC and file CRC matched, every message
  has valid times, a signal strength in range, a channel under 1024 and a spacecraft code from 1 to 4. That
  is a verification of the layout against real signal. **No real file is kept in Git**: the files are the
  stations' data and the repository holds none, so the check runs only where such files exist. The
  meaning of the platform data (sensor values) was not examined and is not decoded.
