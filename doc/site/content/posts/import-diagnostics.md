---
title: Account for missing rows in an event log
description: Reconcile twelve lines with nine imported events, then copy the exact diagnostics for the two malformed records.
date: 2026-12-30
series: How-to
topic: Events
cover: events-import.png
weight: 10
---

A missing row can mean several things. The current search may hide it, the log may contain only part of the evidence, or the importer may have rejected the line. The counts above **All Events** let you distinguish those cases before looking at individual records.

{{< sample >}} and open it with **Analyze > Debug Log**. This is the same twelve-line file used to [trace a denied access]({{< relref "posts/investigate-denial.md" >}}). Two lines contain deliberate mistakes.

## Start with the totals

Leave **Login ID** set to **All** and clear **Search events**. The summary should say **Showing 9 of 9 imported**. Here's where the twelve lines went.

| Source lines | What the importer found | Result |
| --- | --- | --- |
| 1 | A daemon startup message | 1 ignored |
| 2 through 9 | Eight file access decisions | 8 imported |
| 10 | A denial with `reason=event-build` | 1 imported and marked partial |
| 11 and 12 | Malformed fields | 2 rejected |

The partial row already counts toward the nine imported events. Select the last row to see why it stayed. It contains a decision and a reason. The executable, path, permission and rule number are missing. Looking for that event under **By Identity** would leave you with no file to select.

{{< note "Note" >}}
This arithmetic works for the sample debug file. In **Audit Log**, several linked records can describe a single access. An unrelated audit event can count as one ignored group.
{{< /note >}}

## Test the filters

Search for `sample.txt`. The first count drops from nine to two. The imported, partial, rejected and ignored counts stay the same. Now clear the search and choose **Not logged** under **Login ID** to isolate the partial row.

{{< shot "events-search.png" "Search results showing two of nine imported events, one partial, two rejected and one ignored" "The summary keeps totals for the whole import while you filter the visible rows." >}}

In **Syslog** and **Audit Log**, also check **Limit to the last**. Clear the limit if the records lack an absolute timestamp. Read more about [time windows and login identities]({{< relref "posts/events.md" >}}).

## Examine rejected lines

Choose **Import details**. The numbers refer to physical lines in the source, starting at one. Startup text and ignored lines count when locating a problem.

{{< shot "events-import.png" "Import details lists an expected key=value field on line 11 and a malformed number on line 12" "Keep the original line numbers when asking someone to review the source." >}}

- **Line 11** ends with the word `trailing`. The importer expected a field such as `path=/opt/demo/budget.csv`. It rejected the whole line, including that path.
- **Line 12** contains `uid=4294967296`. That number is too large for a 32-bit unsigned user ID. The error occurs even though the decision and path look plausible.

{{< note "Tip" >}}
Press **Tab** to reach **Import details**, **Space** to open it, **Ctrl+A** and **Ctrl+C** to copy the sample, then **Esc** to close it. The sample holds up to 20 diagnostics. A warning about an unsupported escape can accompany an imported line, so the sample count can differ from the rejection count.
{{< /note >}}

For a real capture, keep the original file. Compare the indicated lines with a nearby intact record and check whether a log export changed the spacing, encoding or values. If you obtain a fresh copy, use **Open Log File** to compare the new totals.
