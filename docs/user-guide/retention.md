# Retention policies

The station keeps every file it receives until you decide otherwise. A **retention policy** removes old files
for you, for example "keep the GOES-19 images of the last 30 days". Removed files cannot be recovered.

Where: **Configuration → Storage**, panel **Retention policies**. Technical reference:
[../operations/retention.md](../operations/retention.md).

## Creating a policy

1. Select **Add policy**.
2. Give it an identifier (lowercase letters, digits and hyphens; it cannot be changed later) and a name.
3. Choose the files: *Received products*, *Derived versions* or both, and optionally one satellite (for example
   `goes-19`) and one product type (as in the folder of the products, for example `abi-image`).
4. Choose what to keep: a **maximum age** in days, a **maximum total size** in MiB, or a **maximum number of files**.
   The oldest files beyond the limit are the ones removed.
5. Select **Save**. The policy is saved **disabled**: nothing is removed yet.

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

## Disabling or removing

**Disable** stops the policy (a run in progress stops after its current batch). **Delete** removes the policy only:
no file is deleted.

## What is never removed

Files received in the last ten minutes, the products of a reception in progress, an image still being received, and
IQ recordings. A file that cannot be removed stays where it is and is listed in the log and in the run's errors.
