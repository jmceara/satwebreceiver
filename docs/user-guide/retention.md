# Retention policies

The station keeps every file it receives until you decide otherwise. A **retention policy** removes old files
for you, for example "keep the GOES-19 images of the last 30 days", or stores old images again in a smaller form
without losing a pixel ([compacting images](#compacting-images)). Removed files cannot be recovered.

Where: **Configuration → Storage**, panel **Retention policies**, in the Advanced mode (turn on **Advanced mode** in
**Configuration → Interface**; see [configuration.md](configuration.md#simple-and-advanced-mode)). Technical reference:
[../operations/retention.md](../operations/retention.md).

## Creating a policy

1. Select **Add policy**.
2. Give it an identifier (lowercase letters, digits and hyphens; it cannot be changed later) and a name.
3. Choose the **action**: *Delete*, or *Compact (lossless)* ([below](#compacting-images)).
4. Choose the files: *Received products*, *Derived versions* or both, and optionally one satellite (for example
   `goes-19`) and one product type (as in the folder of the products, for example `image-abi`).
5. Choose what to keep: a **maximum age** in days, a **maximum total size** in MiB, or a **maximum number of files**.
   The oldest files beyond the limit are the ones removed.
6. Select **Save**. The policy is saved **disabled**: nothing is removed yet.

Two policies cannot set the same kind of limit on the same files.

## Enabling a policy

Select **Enable…**. A window lists the files the policy would remove now, oldest first, with how many and how much
space. A file that is no longer on disk is shown as *Unavailable (missing)*. Check the list, then select **Enable the
policy**. From then on the policy runs at every scheduled evaluation (every 60 minutes by default: *Retention
evaluation interval* in the same section).

If you change what a policy selects (its files or its limit), it is disabled again and you review its preview before
enabling it. Renaming it keeps it enabled.

## Running a policy now

For an enabled policy, select **Run now…**, check the list and select **Delete these files now**. The result appears
in **Run history**: when it ran, who started it, how it ended, how many files were removed, the space released and
the errors.

## Compacting images

An image you received is stored as a PNG. **Compact (lossless)** stores it again as lossless WebP, which is often a
little smaller, **without changing a pixel**: before replacing a file the station decodes the new one and compares
every pixel with the original, and it keeps the original if anything differs or if the new file is not at least 2 %
smaller. It applies to *Received products*, by **maximum age** only (the editor fixes both), and only to images of 8 bits
or fewer; other products and 10-bit images are left as they are.

The window of **Enable…** and **Run now…** lists the images and how large they are now, and shows an **estimated
saving** made by really encoding a few of them (it says "estimate from N samples"; the run records the real saving).
After a run, the **Run history** shows how many files were compacted, the space saved and how many were *left as
received*. The picture, its thumbnails and its zoom do not change; the file is no longer the PNG that was received, so
the download of the image is a WebP file. Each compaction is in the image's history ("Compacted (lossless)", with the
sizes before and after). A compaction cannot be undone, but no pixel is lost.

## Examples

*Compact the images older than 30 days.* Add a policy: action **Compact (lossless)**, product type `image-abi`
(optional), maximum age **30** days. Save, **Enable…**, check the estimate and the list, **Enable the policy**.

*Delete the LRIT/HRIT files older than 7 days.* Add a policy: action **Delete**, files *Received products*, product
type `lrit-image` (the original LRIT files of the images, kept only if **GOES HRIT: store unprocessed LRIT files** is on),
**Maximum age** 7 days. Save, **Enable…** and check the list: those files are deleted for good, the images made from them
are not touched. Two policies can coexist when they select different files or different kinds of limit.

## Disabling or removing

**Disable** stops the policy (a run in progress stops after its current batch). **Delete** removes the policy only:
no file is deleted or changed.

## What is never removed

Files received in the last ten minutes, the products of a reception in progress, an image still being received, and
IQ recordings (a compaction also leaves alone what is not an image of 8 bits or fewer). A file that cannot be removed stays where it is and is listed in the log and in the run's errors.
