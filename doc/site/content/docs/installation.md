---
title: Install and open the desktop application
description: Check the package, graphical session and daemon data when starting the Analyzer for the first time.
date: 2026-12-30
aliases: [/docs/_installation/, /posts/_intro2/]
---
## Choose the desktop package

Use a Fedora or Enterprise Linux host with `fapolicyd` installed and configured. On Enterprise Linux, ask your administrator to enable the matching EPEL repository. In your package manager, choose the full `fapolicy-analyzer` package. It brings in the graphical application. If your organization packages the components separately, check for `fapolicy-analyzer-gui`.

See the [Fedora package listing](https://packages.fedoraproject.org/pkgs/fapolicy-analyzer/fapolicy-analyzer/) for available builds. These articles follow the current development version. Your distribution may ship an earlier release. The screenshots use a small example policy and test files, so expect different filenames and counts.

## Open the application

1. Sign in to the graphical desktop. Find **File Access Policy Analyzer** in the applications menu.
2. Follow the system authorization prompt. If access is refused, check your account's authorization with the host administrator.
3. Open **Help > About** and note the version. Open **Help > User Guide** for the guide installed with it.

{{< shot "toolbars.png" "File, Analyze, Tool, Daemon, Session and Help on the menu bar" "The menu labels identify the way into each tool. The toolbar underneath follows the current selection." >}}

## When the first screen looks different

- **No window opens.** Confirm that the launcher has access to a graphical display and that the authentication prompt can appear in that session.
- **Initialization fails.** Record the exact message. Check with the administrator that the daemon has initialized its trust database and that the Analyzer can read the configured policy and trust paths. An installation alone can leave the database uninitialized.
- **A different page opens.** Choose **Tool > Rules**. The RPM installation reads the Analyzer's own settings from `/etc/fapolicy-analyzer/config.toml`. The `initial_view` setting under `[ui]` can change the opening page. **Daemon > Config** edits the daemon's settings instead.
- **A tool is unavailable.** Some builds omit audit or statistics support. A disabled **Audit Log** entry requires a different investigation from an [event with no object path]({{< relref "posts/missing-audit-path.md" >}}).

{{< note "Tip" >}}
Keep a copy of the error before restarting. A new launch can replace the RPM installation's log at `/var/log/fapolicy-analyzer/fapolicy-analyzer.log`.
{{< /note >}}

Continue with [your first session]({{< relref "posts/start.md" >}}) or [report a startup problem]({{< relref "docs/contributing.md" >}}).
