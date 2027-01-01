---
title: A first look at fapolicy-analyzer 2.0
description: Meet the new Rust and GTK4 desktop interface and try the same investigation in both versions of the Analyzer.
date: 2027-01-01
series: Deep dive
topic: Basics
cover: gtk4-events.png
---

We’re building the desktop interface for **fapolicy-analyzer 2.0** in Rust with GTK4. We’ll soon deprecate the Python GTK interface. **Version 1.6 will be the last release to include the Python GUI.**

If you use the Fedora or EPEL packages, you can keep using the Python application. The new interface is available as a [source preview in `crates/gui`](https://github.com/ctc-oss/fapolicy-analyzer/pull/1158). You can [run the prototype from a checkout]({{< relref "docs/installation.md#try-the-gtk4-prototype-from-source" >}}) and keep your current desktop launcher.

## What will feel familiar?

The Python interface already uses Rust to read policy and interpret events. The new desktop calls those same Rust libraries directly. You’ll still find **All Events** and **By Identity** under **Analyze**, the rules editor under **Tool**, and saved work under **Session**.

Open **Tool > Trust** and select **System Trust Database** on a host with a large inventory. You can start searching as entries appear, while the preview checks files in the background. Switch to the rules editor and come back. The same check continues, and clearing a search keeps the file you selected in view.

## Try the same investigation twice

If you have a preview build on a test system, compare it with the Python GUI using a log you can share. This exercise uses synthetic events and requires no policy changes.

1. {{< sample >}} and save it as `access.log`.
2. In each interface, choose **Analyze > Debug Log** and open the file.
3. In **All Events**, look for nine imported events. One is partial. The two rejected lines are deliberate.

{{< shot "gtk4-events.png" "The GTK4 preview lists nine events, including two denials for sample.txt and an allowed request for summary.csv between them" "The last row is the partial event. The Analyzer keeps the denial visible even though the log didn’t record a program or a path." >}}

Enter `sample.txt` in **Search events**. Two rows remain. Both `cat` and `head` were denied access to the same file. Clear the search and look at the request between them. Why could `cat` open `summary.csv` one second after it failed to open `sample.txt`? [Compare the logged trust fields]({{< relref "posts/investigate-denial.md" >}}) to see what changed.

## Bring a draft, keep the original

To try an existing draft, save the editor text first, then use **Session > Save As** in the Python GUI. Open a copy of that file with **Session > Open** in the preview. The two applications use separate automatic recovery files, so opening the preview won’t pick up your Python autosave. See [saving and reopening a session]({{< relref "posts/sessions.md" >}}) for the difference between saving an edit and saving a session.

We’d like to hear about the tasks you rely on before 2.0 ships. If the same log gives you different counts, a draft opens differently, or a keyboard shortcut is missing, [tell us what you tried]({{< relref "docs/contributing.md" >}}). Include the versions from **Help > About** and a small example with sensitive details removed.
