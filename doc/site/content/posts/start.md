---
title: Your first session in the Analyzer
description: Identify the active tool, inspect a policy and leave the host as you found it.
date: 2026-12-30
aliases: [/posts/_intro1/]
series: How-to
topic: Basics
cover: rules-editor.png
weight: 1
---

A colleague wants to know why a program could read one file but failed to read the next. Before you touch the policy, get your bearings in the Analyzer. You can answer several questions simply by reading the files and records you already have.

This tour shows the Python desktop. Open **File Access Policy Analyzer** from the applications menu. For the package, help with startup or the separate GTK4 prototype, see [installation and startup]({{< relref "docs/installation.md" >}}). If the **Prior Session Detected** dialog opens, [check what you are recovering]({{< relref "posts/sessions.md#recover-after-an-interruption" >}}) before continuing.

## Read the window

Choose **Tool > Rules**. The menu stays put as you move between tools. The buttons immediately below it change with the current tool. Hover over each one to see its action.

{{< shot "toolbars.png" "The menu bar and four toolbar actions available on the Rules page" "From the left, the buttons deploy pending changes, validate rules, save edits and apply rules to a running profile." >}}

**Rules Editor** shows the source. Find a filename in brackets, then switch to **Rules View**. Find the first decision from that file. The line numbers will usually differ because comments, sets and file boundaries take space in the editor. [Read the evaluation order]({{< relref "posts/rules.md" >}}) to see which rule gets the first chance to match.

{{< shot "rules-editor.png" "Rules Editor with two files, line numbers, and a Status Information pane" "Read the filenames and the diagnostics together. The indicator at bottom right reports the state of the daemon." >}}

Check the indicator marked **fapolicyd** at the bottom. The daemon enforces policy. The window can display rules and historical events even when the daemon is stopped. A running service alone cannot tell you whether a particular edit took effect, or whether the daemon was enforcing policy at the time of a past event.

## Try a read-only investigation

Open **Analyze > Debug Log** and follow [the sample investigation]({{< relref "posts/investigate-denial.md" >}}). Find the program in **Subject** and the requested file in **Object**. Compare the decision with the current trust record. Opening a saved log lets you revisit a past request without running the program again.

## Know where an edit goes

| Your goal | Action | What changes |
| --- | --- | --- |
| Keep an edit while switching tools | Use **Save** on the editor toolbar | The current session gains a staged edit. |
| Return to a draft another day | Choose **Session > Save As** | A session file holds the staged work. |
| Review changes for the host | Select **Deploy** | If the plan passes its checks, a dialog lists pending changes across tools. Choose **No** in this summary to leave them staged. |

{{< note "Important" >}}
Starting or stopping the daemon and running the profiler can affect the host immediately. They do not wait for the deployment dialog. Keep this first exercise to reading rules and opening a saved log.
{{< /note >}}

When you finish, choose **File > Quit**. If the Analyzer warns that work will be lost, cancel and check for editor changes or a pending session before closing. **Help > User Guide** opens the documentation packaged with your build. **Help > About** gives you its version if the screens differ.

To see what’s coming in 2.0, [compare the Python GUI with the Rust and GTK4 preview]({{< relref "posts/rust-gtk4.md" >}}) using a sample log.
