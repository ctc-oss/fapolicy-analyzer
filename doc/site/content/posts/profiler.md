---
title: "Profile a program and find the file it opened"
description: "Capture one file read in a test VM, check recovery and follow the matching event into the viewer."
date: 2026-12-30
series: "How-to"
topic: Profiler
cover: profiler.png
weight: 11
---

You can see the program's output, but which configuration file did it actually open? Choose a noninteractive operation with a known answer. The target runs with standard input disconnected. In this example a program reads a short sample file. We can compare the text it prints with the filename recorded by the daemon.

{{< note "Warning" >}}
Use an isolated test system. The Profiler stops the running service and starts a temporary daemon in permissive debug mode. During the run, fapolicyd records decisions without enforcing denials across the machine. Unrelated activity can appear in the log. If you have a saved capture already, open it through **Analyze > Debug Log**.
{{< /note >}}

## Prepare a repeatable run

Record the [daemon's starting state]({{< relref "posts/daemon.md" >}}). In an administrative Analyzer session, open **Tool > Profiler**. Use an existing test account that can read the sample file and enter its working directory.

{{< shot "profiler.png" "Profiler fields for cat, profile.ini, the developer account, a home directory and LANG=C" "Put the program and the file it should read in separate fields." >}}

| Field | Example | Why it matters |
| --- | --- | --- |
| **Execute File** | `/usr/bin/cat` | The absolute path identifies the executable. |
| **Arguments** | `/opt/demo/profile.ini` | The example supplies one filename. |
| **Run as User** | `developer` | Use an existing username. Leaving this blank runs the target as the Analyzer user, typically root. |
| **Working Directory** | `/home/developer` | Relative paths depend on this directory. A blank field defaults to the user's home. |
| **Environment Variables** | `LANG=C` | Separate multiple assignments with commas. Keep secrets out of these fields because they appear in the output. |

Choose **Start Profiling**. If the form reports several problems, check the executable, account, directory and environment before trying again. A short run may finish before you see the process ID and timer in **Target Output**. For a longer task, reproduce the action once and choose **Stop Profiling**.

## Check recovery first

Wait for the final output. The Analyzer attempts to restore the original compiled rules after temporary changes and restart the service if it was running. Read any recovery errors and compare daemon status with your starting state. If they disagree, resolve that before running another test.

{{< shot "profiler-crop1.png" "Sample output showing one line of stdout, empty stderr and an open event for profile.ini" "This illustrated run uses sample output. The event for process 2641 identifies the executable, requested permission and file." >}}

## Match the request to the output

Check **stdout** for the expected text and **stderr** for errors. In the sample, the program prints one line. The daemon entry names `/usr/bin/cat`, requests `open` on `/opt/demo/profile.ini` and records `allow`. Because this run was permissive, successful output alone cannot establish what an enforcing system would allow.

Choose **Analyze Output** and [search the events]({{< relref "posts/events.md" >}}) for the filename. Compare the executable and process ID to distinguish your program from background activity. Keep a copy of the displayed `.events` file before selecting **Clear Fields** or closing the Analyzer if you need to reopen the capture later.

{{< note "Important" >}}
For a longer run, **Tool > Rules** lets you edit and **Save Rules**, then **Apply to Profiler**. This requests a temporary reload. The message *Rules submitted. Active policy is unconfirmed.* means you cannot attribute a particular event to the new rules with certainty. Permanent changes go through [deployment review]({{< relref "posts/deployment.md" >}}).
{{< /note >}}
