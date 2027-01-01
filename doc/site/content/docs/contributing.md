---
title: Report an Analyzer problem
description: Turn a confusing screen into a reproducible report while keeping sensitive host details private.
date: 2026-12-30
aliases: [/docs/_contributing/]
---
## Describe the smallest example

Start with the action, what you expected and what happened. A title like “Audit Log shows a decision but no object path” gives another reader a specific screen and symptom. Search the [existing issues](https://github.com/ctc-oss/fapolicy-analyzer/issues) first.

Say whether you used the Python desktop or the [Rust and GTK4 prototype]({{< relref "posts/rust-gtk4.md" >}}). Both can show the same version in **Help > About**. Include that version, the operating system and the daemon version if known. For a package, include the RPM release. For a source build, include the Git commit and the Cargo features you enabled.

List the exact menu path. Distinguish a disabled control from a control that opens an empty page. For a visual issue, include the window size, display scale and whether the row was selected.

## Keep the relevant evidence

- For a startup failure, copy the terminal error or the [log for that interface]({{< relref "docs/installation.md#when-the-first-screen-looks-different" >}}) before restarting. If the GTK4 preview cannot open a window, run the same executable with `--version`.
- For an event, include the source, time range and active filters. Report imported and rejected counts. For an audit record, preserve the timestamp and serial relationship across its linked records.
- For a validation error, give the source filename, the message and the smallest rule sequence that reproduces it. Include preceding rules if their order matters.
- For deployment or recovery, record what the confirmation dialog showed and the final service state. Avoid repeating a disruptive operation on a production system just to obtain a screenshot.

{{< note "Warning" >}}
Logs, session files and screenshots can contain account names, command arguments, paths and policy details. Replace sensitive values consistently or use a synthetic example. Check the entire image before sharing it.
{{< /note >}}

## Send the report

[Open an issue](https://github.com/ctc-oss/fapolicy-analyzer/issues/new/choose) with the sanitized example and the steps to reproduce it. For a suggested documentation change, include the article link and the label that appeared on your screen.

If you would like to contribute a fix, the project maintains its current [contribution guidelines](https://github.com/ctc-oss/fapolicy-analyzer/blob/master/CONTRIBUTING.md) and [build instructions](https://github.com/ctc-oss/fapolicy-analyzer/blob/master/BUILD.md) alongside the code.
