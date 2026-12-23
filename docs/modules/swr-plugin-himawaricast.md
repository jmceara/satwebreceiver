# swr-plugin-himawaricast

HimawariCast plugin (`crates/swr-plugin-himawaricast`), layer 3 ([modules.md](../architecture/modules.md)).
Epic 178; protocol: [himawaricast.md](../protocols/himawaricast.md).

## Purpose and state

Files and images of the HimawariCast broadcast. Delivered by task 369: the files from the datagrams and
their decompression. Not registered in the application yet (task 374): no pipeline of it can be started.
**Nothing was ever received by this software**; the file layer is verified on datagrams and files received
by someone else in 2020.

## Layer and allowed dependencies

Layer 3: `swr-core`, `swr-dsp`, `swr-decoder` and `swr-plugin`; none is used by task 369. `proptest` and
`sha2` in tests only. Enforced by `crates/app/tests/dependency_direction.rs`.

## Files from datagrams

`fazzt::Datagram::parse` reads one UDP payload (rows HC-FZ-01 to -03): information, content or complete. It
refuses a length field that disagrees with the datagram, an unknown type, a part size other than 1 411
octets, a length above 16 MiB or above what the parts sent can hold, and a name that is not safe as a file
name (ASCII letters, digits, `.`, `_`, `-`, no leading dot).

`fazzt::FileAssembler` puts files together in any order of arrival and reports each once:

| Event | When |
|---|---|
| `Received` | every part that **holds** the file has arrived; the redundant parts (HC-FZ-05) are not waited for and not used |
| `Incomplete` | the *complete* datagram, two minutes without a datagram of the file, the bounds, or `finish` closed it with a part missing; the name is absent when no information datagram arrived. The data is discarded |

- Bounds: 64 open files and 64 MiB buffered; the file idle the longest is closed first.
- Age is counted in datagrams (263 per second of the broadcast), never by a clock, so a recording gives the
  same files at any speed.
- The identifiers of the last 256 closed files are remembered: a late datagram opens nothing.

## Decompression

`bzip2::decompress(data, limit)` restores a file of one stream or several (HC-FILE-01). Every block and
stream checksum is verified, the output is bounded, and a file that fails gives an error and no data. The
obsolete randomized blocks are refused. Why it is the project's own code:
[dependencies.md](../development/dependencies.md#bzip2-task-369).

## Tests

| Test | Checks |
|---|---|
| `tests/fazzt.rs` | the reference set: 18 files announced, 474 content datagrams joined into the bzip2 stream of the manifest, bit exact; loss, repetition, order, interleaved files, bounds, refused fields; property: a file is delivered exactly when every part that holds it arrived; arbitrary datagrams |
| `tests/bzip2.rs` | files written by libbzip2; the three received files against the SHA-256 of the manifest; every cut and every changed bit of a file; the output bound; arbitrary octets |

Known gap: no received file has both its information and its content datagrams, so the join of the two is
tested with the real files cut into datagrams by the test.
