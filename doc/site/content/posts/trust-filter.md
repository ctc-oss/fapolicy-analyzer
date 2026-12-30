---
title: "How indentation changes a trust import"
description: "Follow three paths through a trust filter and spot an exception that would never take effect."
date: 2026-12-30
series: "Deep dive"
topic: Trust
cover: trust-filter.png
weight: 8
---

Suppose a package supplies two files in its documentation directory. You want the importer to keep one approved example and skip the rest. Appending a line with the exact filename looks reasonable. It can also leave the result unchanged, even when the editor reports zero errors.

## Check which filter you opened

Choose **Daemon > Trust Filter**. Read the filename just above **Status Information**. The default selection prefers a readable legacy `rpm-filter.conf` when present, then falls back to `fapolicyd-filter.conf`. An explicit Analyzer configuration can select a different path.

{{< shot "trust-filter.png" "Trust Filter with a root include followed by four indented exclusions and no validation errors" "Line 2 includes the root. Lines 3 through 6 narrow that decision for four directories under /usr/share/." >}}

A plus sign includes a path from the trust source. A minus sign excludes it. Rules at the same indentation level run in file order. Once a rule decides the path, later siblings get no turn. A matching directory checks its children first and supplies its own decision if none of them decide. A file that escapes every rule is excluded.

## Work through the exception

Here is a shortened example for a test system. Keep your existing site rules when adapting it.

```text
+ /
 - usr/share/doc/
  + reports/example.ini
 - usr/share/man/
```

Read each indentation level against the part of the path that remains after matching its parent.

| Candidate from the package | Import result | Deciding line |
| --- | --- | --- |
| `/usr/share/doc/reports/example.ini` | Include | Line 3 matches the remainder exactly. |
| `/usr/share/doc/reports/README` | Exclude | Line 3 misses, so line 2 decides. |
| `/usr/bin/head` | Include | Neither directory matches, so line 1 decides. |

What happens if you move the exception to the end as an unindented `+ /usr/share/doc/reports/example.ini`? The first root branch already excludes the file through its documentation directory. Moving the exception back under that directory makes it reachable.

{{< note "Tip" >}}
Use one leading space per level. A tab in the indentation or a jump over a level produces an error. Finish each directory with `/`. Without it, a parent may lose its fallback decision even if its children still match.
{{< /note >}}

## Check syntax and intent separately

Choose **Validate Filter** and expand errors and warnings in **Status Information**. Read the indicated physical line, including any comments or blank lines in the count. Then repeat the three-path exercise with real package paths. A valid filter can still exclude more than you intended.

Choose **Save Filter** to stage the edit. During [deployment review]({{< relref "posts/deployment.md" >}}), inspect **Edit Filter**. In **Trust Filter Differences**, the first sign marks a removed or added line. A second sign inside the text belongs to the filter itself.

{{< note "Important" >}}
An inclusion only affects paths supplied to the importer. After the next relevant import or rebuild, look for the expected path and source in [System Trust Database]({{< relref "posts/trust.md" >}}). To investigate a running program's access decision, follow the [event and its rule]({{< relref "posts/investigate-denial.md" >}}).
{{< /note >}}
