# HimawariCast reference data

Catalogue of the HimawariCast reference sets (format: [reference-data.md](../../../docs/development/reference-data.md);
protocol: [himawaricast.md](../../../docs/protocols/himawaricast.md)). Task 368.
`crates/app/tests/reference_data.rs` checks every manifest here.

## Sets

| Set | Content | Category | Origin | Redistribution | Tasks |
|---|---|---|---|---|---|
| [himawaricast-fazzt-2020-07-06](himawaricast-fazzt-2020-07-06/manifest.json) | 176 file-information datagrams (18 files) and 474 consecutive content datagrams from the middle of another file, as received | incomplete | third-party: `sam210723/himawari-rx`, commit `f257b5b` | MIT | 368, 369, 370 |
| [himawaricast-hrit-segments-2020-09-20](himawaricast-hrit-segments-2020-09-20/manifest.json) | Three received files, bzip2 of HRIT: segment 10 of 10 of bands 5, 6 and 11 | incomplete | third-party: the same repository | MIT | 368, 369, 373 |

The licence of the source project is kept in [LICENSE-himawari-rx.txt](LICENSE-himawari-rx.txt).
`tools/inspect-fazzt.py` (Python standard library) reads both sets independently of the project's code and
prints the values the manifests expect.

**Coverage gaps.** No IQ recording and no transport stream of the service: the source project's
`.ts` recording of 2020-09-20 is named in its scripts but not published. No file whose information and
content datagrams are both kept; no image with all its segments. No data later than 2020 (open items H2 and H4
of the protocol document). A recording of a real reception closes them (task 375).
