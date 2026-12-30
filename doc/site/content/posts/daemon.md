---
title: "Read the daemon state and check its configuration"
description: "Interpret the service indicator, inspect the fields in a syslog record and distinguish a valid draft from a change the host will accept."
date: 2026-12-30
series: "Deep dive"
topic: Daemon
cover: daemon-config.png
weight: 14
---

You have a syslog record with a program name but no object path. Before changing any rules, look at the settings that control what the daemon records. The **Daemon** menu lets you inspect its configuration while the service continues to run.

## Check the service first

Look for the `fapolicyd` indicator at the bottom right of the main window. Then open **Daemon**. On a host where you have permission to control the service, the available action tells you what the Analyzer last observed.

{{< shot "daemon-menu.png" "Daemon menu with Stop enabled, Start disabled and Config highlighted" "This service is running. Config opens the editor without interrupting it." >}}

| Available action | What to check |
| --- | --- |
| **Stop** | The service is running. You can inspect the configuration as it stands. |
| **Start** | The service is stopped. Account for that when interpreting a new access test. |
| Neither | Check whether you have service-control permission and whether the Analyzer can determine the service state. |

When monitoring is active, the Analyzer normally checks the service every five seconds. Allow time for the indicator to refresh. A running service alone tells you little about which events it will log.

{{< note "Warning" >}}
**Start** and **Stop** act immediately through the host service manager. Stopping the daemon interrupts enforcement across the host. Reading an existing log or validating an edit requires no service interruption.
{{< /note >}}

## Follow the fields across a record

Select **Daemon > Config**. In the example, line 21 of `fapolicyd.conf` specifies the layout of syslog records.

{{< shot "daemon-config.png" "Configuration editor showing trust and integrity settings above syslog_format and the Status Information pane below" "Read line 21 from left to right to see which details a syslog event can carry." >}}

```text
syslog_format = rule,dec,perm,auid,pid,exe,:,path,ftype,trust
```

The first fields give the rule, decision and permission. The login identity, process ID and executable describe the subject. The colon separates the subject from the object. Here `path`, `ftype` and `trust` describe the file.

If the layout in use when the record was written omitted `path`, a later edit cannot supply it retroactively. For an event opened through **Analyze > Audit Log**, follow the [audit record checks]({{< relref "posts/missing-audit-path.md" >}}) instead.

## Try a validation exercise

In a disposable draft, move `path` to the left of the colon. Choose **Validate Config** and expand **Status Information**. The Analyzer recognizes `path` as an object field and flags it on the subject side. Put it back, restore the original commas and validate again. No save is needed for this exercise.

Check warnings too. The Analyzer flags fields beyond the daemon’s 21-field limit, which includes the separator. It also checks the target version for fields such as `filehash` and `mode`.

## Review a real change

For a change you intend to keep, choose **Save Config**, then inspect **Config Details** in the [deployment review]({{< relref "posts/deployment.md" >}}). A configuration with zero syntax errors can still fail on the target. In a test on Rocky Linux 9 and 10, the host rejected an unknown account on line 10 even though the editor accepted the name. Read the rejection, correct the draft and save it again. Validating alone can leave the previous deployment error visible.

For related questions, inspect [trust source filtering]({{< relref "posts/trust-filter.md" >}}) or [cache statistics]({{< relref "posts/cache.md" >}}) if available in your build.
