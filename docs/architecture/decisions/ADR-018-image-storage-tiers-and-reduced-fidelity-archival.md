# ADR-018 — Image storage tiers and reduced-fidelity archival

- **Status:** Accepted (approved by the project owner on 2026-11-14)
- **Date:** 2026-11-14

## Context

A station that receives GOES HRIT continuously stores several gigabytes per day of images, LRIT/HRIT
files and other products. The project owner asked that products be received and stored at the
highest resolution available, and that the operator can configure compaction to save space,
including an automatic size reduction after a configurable age. ADR-006 and
[../../requirements/image-manager.md](../../requirements/image-manager.md) state that received
originals are never modified. Lossless re-encoding changes the bytes of a file but not its pixels;
a reduction of resolution or a lossy encoding loses information and contradicts ADR-006.

## Decision

1. **Received tier.** Every product is stored as received, at full resolution and bit depth, in a
   lossless format (tasks 085 and 087). Nothing in this ADR applies to a product younger than the
   configured minimum age.
2. **Display tier.** Thumbnails, previews and zoom tiles are regenerable files in the `cache/` area
   (tasks 089 and 205). They may be lossy. They are never presented as the original, and can be
   deleted and rebuilt at any time.
3. **Lossless compaction** (task 209). An image original may be re-encoded into a smaller lossless
   format when the decoded pixels are verified identical to those of the stored file before the old
   file is removed. The stored-file reference keeps the checksum of the received bytes and the
   checksum of the decoded pixels; the product history records the change. This is treated as a
   preservation of the original, not a modification: the image can always be returned bit-exact as
   pixels, but no longer as the received file bytes.
4. **Reduced-fidelity archival** (task 210). An explicit, operator-configured policy may replace an
   original older than a configured age by a reduced version (resolution divided by a factor, lossy
   encoding, or both). It is disabled by default, follows the same rules as retention (task 171:
   preview, confirmation, audit, protection rules), records the parameters and the checksum of the
   replaced file, and marks the product `Reduced` in the index. The interface always shows that a
   product is reduced, with its parameters.
5. ADR-006 is amended: "received originals are never modified" becomes "received originals are
   never modified, except by lossless compaction (ADR-018 item 3) or by an enabled reduced-fidelity
   archival policy (ADR-018 item 4)". The ADR-006 row in the index and the status line of
   ADR-006 carry the note "amended by ADR-018".

## Consequences

- Space use can be planned by the operator: full fidelity for recent data, reduced fidelity for old
  data, deletion only by retention.
- The image index gains the reception status value `Reduced` and the stored-file reference gains the
  fields for pixel checksum, reduction parameters and the replaced checksum (tasks 209 and 210 add
  them by migration).
- Re-indexing (task 088) must accept reduced and compacted files and must not report them as
  damaged.
- Tasks 209 and 210 implement items 3 and 4.

## Alternatives considered

- Never touch originals, delete only (current rule): simple, but the operator loses old data
  entirely when space runs out.
- Keep a reduced copy beside the original: uses more space, the opposite of the goal.
- Compress whole directories into archives (zip, tar.zst): the gallery and viewer would have to
  extract files to show them; random access is lost on the smallest platforms.
