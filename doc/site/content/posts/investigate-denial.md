---
title: Trace a denied file access
description: Follow a denied request from the event log to the rule and trust records. Try it yourself with a sample log.
date: 2026-12-30
series: How-to
topic: Events
cover: events-all.png
weight: 15
diagram: trace.svg
---

A user reports that two programs had trouble reading the same file. Both programs work on other files. Can the event log tell us whether the problem follows the program, the user or the file?

{{< sample >}} and save it as `access.log`. The twelve lines are a synthetic example dated December 18, 2026. You can work through the investigation without creating any of the files named in the log or changing your policy.

## Find both attempts

1. Choose **Analyze > Debug Log**, select the saved file and choose **Open**.
2. In **All Events**, leave **Login ID** set to **All**. The summary should show nine imported events. The two rejected lines are intentional. We'll [inspect those separately]({{< relref "posts/import-diagnostics.md" >}}).
3. Enter `sample.txt` in **Search events**. Check the complete **Object** path in each result. A short search can match the same filename in several directories.

{{< shot "events-search.png" "Two deny rows for /opt/demo/sample.txt, one from cat and one from head" "Two of nine events match the filename. The requests are two seconds apart." >}}

Select the first row. Under **Subject fields**, find `exe=/usr/bin/cat`, `pid=105` and `perm=open`. Under **Object fields**, find `path=/opt/demo/sample.txt` and `trust=0`. The program was trusted when it made the request. The log describes the target as untrusted.

Now select the second row. The subject changed to `/usr/bin/head`. The same UID requested the same operation on the same path. Both decisions say **deny** and both name rule 2. That gives you a reason to check what the two requests shared.

## Compare the request between them

Clear **Search events**. Select the row for `cat` at `09:42:14`, then move down one row. At `09:42:15`, the daemon recorded **allow** when `cat` requested `summary.csv` under the same UID. Inspect **Object fields** again. This time the log says `trust=1`.

{{< shot "events-all.png" "Selected denial at 09:42:14 with an allowed request to summary.csv immediately below" "The adjacent request gives you a comparison with the same program, user and permission." >}}

Switch to **By Identity**. Select the **User** for UID 1000, then `/usr/bin/cat` in **Subject**. Find both filenames in **Object**. In the example, both have a green **U** in **Current trust**. Read the underlined **D** and **A** in **Access** for the two different outcomes.

{{< shot "analyzer-object.png" "Current trust U for both sample.txt and summary.csv, with D and A underlined respectively" "The demo machine has neither file in its current trust inventory." >}}

{{< note "Important" >}}
The download contains historical events. Your machine supplies the account names, files, trust inventory and current policy. Expect local details to vary. Leave the trust entries alone while working through this example.
{{< /note >}}

{{< check "Can a green U and a denial both be correct?" >}}
Yes. **U** says the current trust inventory has no record for the path. **D** in the Access column describes the recorded decision. Compare `sample.txt` and `summary.csv`. Their current marks match, yet only one request was allowed.
{{< /check >}}

## Decide what you can conclude

The sample supports a narrow finding. Both programs received a deny decision for the same file, and the allowed comparison had a different logged trust value. The path also changed, so these records alone cannot tell you which condition mattered.

**Go To Rule** stays disabled because this sample lacks a policy identity. On a real incident, obtain the policy active at the time and [inspect the rule and its predecessors]({{< relref "posts/rules.md" >}}). Check whether the daemon was enforcing decisions. A [permissive profile]({{< relref "posts/profiler.md" >}}) can record a denial even when the application reads the file successfully.
