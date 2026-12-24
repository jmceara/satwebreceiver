# Retention policies

The station keeps every file it receives until you decide otherwise, with one exception: the large USRG GeoColor and USRG GeoFusion composites (about 49 MB each) are kept for **2 days** by four ready policies named "Short retention: ..." (see [enhanced-products.md](enhanced-products.md)); change the age, switch them off or delete them in **Retention Policies**. A **retention policy** removes old files
for you, for example "keep the GOES-19 images of the last 30 days", or stores old images again in a smaller form
without losing a pixel ([compacting images](#compacting-images)). Removed files cannot be recovered. Removed files cannot be recovered.

Where: the **Simple mode** shows four ready choices in **Configuration → Storage** ([below](#the-ready-choices-simple-mode)).
Every policy, those choices included, is in the **Retention Policies** screen (menu *System*), an Advanced screen: turn on
**Advanced mode** in **Configuration → General** ([configuration.md](configuration.md#simple-and-advanced-mode)) to see it in
the menu; **Configuration → Storage** links to it. The screen lists the policies; each one opens on its **Overview** (what it
does in words, its limit, its schedule and its last run), with its **Settings** and its **Runs**. It follows the layout of list
screens you chose ([layout-styles.md](layout-styles.md)). Technical reference: [../operations/retention.md](../operations/retention.md).

## The ready choices (Simple mode)

**Cleaning up stored files** has a switch for each choice. Nothing is typed except a number.

| Choice | What it removes |
|---|---|
| **Delete files that are not images** | The stored files that are not satellite images: text, EMWIN, DCS and the like, of any age. With *Keep only images* on, new files of these kinds are no longer stored; this cleans what was stored before |
| **Delete incomplete images** | The images that arrived with parts missing. An image still being received is never touched |
| **Delete received images older than** *N* days or weeks | The received images (and the versions made from them) older than that |
| **Keep at most** *N* GiB | The oldest received files, until what is left fits in that size |

Switching a choice on **deletes nothing**. The station shows *This would delete N files (X)* and waits:

- **Delete now** removes those files once and switches the choice off again.
- **Keep deleting automatically** removes them and keeps checking every hour.
- **Cancel** leaves everything as it was.

A choice that is on shows *On: checked every hour*; switch it off to change its number. Each choice is an ordinary
retention policy: the **Retention Policies** screen lists it (as *Delete files that are not images* and so on) and can change it.
Removed files cannot be recovered.

## Creating a policy

1. In **Retention Policies**, select **Add policy**.
2. Give it an identifier (lowercase letters, digits and hyphens; it cannot be changed later) and a name.
3. Choose the **action**: *Delete*, *Compact (lossless)* ([below](#compacting-images)), or *Reduce fidelity* ([below](#reducing-fidelity)).
4. Choose the files: *Received products*, *Derived versions* or both. Then tick the **satellites** (from your satellite
   profiles) and the **product types** (the types in your store with how many files each has, and the types the
   receiver can deliver, grouped as *Images* and *Other files*); each list starts with **All**, and ticking nothing means
   all. Tick **Status** *complete* or *incomplete* to act only on those images (an image still being received is never
   selected, and files that have no status, such as text, are not selected by it).
5. Choose what to keep: a **maximum age** (a number and *Minutes*, *Hours*, *Days* or *Weeks*, from 5 minutes), a **maximum
   total size** (a number and *MiB*, *GiB* or *TiB*), or a **maximum number of files**. The oldest files beyond the limit
   are the ones removed.
6. Choose how often it is checked: **Check every** a number of minutes, hours, days or weeks (from 5 minutes to 52 weeks;
   it starts at the interval of the section, 1 hour by default).
7. Read the sentence under the form: it says in plain words what the policy does, for example *Delete received files of
   GOES-19 and GOES-18, types EMWIN text and DCS, older than 12 hours, checked every 1 hour.*
8. Select **Save**. The policy is saved **disabled**: nothing is removed yet, and the screen opens it.

To change a policy, open it and its **Settings**: the same fields in four groups (*Policy*, *Files it acts on*, *Limit*,
*Schedule*), with **Save** and **Discard** at the end; the identifier cannot be changed. Leaving the policy with changes not
saved asks first. A problem is shown at its field.

Two policies cannot set the same kind of limit on exactly the same files. Policies made before this version keep working:
their single satellite and product type appear ticked in the lists, and saving them stores the new form.

## Enabling a policy

Open the policy and select **Enable…**. A window lists the files the policy would remove now, oldest first, with how many and how much
space. A file that is no longer on disk is shown as *Unavailable (missing)*. Check the list, then select **Enable the
policy**. From then on the policy runs at its own schedule (*Check every*; every 60 minutes for a policy that has none:
*Retention evaluation interval* in the same section).

If you change what a policy selects (its files, status or limit), it is disabled again and you review its preview before
enabling it. Renaming it or changing how often it is checked keeps it enabled.

## Running a policy now

For an enabled policy, select **Run now…**, check the list and select **Delete these files now**. While it runs the policy
shows *Running*, and no other policy can be run. The result appears in the **Runs** of the policy: when it ran, who started it,
how it ended, how many files were removed, the space released and the errors (the runs of a policy among the latest 100 of
the station).

## Compacting images

An image you received is stored as a PNG. **Compact (lossless)** stores it again as lossless WebP, which is often a
little smaller, **without changing a pixel**: before replacing a file the station decodes the new one and compares
every pixel with the original, and it keeps the original if anything differs or if the new file is not at least 2 %
smaller. It applies to *Received products*, by **maximum age** only (the editor fixes both and offers no status), and only to images of 8 bits
or fewer; other products and 10-bit images are left as they are.

The window of **Enable…** and **Run now…** lists the images and how large they are now, and shows an **estimated
saving** made by really encoding a few of them (it says "estimate from N samples"; the run records the real saving).
After a run, the **Runs** of the policy show how many files were compacted, the space saved and how many were *left as
received*. The picture, its thumbnails and its zoom do not change; the file is no longer the PNG that was received, so
the download of the image is a WebP file. Each compaction is in the image's history ("Compacted (lossless)", with the
sizes before and after). A compaction cannot be undone, but no pixel is lost.

## Reducing fidelity

**Reduce fidelity** replaces each old image original by a **smaller version of lower fidelity**, to keep an archive of
old images without the space the originals take. **It cannot be undone: the resolution or the quality that is lost is
gone for good**, and so is the original file. It is the only action that changes what you received, so it asks more of
you than the others.

- It applies to *Received products* by **maximum age** only, and the age must be **at least 7 days**. A new policy is
  created disabled, as every policy.
- You choose the **resolution** (full, half or a quarter: width and height divided by 1, 2 or 4) and the **encoding**:
  *JPEG* with a quality from 60 to 95 (lossy), or *WebP lossless* (the display values, 8 bits, only for a reduced
  resolution; for the full resolution use *Compact (lossless)*, which keeps every pixel).
- An image with more than 8 bits is stored as the display values (the same mapping the viewer uses); the product says
  so. Images with colour and transparency, derived versions and files that are not images are left as they are. An
  image is replaced only when the result is at least 2 % smaller, and an image that was just used to make an enhanced
  product is left for a day.
- **Enable…** and **Run now…** show how many images and how much space the policy selects now, an **estimated saving**
  (made by really reducing a few of them) and, in red, that it cannot be undone. The button stays disabled until you
  type the word shown on the screen. An enabled policy then runs on its schedule without asking again.
- A reduced image shows **Reduced** in the gallery, in the latest images and in the viewer. Its information panel gives
  the parameters (resolution divided by N, JPEG quality or lossless) and the **original dimensions and size**; the
  history has a "Reduced" entry. A reduced image is not reduced again with the same settings, and one made with other
  settings can be tried again. The checksum of what was received is no longer kept, because those bytes no longer exist.

*Reduce the images older than 90 days to half resolution, JPEG quality 85.* Add a policy: action **Reduce fidelity**,
resolution **Half**, encoding **JPEG**, quality **85**, maximum age **90** days. Save, **Enable…**, read the list and
the estimate, type the word, **Enable the policy**.

## Examples

*Delete the incomplete images already stored.* Simple mode: switch on **Delete incomplete images**, check the preview,
**Delete now**. Advanced mode: a policy with **Status** *incomplete* and a maximum age of 5 minutes.

*Compact the images older than 30 days.* Add a policy: action **Compact (lossless)**, product type `image-abi`
(optional), maximum age **30** days. Save, **Enable…**, check the estimate and the list, **Enable the policy**.

*Delete the LRIT/HRIT files older than 7 days.* Add a policy: action **Delete**, files *Received products*, product
type *Original image files* (the original LRIT files of the images, kept only if **GOES HRIT: store unprocessed LRIT files** is on),
**Maximum age** 7 days. Save, **Enable…** and check the list: those files are deleted for good, the images made from them
are not touched. Two policies can coexist when they select different files or different kinds of limit.

## Disabling or removing

**Disable** stops the policy (a run in progress stops after its current batch); a disabled policy shows *Stopped*, an
enabled one *Available*. **Remove** asks first and removes the policy only: no file is deleted or changed.

## The search database of the received text

The station also records the text of the bulletins it receives in a search database, with its own retention (days, a size cap or the bulletin tiers) set in Configuration, Storage (`textIndex*`). It is separate from the policies above: a retention policy never touches it, and its rows follow the days and the size cap you set. New records wait in memory and are written to the card at an interval (60 seconds by default); see [the text index](../modules/text-index.md#retention). The bulletins and the DCS messages are recorded even when **Keep only images** is on and their files are not stored; such a bulletin has no file and is not touched by the bulletin retention above, only by the days and the size cap of the search database.

## What is never removed

Files received in the last ten minutes, the products of a reception in progress, an image still being received, and
IQ recordings (a compaction also leaves alone what is not an image of 8 bits or fewer). A file that cannot be removed stays where it is and is listed in the log and in the run's errors.
