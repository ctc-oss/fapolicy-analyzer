---
title: Install and open the desktop application
description: Check the package, graphical session and daemon data when starting the Analyzer for the first time.
date: 2026-12-30
aliases: [/docs/_installation/, /posts/_intro2/]
---
## Install the Python desktop

Use a Fedora or Enterprise Linux host with `fapolicyd` installed and configured. On Enterprise Linux, ask your administrator to enable the matching EPEL repository. In your package manager, choose the full `fapolicy-analyzer` package. Its `fapolicy-analyzer-gui` subpackage provides the Python and GTK3 desktop.

See the [Fedora package listing](https://packages.fedoraproject.org/pkgs/fapolicy-analyzer/fapolicy-analyzer/) for available builds. Unless an article identifies the GTK4 preview, the walkthroughs show the Python interface. Your distribution may ship an earlier release. The screenshots use a small example policy and test files, so expect different filenames and counts.

## Open the installed application

1. Sign in to the graphical desktop. Find **File Access Policy Analyzer** in the applications menu.
2. Follow the system authorization prompt. If access is refused, check your account's authorization with the host administrator.
3. Open **Help > About** and note the version. Open **Help > User Guide** for the guide installed with it.

{{< shot "toolbars.png" "File, Analyze, Tool, Daemon, Session and Help on the menu bar" "The menu labels identify the way into each tool. The toolbar underneath follows the current selection." >}}

## Try the GTK4 prototype from source

Cargo builds the [Rust and GTK4 preview]({{< relref "posts/rust-gtk4.md" >}}) as a separate executable named `fapolicy-analyzer-gui`. The RPM subpackage with that name still provides the Python launcher. Running the preview from a checkout leaves that launcher in place.

On a test system, follow the [GTK4 build instructions](https://github.com/ctc-oss/fapolicy-analyzer/blob/master/crates/gui/README.md). From the repository root, check the command-line options without opening a window.

```sh
cargo run --locked -p fapolicy-gui -- --help
```

To open the preview, run `cargo run --locked -p fapolicy-gui` in a graphical session. Cargo starts it as your current user, without the desktop launcher's authorization prompt. The account needs read access to the policy and trust database even to open a sample log.

The default build can [open the sample debug log]({{< relref "posts/rust-gtk4.md#try-the-same-investigation-twice" >}}). It leaves **Audit Log** and **Cache Stats** disabled. To include **Audit Log**, use `cargo run --locked -p fapolicy-gui --features audit`. The optional `stats` feature enables **Cache Stats**.

## When the first screen looks different

- **No window opens.** Confirm that the application has access to a graphical display. For the packaged launcher, check that the authentication prompt can appear in that session.
- **Initialization fails.** Record the exact message. Check with the administrator that the daemon has initialized its trust database and that the Analyzer can read the configured policy and trust paths. An installation alone can leave the database uninitialized.
- **A different page opens.** Choose **Tool > Rules**. The `initial_view` setting under `[ui]` can change the opening page. The preview falls back to Rules if the selected page is unavailable.
- **A tool is unavailable.** Some builds omit audit or statistics support. A disabled **Audit Log** entry requires a different investigation from an [event with no object path]({{< relref "posts/missing-audit-path.md" >}}).

The Python RPM and the default GTK4 build read the Analyzer's settings from `/etc/fapolicy-analyzer/config.toml`. With the optional `xdg` feature, GTK4 reads the user's configuration, normally `~/.config/fapolicy-analyzer/config.toml`. If the file is missing, the preview uses defaults without creating it. **Daemon > Config** edits the daemon's settings instead.

{{< note "Tip" >}}
Keep a copy of the error before restarting. Each application can replace its own log on startup. Look in `/var/log/fapolicy-analyzer/` for `fapolicy-analyzer.log` (Python) or `fapolicy-analyzer-gui.log` (GTK4). A GTK4 build with `xdg` uses the user's state directory, normally `~/.local/state/fapolicy-analyzer/`. If the preview cannot open its log, check the terminal.
{{< /note >}}

Continue with [your first session]({{< relref "posts/start.md" >}}) or [report a startup problem]({{< relref "docs/contributing.md" >}}).
