---
title: "Add a file to the right trust source"
description: "Stage a local file in a named fragment and retire a missing entry from the primary trust file."
date: 2026-12-30
series: "How-to"
topic: Trust
cover: trust-destination.png
weight: 5
---

The reporting team maintains a trust file called `reports`. A new export, `/opt/demo/summary.csv`, belongs there. An older file, `/opt/demo/retired.txt`, has been retired, but its record lives in the primary trust file. You can prepare both edits together and check the destination of each one before anything goes live.

{{< note "Important" >}}
This example assumes the team has verified the contents of a fixed sample file. If a job rewrites the export on every run, the next version may immediately disagree with the digest you record today. Check whether the file really belongs in a trust database.
{{< /note >}}

## Locate the existing records

Open **Tool > Trust > Ancillary Trust Database**. Wait for the list to load, then type `/opt/demo/` and press **Enter**. Check the **Source** column. **Primary** usually means `/etc/fapolicyd/fapolicyd.trust`. The other names identify files under the configured trust directory, usually `/etc/fapolicyd/trust.d/`.

{{< shot "trust-ancillary.png" "Ancillary records from Primary and reports with a discrepancy for report.csv and a missing retired.txt" "The similar names matter. Leave report.csv alone while adding summary.csv." >}}

If the new path already appears, check each source before proceeding. To refresh an existing discrepancy after approving the replacement, select that **D** row and choose **Trust**. This updates the selected source. To create a record in a particular destination, use the file chooser.

## Stage the addition

1. Clear the search and press **Enter** if it would hide the new file. Choose **+**.
2. Select `summary.csv`. Check its full directory in the chooser.
3. In **Trust destination**, choose **reports**. The chooser starts on **Primary trust file**. For a new fragment, type a simple filename such as `reports`, without a directory prefix.
4. Select **Add** and look for **Add** in **Changes** and **reports** in **Source**.

{{< shot "trust-destination.png" "Add File dialog with summary.csv selected and reports in Trust destination" "Every file selected in this dialog goes to the same destination. Use a separate selection for another fragment." >}}

If one selected file disappears or becomes unreadable, the group can fail together. Check the error and the pending rows before trying again.

{{< shot "trust-pending.png" "Pending addition of summary.csv with the record and disk digests side by side" "The draft contains a matching digest and a full source path ending in trust.d/reports. Add still marks the edit as pending." >}}

## Retire the old record

Select `retired.txt` in **Primary**. Verify **Missing** under **MTime**, then choose **Untrust**. The dialog counts missing files, even when you also select records for files that still exist.

{{< shot "trust-remove.png" "Confirmation that one file cannot be found on disk, with No and Yes buttons" "Choose No if you need to check the selection. The prompt only gives a count." >}}

If the file was intentionally retired and you selected the right source, choose **Yes**. Read both pending rows before moving on.

{{< shot "trust-changes.png" "Changes column showing Delete for retired.txt in Primary and Add for summary.csv in reports" "The question mark beside Delete represents a pending removal. The file being added already has a check result." >}}

**Untrust** removes the selected trust record at deployment. A file that still exists remains on disk. Another source may still publish a match for the same path.

{{< note "Tip" >}}
If both buttons are disabled, try selecting one row. **Trust** accepts discrepancies. **Untrust** accepts matching or missing files. If the page says **Trust sources are read-only**, hover over the message for the full list of source errors. Correct the underlying problem and reload.
{{< /note >}}

Before [deploying the draft]({{< relref "posts/deployment.md" >}}), confirm both action and source for each path. Afterward, check the ancillary list again and compare the [published records]({{< relref "posts/trust.md" >}}) for any remaining source.
