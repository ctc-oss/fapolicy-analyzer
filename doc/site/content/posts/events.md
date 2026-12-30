---
title: Read the event viewer from both sides
description: Use All Events for individual decisions and By Identity to see which accounts, programs and files appear together.
date: 2026-12-30
series: Deep dive
topic: Events
cover: analyzer.png
weight: 4
---

Use **All Events** to read requests in the original record order. Switch to **By Identity** to follow an account or program across files.

## Choose a source and a time window

{{< shot "analyze-menu.png" "Analyze menu listing Syslog, Debug Log and Audit Log" "The Analyze menu opens all three sources." >}}

- **Debug Log** opens a saved daemon debug capture or [profiler events file]({{< relref "posts/profiler.md" >}}). Use **Open Log File** on the toolbar to switch captures.
- **Syslog** reads the file at `syslog_file_path`, usually `/var/log/messages`. The logging service must route the daemon's messages there. Which fields appear depends on the daemon's `syslog_format`. Syslog begins with all available records.
- **Audit Log** uses Linux Audit records and initially limits results to the last hour. A disabled menu item indicates a build without audit support. A missing filename has [a separate explanation]({{< relref "posts/missing-audit-path.md" >}}).

In Syslog or Audit Log, choose **Time Selection**, enter a duration in minutes, hours or days and choose **Confirm**. **Refresh Data** rereads the log and counts back from the new load time.

{{< shot "time-selection.png" "A one-hour interval with Confirm and Cancel buttons" "Confirm turns on the time limit. Clear Limit to the last to remove it." >}}

{{< note "Tip" >}}
Missing syslog rows? Traditional timestamps can omit the year and time zone. Clear **Limit to the last** to include records without an absolute time.
{{< /note >}}

## Read a single decision

In **All Events**, search by path, executable or text from the original record. For example, `pid=105` can match a field that has no column of its own. Search ignores case and matches substrings. Verify the complete field in the details below the table.

**Login ID** filters on **AUID**, the recorded login identity. **Unset (4294967295)** means the source explicitly supplied the unset value. **Not logged** means the field was absent. The requesting process can have a different **UID** and **GID**. Keep those values handy when you switch tabs.

Select a row and use the arrow keys to compare nearby decisions. Check **Subject trust** for the requesting program and **Object trust** for the target. Each line pairs the trust value in the log with a check against the current inventory.

## Follow the same program across requests

Switch to **By Identity** and select a **User** or **Group**. Choose a **Subject**, then an **Object**. The search and **Login ID** filters in **All Events** apply to that tab alone. The time interval affects both tabs. Use the double arrow to begin with a program and see which accounts used it. In each pane, type a case-sensitive search and press **Enter**.

{{< shot "analyzer.png" "Three panes showing developer, two executables and six file requests by cat" "The lower panes show local account and file details." >}}

Read the bold, underlined letter in **Access**. Starting with a subject summarizes across accounts. A subject's **A** means all requests in that group were allowed, **D** means all were denied and **P** means both occurred. The time limit applies before the Analyzer calculates that summary. Narrowing the interval can change **P** to **A**.

{{< shot "analyzer-subject.png" "System trust and mixed access are marked for both cat and head" "Both programs have mixed outcomes." >}}

Each object row shows one request, so a path can recur. Read **Perm** for the operation. In the **Object** pane, the **File** background is red for denial, green for an allowed request with verified trust and amber for an allowed request without a verified match. Selection turns the row blue. Check the letter for the recorded decision. In permissive mode the request may have succeeded despite a denial. **Fallback** and **?** on gray leave the outcome unresolved.

In **Current trust**, **ST** and **AT** identify system and ancillary records. Green underlined **ST** or **AT** means a verified match. Red **ST** or **AT** flags a problem such as a mismatch or a missing file. A green underlined **U** means the inventory has no entry. A **?** means the check is unknown.

## Follow a rule or inspect several files

Choose **Go To Rule** in **All Events** or right-click a single **Object** and choose **Go To Rule**. The Analyzer can select the corresponding row in [Rules View]({{< relref "posts/rules.md" >}}) when it can verify the policy identity and map the number. A fallback decision, rule zero or an incompatible draft can prevent navigation.

Double-click a file to [compare its trust record with the file on disk]({{< relref "posts/trust.md" >}}). Choose **Cancel** to leave it unchanged.

To review several paths, hold **Ctrl** while selecting subject or object rows and right-click the selection. **Trust Files** or **Untrust Files** appears only when every selected row qualifies for the same action. Check the count and confirm only the paths you intended to stage. For mixed selections, inspect each record separately.

{{< note "Note" >}}
If a request lacks a filename, it cannot appear as a file in the **Object** pane. Return to **All Events** for the original evidence, including [partial records]({{< relref "posts/import-diagnostics.md" >}}).
{{< /note >}}
