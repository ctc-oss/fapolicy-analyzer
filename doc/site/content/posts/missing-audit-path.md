---
title: Find out why an audit denial has no filename
description: Use the audit serial and incomplete fields to distinguish a missing path from an unknown trust value.
date: 2026-12-30
series: How-to
topic: Audit
cover: audit-missing.png
weight: 7
---

The **Decision** column says **deny**. The **Rule** column says **1**. **Object** shows a dash. We saw this on Rocky Linux 9.9 and 10.3 with the same file access policy rule on both machines.

```text
deny_audit perm=any all : dir=/tmp/denied/
```

The directory tells you the scope of the rule. To identify the file that triggered it, the Analyzer needs a usable filename from the audit event. Here's how to see what was recorded.

## Read the linked records

1. Open **Analyze > Audit Log**. If the event is more than an hour old, clear **Limit to the last** or [widen the interval]({{< relref "posts/events.md" >}}).
2. In **All Events**, locate the denial by time and subject. Searching for the filename can miss the very record you need.
3. Select the row. Note the time in the row and the `serial` under **Subject fields**. Check the list after `incomplete=`, then look for `path=` in **Object fields**.

{{< shot "audit-missing.png" "Audit serial 240 shows a denial for cat, a dash in Object and PATH among the missing fields" "Serial 240 identifies the program and rule. Its linked records contain no target filename." >}}

Scroll down in the details pane to **Record**. Linux Audit groups several records under the same timestamp and serial. A `FANOTIFY` record can carry the decision and rule. A `SYSCALL` record can identify the process and operation. The filename comes from a linked `PATH` record.

| Clue in `incomplete` | What to check |
| --- | --- |
| `PATH` | No candidate remained after skipping parent and unknown path records. |
| `name` | The candidate lacked a usable filename. |
| `ambiguous PATH` | Several candidates remained. The Analyzer cannot choose a unique target. |
| `subj_trust` | Subject trust is unknown. Check the object separately. |

A program's arguments may mention several files. Avoid treating a filename in the command line as proof of which file triggered the denial.

## Check the Linux Audit ruleset

{{< note "Important" >}}
Linux Audit needs at least one loaded rule for complete `fapolicyd` audit events. A `deny_audit` decision requests reporting from the file access policy. Linux Audit maintains its own ruleset. The Analyzer leaves that ruleset unchanged.
{{< /note >}}

Ask your audit administrator to check the rules actually loaded on the host. If the list is empty, have them choose a rule appropriate for your site. The [fapolicyd troubleshooting guide](https://github.com/linux-application-whitelisting/fapolicyd#troubleshooting) gives a watch for writes to `/etc/shadow` as one example.

In our tests the machines initially had empty audit rulesets. Both omitted the filenames for a read and an execution attempt. With a single unrelated audit rule loaded, both machines supplied paths for both operations. A separate watch for every denied directory was unnecessary.

## Verify a new event

On an approved test system, repeat the access and choose **Refresh Data**. Compare the new serial and timestamp with the original. Existing records keep their original fields.

{{< shot "audit-path.png" "Serial 253 shows path=/tmp/denied/note.txt with only subj_trust listed as incomplete" "The new event still says Partial record. Only the subject trust value is missing." >}}

{{< check "Why is serial 253 still marked partial?" >}}
Compare the `incomplete` fields on both screenshots. In serial 253, `subj_trust` is missing but `PATH` is present. The program's trust at the time is unknown even though the requested filename is available. Open either screenshot and use the arrows to compare them.
{{< /check >}}

If the linked records contain one ordinary target with a readable filename and **Object** remains blank, preserve the complete event for review. Include the Analyzer version from **Help > About** and redact sensitive details before sharing.
