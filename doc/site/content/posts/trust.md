---
title: "Why a trusted file shows a discrepancy"
description: "Compare a published record with the file on disk and decide whether to reconcile the difference."
date: 2026-12-30
series: "Deep dive"
topic: Trust
cover: trust-system.png
weight: 3
---

While investigating a file access, you spot a red, underlined **D** beside `/opt/demo/defaults.conf`. Before you change the policy, check the heading above that letter. In the **Trust** column, it means a discrepancy. In the event viewer's **Access** column, it means a denial. You can have one without the other.

## Compare the two copies

Open **Tool > Trust** and select **System Trust Database**. Wait for loading to finish, then type `defaults.conf` and press **Enter**. The search matches a case-sensitive part of the full path, even when the list shortens the middle of a long name. Choose one row so the details are unambiguous.

{{< shot "trust-system.png" "System Trust Database with the RPM entry for defaults.conf selected and D underlined" "The published size is 30 bytes. The checked copy has 39 bytes and a different SHA-256 digest." >}}

Read the three panels on the right together.

1. **In Database** identifies the path, source, recorded size and digest. In this example the source is **RPM (1)**.
2. **On File System** gives the size, digest and modification time observed during the check. Compare the full digest even when the sizes match.
3. **File Trust Status** explains the result or reports why the Analyzer could not verify the entry.

The nine extra bytes establish that the file changed. To learn who changed it and why, compare the contents with the approved version and check the change record.

{{< note "Tip" >}}
The details show a snapshot. Selecting a row again displays the same observation. If someone replaces a file while you investigate, reopen **Tool > Trust** to check the file again. If another process changed trust sources, save your draft and restart the Analyzer to reload those sources.
{{< /note >}}

## Read the marks without relying on color

In a **T / D** pair, the bold underlined letter carries the result. Both letters remain visible when you select the row.

| Mark in the trust list | What to check |
| --- | --- |
| **T** | The checked file matches this record. Look at the access rule if a denial prompted the investigation. |
| **D** | A comparison found a discrepancy. Establish which version belongs on the machine. |
| **U** with **Missing** | The database has a record but the check could not find the file. In the event viewer, **U** can instead indicate an unlisted file. |
| **E** or **?** | Read the diagnostic. A read failure, an unverifiable record or a pending removal needs a different response from a mismatch. |

{{< shot "trust-missing.png" "A missing legacy.conf record with its saved size and digest but unknown disk values" "The stored size of 28 bytes describes the last recorded file. The Analyzer has no current bytes to compare." >}}

## Decide which record should change

In [By Identity]({{< relref "posts/events.md" >}}), find the same file under **Object**. The red **ST** links the discrepancy to a system record. The underlined **D** in **Access** tells you the request was denied. To learn why, inspect the recorded rule and the policy in force at that time.

{{< shot "analyzer-discrepancy.png" "The defaults.conf row with red ST in Current trust and D underlined in Access" "This sample has both a discrepancy and a denial. The two columns describe different observations." >}}

Double-click the subject or object, or right-click and choose **Reconcile File**. Choose **Cancel** to inspect the evidence without changing the draft.

{{< shot "trust-reconcile.png" "Reconcile File dialog showing two digests for defaults.conf and the Trust and Cancel buttons" "Reconcile File brings the same comparison into the event investigation." >}}

For an unexpected replacement, investigate and restore the approved file before checking again. For an approved local customization, check the destination before staging it. The system tab sends a new path to the primary file and uses the existing source for a single editable record. For multiple records, [choose a specific source]({{< relref "posts/ancillary-trust.md" >}}) on the ancillary tab.

If the default destination is correct, use **Add To Ancillary Trust Database** on the system tab. The button requires a verified discrepancy on every selected row.

The original RPM metadata stays intact. You may still see its discrepancy alongside a matching local entry. Check **Published source** in the system tab, then inspect **Source** and **Changes** in the ancillary tab.
