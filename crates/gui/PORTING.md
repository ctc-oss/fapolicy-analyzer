# fapolicy-gui: GTK4 port status

GTK4 / gtk4-rs replacement for the PyGObject UI in `fapolicy_analyzer/ui`.
Ported so far: the **main window** (with the pieces it cannot run without), the
**trust database admin page** (Tool > Trust) with background trust checks, the
**session manager** (open/save/autosave/restore), **Deploy** (with keep-or-revert), the
**rules admin page** (Tool > Rules, the default first page), the **config** and
**trust filter** editors (Daemon > Config, Daemon > Trust Filter), **policy analysis**
(Analyze > Syslog / Audit Log / Debug Log), the **profiler** (Tool > Profiler) and
**cache stats** (Daemon > Cache Stats) and a built-in **help viewer** (Help > User
Guide, F1). Everything in the Python UI is ported.

## Building and running

```sh
# add "crates/gui" to [workspace] members in the top-level Cargo.toml
cargo build -p fapolicy-gui                 # system paths (/etc/fapolicy-analyzer, ...)
cargo build -p fapolicy-gui --features xdg  # per-user XDG paths for development
cargo test  -p fapolicy-gui

# Run (with the Cache Stats page: --features stats)
target/debug/fapolicy-analyzer-gui -vv
```

Build requirements: `gtk4-devel` (4.12 or newer), `dbus-devel`, plus what the other
workspace crates already need. The `stat` command (coreutils) is used at runtime for the
trust details and the analysis details panes. Rust 1.92: gtk4 0.11.5 and gtk-rs-core 0.22 declare
`rust-version = 1.92`, which equals the rust-toolset in EL9.8 and EL10.2, so there is
no headroom; pin gtk4 when EL lags.

Optional features mirror `fapolicy-pyo3`: `audit` (enables Analyze > Audit Log),
`stats` (Daemon > Cache Stats), `xdg`.

## What is ported

| Python | Rust |
|---|---|
| `main_window.py`, `main_window.glade` | `src/window/`, `resources/ui/main_window.ui` |
| GtkMenuBar / GtkImageMenuItem | GMenu model + `GtkPopoverMenuBar`, `win.*` actions |
| `action_toolbar.py`, `UIAction`, `UIPage.merge_actions` | `src/toolbar.rs` |
| `notification.py`, `notification.glade`, `notification.css` | `src/notification.rs`, `resources/` |
| `router()`, `UIPage`, `PAGE_SELECTION`, `LogType` | `src/page.rs` |
| redux store, system/application/notification features (main-window parts) | `src/store/` |
| `fapd_manager.py` (online instance: status, start, stop, monitor thread) | `src/daemon.rs` |
| `__main__.py` (CLI), `splash_screen.py` | `src/cli.rs`, `src/application.rs` |
| `unapplied_changes_dialog`, restore prompt, trust-failure dialog | `src/dialogs.rs` |
| `[ui] initial_view` read in `application_feature.py` | `src/config.rs` |
| `strings.py` (main-window strings, same msgids) | `src/strings.rs` |
| About dialog + build-info.json | `src/window/mod.rs`, `build.rs`, `src/build_info.rs` |
| `database_admin_page.py` | `src/pages/trust/mod.rs` |
| `system_trust_database_admin.py`, `ancillary_trust_database_admin.py` (+ glade) | `src/pages/trust/admin.rs`, `resources/ui/trust_admin.ui` |
| `searchable_list.py`, `trust_file_list.py`, `ancillary_trust_file_list.py` | `src/pages/trust/list.rs`, `resources/ui/trust_file_list.ui` |
| `trust_file_details.py` (+ glade) | `src/pages/trust/details.rs`, `resources/ui/trust_file_details.ui` |
| `add_file_button.py`, `remove_deleted_dialog.py`, whitespace warning | `src/pages/trust/admin.rs` |
| `check.rs` (pyo3), trust epics in `system_feature.py`, `trust_reducer.py` | `src/trust/checker.rs`, `src/store/trust.rs` |
| `TrustChangeset` apply, `_changesets_to_map` | `src/trust/apply.rs`, `src/trust/changes.rs` |
| `session_manager.py` | `src/session/mod.rs`, `src/session/autosave.rs` |
| `changeset_wrapper.py` serialize/load, `apply_to_system` | `src/session/format.rs`, `Changeset::apply_to`, `operations::apply_changesets` |
| `operations/deploy_changesets_op.py`, deploy/checkpoint epics | `src/deploy/mod.rs` |
| `confirm_deployment_dialog.py` (+ glade), `deploy_revert_dialog.py` | `src/deploy/dialogs.rs`, `resources/ui/confirm_deployment_dialog.ui` |
| rules/config/filter difference dialogs, `filter_*_diff` | `src/deploy/summary.rs`, `deploy::dialogs::show_diff` |
| `daemon::deploy` / `rollback_fapolicyd` (pyo3), `util/fapd_dbase.py` | `src/deploy/backend.rs` |
| `rules/rules_admin_page.py` (+ glade) | `src/pages/rules/mod.rs`, `resources/ui/rules_admin_page.ui` |
| `editable_text_view.py`, `rules_text_view.py`, sourceview lang + style | `src/pages/editor.rs`, `src/rules/highlight.rs` |
| `rules_list_view.py`, `rules_status_info.py`, `editor_status_info.py` | `src/pages/rules/view.rs`, `src/pages/tree.rs` |
| `config/config_admin_page.py`, `config/trust_filter_admin_page.py` (+ glade) | `src/pages/text.rs` (one page, `TextDoc::{Config, Filter}`), `resources/ui/text_admin_page.ui` |
| `config_text_view.py`, `trust_filter_text_view.py`, `fapolicyd-config.lang`, `fapolicyd-filter.lang` | `src/pages/editor.rs` (`Syntax::Doc`), `src/textdoc/highlight.rs` |
| `config_status_info.py`, `trust_filter_status_info.py` | `pages::tree::status_nodes` |
| pyo3 `config_text`/`trust_filter_text`, `config_info`/`trust_filter_info`, `ConfigChangeset`/`TrustFilterChangeset` | `src/textdoc/mod.rs` |
| pyo3 `PyRule`, `to_vec`, `to_text`, `RuleChangeset.parse`, `reload_profiler_rules` | `src/rules/mod.rs` |
| `policy_rules_admin_page.py` (+ glade), `Switcher` | `src/pages/analysis/mod.rs`, `resources/ui/policy_analysis_page.ui` |
| `acl_list.py`, `subject_list.py`, `object_list.py` (on `searchable_list.py`) | `src/pages/analysis/list.rs` |
| `time_select_dialog.py`, `time_format_config_dlg`, `trust_reconciliation_dialog.py`, `confirm_change_dialog.py` | `src/pages/analysis/dialogs.rs` |
| pyo3 `EventLog` (`by_user`/`by_group`/`by_subject`/`subjects`/`begin`), `load_syslog`/`load_auditlog`/`load_debuglog`, event/user/group epics | `src/analysis/mod.rs` |
| list markup and colors (`_trust_markup`, `__markup`, `__colors`) | `src/analysis/markup.rs` |
| `util/acl.py` (`id`, `getgrgid`), `util/fs.py` `stat` | `src/analysis/details.rs` |
| `profiler_page.py` (+ glade) | `src/pages/profiler.rs`, `resources/ui/profiler_page.ui` |
| `FaProfArgs`, `_args_user_home_expansion`, `expand_path`, `_make_profiling_args` | `src/profiler/args.rs` |
| pyo3 `Profiler` / `ProcHandle` / `ExecHandle` (`profile_all`) | `src/profiler/run.rs` |
| `profiler_feature.py` (start / kill epics) | `src/profiler/mod.rs` (`ProfilerService`) |
| `profiler_reducer.py` | `src/store/profiler.rs` |
| output markup (`handle_tick`, `display_log_output`) | `src/profiler/output.rs` |
| `stats/stats_view_page.py` (+ glade) | `src/pages/stats/mod.rs`, `resources/ui/stats_page.ui` |
| `stats/views.py` (matplotlib figures) | `src/pages/stats/chart.rs` (`StatsChart`), `src/stats/chart.rs` (scales) |
| `stats_feature.py`, pyo3 `start_stat_stream`, `stats::read` | `src/stats/service.rs` (`StatsService`) |
| `stats_reducer.py`, pyo3 `Rec.summary` | `src/store/stats.rs`, `src/stats/mod.rs` |
| `signal_flush_cache` | `pages::stats` (Flush) |
| `help_browser.py` (WebKit2 window), `on_helpMenu_activate` | `src/help/window.rs` (`HelpWindow`), `src/help/mod.rs` |
| (WebKit's HTML rendering) | `src/help/html.rs` (tokenizer), `src/help/document.rs` (text layout) |
| `help/unavailable.html` | `resources/help/unavailable.html` (embedded) |

Behavior kept: menu sensitivity rules (root/PROF_UI_ENABLE/`/tmp/prof_ui_enable` for the
profiler, audit/stats features, daemon start/stop by status and root), `*` title marker
while changesets are undeployed, Deploy enabled only when dirty, unapplied-changes prompt
on close/quit, unsaved-page prompt on navigation, 5 s auto-dismiss toast (errors persist),
5 s daemon poll (`DISABLE_DAEMON_MONITORING`), session file filters, load failure dialog
with exit status 1.

Trust page behavior kept: system and ancillary tabs (ancillary opens first); T / D markup
and row colors per status; MTime as time-of-day for today, else date; "n / total files";
progress while loading; multi-select with the same button rules (Add To Ancillary only when
none are trusted; Trust only for discrepancies; Untrust for trusted or missing entries);
"Changes" column with Add / Delete, shown only when there are pending trust changes, and
pending deletes listed as plain rows; confirm before untrusting files missing on disk;
whitespace paths rejected from Add File with the same warning; ancillary re-check whenever
changes are applied.

Session behavior kept: the file format is unchanged (JSON array of `{"data", "type"}`
records; byte-identical to Python's output, verified against a Python-written file), so
sessions and autosaves move freely between the two UIs; `-a` autosaves on every change
to `<basename>_<YYYYmmdd_HHMMSS_ffffff>.json` (basename from `-s`, default
`<state dir>/fapolicy-analyzer.tmp`), keeping the newest `-c` (default 2); a normal exit
removes all autosave files, so they only survive a crash; at startup a prior session is
offered for restore (newest file that loads); Session > Open layers a session file's
changes on top of the current ones; Session > Save writes to the last opened/saved file.

Deploy behavior kept: unsaved-page warning first (via `Page::unsaved_changes`);
confirmation listing trust adds/deletes and "N additions and M removals made" for
rules, daemon config and trust filter, with a details view for each; optional
"Save As..." archive; automatic pre-deploy backup of `/var/lib/fapolicyd/` and
`/etc/fapolicyd/` (or the paths in `<config dir>/fapolicy_backup_manifest.txt`) to
`<state dir>/Fapolicyd_Backup_<timestamp>.tgz`, newest three kept, failure only
logged; fapolicyd stopped (15 s wait), configuration written, fapolicyd started
(15 s wait), or just written when it is not running; then "Keep these changes?" with
a 30 s countdown: Yes makes the deployed state the checkpoint, No / close / timeout
redeploys the checkpoint and puts the changes back as pending.

Tested end to end against a fake `org.freedesktop.systemd1` on a private bus
(`DBUS_SYSTEM_BUS_ADDRESS`): stop/start order, files written, backup contents (taken
before the write), revert restoring the files byte for byte, keep, and the error path
(no systemd: nothing written, changes stay pending).

Rules page behavior kept: editor and Rules View tabs with the Status Information pane
below; tab reads "Rules Editor *" while the text differs from the saved rules; toolbar
Validate (enabled until the text is validated), Save (enabled when changed) and Profile
(enabled only while profiling and nothing is unsaved); Save asks "Confirm Rule Save" when
there are invalid rules; a text that cannot be parsed at all (bad `[file]` marker, no
rules) reports "Error parsing the rules text"; Rules View groups rules by file with each
rule's messages under it, colors by severity, search, "N Rules" count, files expanded and
rules collapsed by default, expansion remembered across re-renders; Status Information
counts invalid rules / warnings / info with "rule N: message" lines; navigating away with
unsaved edits asks first (also before Deploy); `RulesAdmin { highlight_rule }` opens Rules
View and selects that rule. Saved rules are a normal rules changeset, so session save,
autosave, restore and Deploy (with Rule Details) already cover them.

Config and trust filter page behavior kept (the two Python pages were copies of each
other and are one `TextAdminPage` here): editor with Status Information below; toolbar
group "config" / "trust filter" with Validate (enabled until the text validates without
errors) and Save (enabled when changed), tooltips "Validate Config" / "Save Config" and
"Validate Filter" / "Save Filter"; Save asks "Confirm Config Save" (the title of both
glade dialogs) when there are errors; a text that cannot be read at all reports the
Python parse error msgid; Status Information lists "invalid config(s)" / "invalid
filters(s)" (msgid kept, typo included), warnings and info, groups collapsed; navigating
away or deploying with unsaved edits uses the config text for both pages, as Python did.
Saves are normal `DaemonConfig` / `TrustFilter` changesets, so sessions and Deploy
(Config Details / Filter Details) already cover them.

Policy analysis behavior kept: user/group, subject and object panes with details below
each; users first as the primary pane, the switch button on the primary lists swaps
the panes and clears the selections; the secondary lists fill from the primary
selection, objects from the last selected subject and the selected user or group;
User/Group tab switch drops the other tab's selection; selections survive refreshes
where the rows still exist; same columns, markup, colors and tooltips ("ST / AT / U",
"A / P / D", Rule, Perm); counts "N users", "N files"; details show `id`-style user
fields, group fields and `stat` of the last selected file; double click or "Reconcile
File" opens "Trust Reconsiliation" with Trust / Untrust as in Python; several rows give
"Trust Files" or "Untrust Files" with "Confirm Trust Changes"; "Go To Rule" opens the
rules page on that rule; toolbar Refresh plus Time (syslog, audit) or Open File (debug
log); "Showing events since 1 Hour" with the time dialog, preceded by "Syslog Format
Check" when events have no time; load failures show the Python parse error toast.

Profiler behavior kept: Execute File / Arguments / Run as User / Working Directory /
Environment Variables; toolbar Start, Stop, Analyze (opens the debug-log analysis of
the run's fapolicyd events) and Clear with the Python sensitivities; argument checks
with the Python messages, reported together in one "Invalid Profiler Session
argument(s)" toast; `$USER` / `$HOME` expansion in arguments, directory and
environment; `PATH` in the environment expanded (`$PATH`, empty and `.` entries, `..`)
and used to find a relative executable; the working directory defaults to the user's
home; logs in `/var/tmp/.fapa<epoch>.{events,stdout,stderr}`; fapolicyd stopped for the
run and started again after; "Profiler starting...", "pid: Executing cmd 0:00:05",
"Profiler terminating..." with a dot per second, then the Target fields and the three
logs; "Failed to initialize profiler backend." / "Failed to execute profiling
target."; the form comes back when the page is reopened; the rules page's
"Apply to Profiler" is enabled while a run is active (and the rules are saved).

Tested end to end with the fake systemd and a fake `/usr/sbin/fapolicyd` script:
fapolicyd stop / start around each run, uid, gid, working directory and environment of
the target, Stop, leaving and reopening the page mid-run, Analyze, and quitting the app
mid-run (fapolicyd is started again before the process exits).

### Profiler: deliberate differences

- **The run belongs to the application**, not the page, and its state is in the store,
  so leaving the page keeps the output and the Stop button working.
- **Quitting during a run stops it and waits** (up to 30 s) for the profiling
  instance to stop and fapolicyd to start again; Python exited and left both behind.
- **Target output goes straight to the log files.** Python piped stdout/stderr and only
  read them after the target exited, so a target writing more than a pipe buffer hung.
- **The target runs with the user's primary group** as well as the uid; Python only
  set the uid, so the target kept root's gid. Supplementary groups are dropped by
  `std::process::Command` in both.
- The executable found during validation (absolute path) is what runs; Python validated
  one lookup and let the child's own `PATH` lookup run the target.
- "Run as User" also accepts a numeric uid (the backend accepted it, the check did not).
- Environment values may contain `=`; `expand_path` handles `:.:` (Python inserted a
  literal `f:` there).
- A missing `/usr/sbin/fapolicyd` is reported as "Failed to initialize profiler
  backend." instead of a panic in a background thread; failed runs show their logs but
  cannot be analyzed.
- The form is insensitive while a run is active.
- Each log shown in the output is capped at 1 MiB, with a note pointing at the file.
- The output escapes the command line in the progress line (Python inserted it into
  markup unescaped).

Cache stats behavior kept: the report text (same lines as `Rec.summary()`), charts
"Object Cache" and "Subject Cache" (Hits / Misses), "Slots Used" (Object / Subjects)
and "Cache Evictions" (Object / Subject) over the last five minutes with no time
labels, matplotlib's first two line colors, the toolbar's Flush ("Flush Cache") writing
command 2 to fapolicyd's FIFO, and the stream started once and kept until exit (so the
history survives leaving the page). Built only with the `stats` feature, like the menu.

Tested with a script rewriting `/var/run/fapolicyd/fapolicyd.state` every second
(file missing at first, then appearing), Flush against a FIFO with and without a
reader, and leaving and reopening the page.

### Cache stats: deliberate differences

- **No matplotlib.** The charts are a small GTK widget (cairo lines, Pango text),
  autoscaled with "nice" ticks; text and grid follow the theme.
- **The state file is polled** once a second by modification time instead of watched
  with inotify. Python's watcher panicked (silently, on its thread) when the file did
  not exist yet, and its loop only saw the stop flag after another change. A missing or
  unreadable file is shown in the report pane until the first good read, with a hint
  about `do_stat_report`.
- The current report is shown right away; Python waited for the next file change.
- A report that fails to parse (e.g. read mid-write) is skipped instead of panicking.
- Flush runs on a worker: opening the FIFO blocks until fapolicyd reads it, which froze
  the Python UI. A failure shows "Failed to flush the fapolicyd cache." (new msgid).
- The time series are rebuilt from samples here, so `trust_db_pages_in_use` is right;
  `RecTs` in fapolicy-daemon records the max pages under that name.

Help viewer: the guide `help build` installs (`/usr/share/help/<lang>/fapolicy-analyzer/
User-Guide.html`, or `help/C/User-Guide.html` in a checkout) is shown in a read-only
text view instead of WebKit, which is not available for GTK 4 on EL9. It renders what
markdown2 produces from the wiki: headings, paragraphs, ordered and bulleted lists
(nested), emphasis, inline code and code blocks, block quotes, rules, simple tables,
links and local images (scaled to the text width). Kept from Python: one viewer at a
time (Help raises it), Back / Forward, the "unavailable" page when nothing is installed,
and the viewer closing with the main window.

Tested on the real User Guide built from the wiki (17 top-level sections, 20
screenshots): contents navigation, Back / Forward, find, the unavailable page and its
web link.

### Help viewer: deliberate differences

- **Not a browser**: no CSS, scripts or remote images (shown as `[alt text]`). Other
  local HTML pages open in the viewer; anything else (web, mail, other files) opens in
  the desktop's default application, and if that fails the address is shown to copy.
- **New: contents sidebar** built from the headings (levels 1 to 3), **find in page**
  (Ctrl+F; Enter or Ctrl+G for the next match) and Alt+Left / Alt+Right.
- **New: the guide is looked up per language** (`/usr/share/help/es/...` before `C`) and
  in `~/.local/share/help` as Python's `help:` scheme did; Python always opened `C`.
- The "unavailable" page is built into the binary, so it shows even when the working
  directory is not a source checkout (Python loaded it relative to the working
  directory).
- Images are scaled with gdk-pixbuf and `gdk::Texture::for_pixbuf`, which GTK 4.20
  deprecates; revisit if the GTK floor ever moves that far.

### Policy analysis: deliberate differences

- **Trust columns follow the trust checks**: statuses come from the store's check
  results, so they update when checks finish or files are trusted, without re-reading
  the log. Python re-read the log on every changeset change and only knew statuses
  once the trust page had loaded.
- **The log is read on a worker**, once per Refresh / Open File / time change; every
  selection is an in-memory query. Python ran `analyze()` per selection, per subject.
- **Audit times are not shifted** by the local UTC offset. Python added the offset for
  every log, which is right for syslog (local wall-clock times read as UTC) but moved
  the audit window by the offset. Debug logs carry no times and are not filtered.
- Subject access (A / P / D) counts only events inside the time window.
- Events without an executable subject or a path object are skipped and logged;
  the Rust analysis behind the Python UI panicked on them.
- User details come from the loaded user and group lists instead of running `id`
  through a shell; `stat` runs without a shell.
- Search filters as you type (Python filtered on Enter).
- "Go To Rule" works on all three sources (Python wired it for debug logs only).
- The time amount is a spin button (1 to 365); Python's entry crashed on non-numbers.
- The reconciliation dialog shows the file's `stat` and hash in the background.
- Pane sizes are fixed starting positions in the template instead of the main window's
  `resize_analysis_page` (which swapped width and height).
- New: when the panes swap, each keeps its width.

### Config and trust filter pages: deliberate differences

- Same editor as the rules page (no GtkSourceView): `fapolicyd-config.lang` keys are
  underlined and `=` is bold, `#` comments are gray italic. The key color is left to the
  theme (the Python style forced black, unreadable on dark themes).
- Problems are underlined in the editor (red errors, orange warnings), located by
  matching the parser's non-blank lines to the editor's lines.
- After Validate with errors, Validate stays enabled (Python set `validated = valid`;
  the rules page differs and is kept as it was).
- An empty editor counts as a change (Python ignored an empty text for Save).
- A system change that does not change the document no longer reloads the editor.
- The "Error loading Config/Package Filter text" paths are gone: the text comes from the
  loaded state and cannot fail.
- A parser panic is caught and reported as a parse error instead of aborting.

### Rules page: deliberate differences

- No GtkSourceView (not on EL9): the editor is a plain TextView with built-in undo and
  the same colors as `fapolicyd.xml`, highlighted by a small tokenizer that follows
  `fapolicyd-rules.lang`.
- Validation is shown in the editor too: invalid rules get a red wavy underline, rules
  with warnings an orange one (located per file, so duplicate rule text in two files
  maps to the right line).
- A system change that does not change the rules (e.g. a trust edit) no longer reloads
  the editor; Python reloaded on every changeset change and dropped unsaved edits.
- Rules View search keeps whole rules (with their file and messages) whose text or file
  name matches; the Python filter hid child rows of non-matching file headers.
- Profile is wired (writes `compiled.rules` and signals fapolicyd) but stays disabled
  until the profiler page publishes its running state.

### Deploy: deliberate differences

- If the requested "Save As..." archive cannot be written, nothing is deployed (Python
  ignored the failure). Cancelling the file chooser still deploys, as before.
- Partially written archives are removed when a backup fails.
- fapolicyd is started again even if writing the configuration failed, so a failed
  deploy does not leave the daemon stopped.
- Trust changes are listed as net changes (last action per path wins) rather than one
  row per action in every changeset.
- One details window per document shows removed (-) and added (+) lines; Python
  showed two lists. Lines that only moved are not reported, like `filter_*_diff`
  intended (that code skipped entries because it removed items while iterating).
- New "Deploying changes..." toast while fapolicyd restarts (up to ~30 s); Deploy is
  disabled meanwhile. Escape closes the details and countdown windows.
- Backups are written with the `tar` and `flate2` crates; no `tar` binary is needed.

### Session: deliberate differences

- Errors are reported instead of raised: a failed save shows a toast (new msgid), and a
  failed open shows one toast rather than Python's two.
- Restore tries older autosaves when the newest one fails to *apply*, not only when it
  fails to parse, and removes the restored run's autosave files right away.
- With nothing pending (for example after a deploy) this run's autosaves are deleted,
  as the Python docstring intended; Python wrote an empty `[]` autosave instead.
- Changesets are applied on a worker thread; a failing apply (e.g. an added file that no
  longer exists) leaves the state unchanged and reports "Error applying changes".
- The restore prompt still says Restore is under the "File" menu (it is under Session);
  the text is kept so the existing translation matches, but it should be fixed in both.

### Trust page: deliberate differences

- **Results are kept** in the store and refreshed by a new **Refresh** toolbar action,
  at startup, and (ancillary only) whenever changes are applied. The Python page re-hashed
  the whole system trust every time it was opened.
- **Filtering is live** (as you type) and stays available while loading; Python filtered
  on Enter and disabled the search during loads.
- **Loading is much faster**: rows are added in coalesced batches (at most 4 updates/s)
  instead of 200 rows every 200 ms. 150k entries list in under 2 s when hashing is cheap.
- **Details are computed off the main thread**; `stat` runs without a shell, so paths
  with quotes no longer break (or inject into) the command.
- **MTime sorts numerically** instead of by its display string.
- **Selected rows stay visible**: a translucent highlight is drawn over the status colors.
  (Fixed in this drop: the earlier `box-shadow` with `@theme_selected_bg_color` did not
  draw on GTK 4.14; it is now a gradient overlay, shared with the analysis lists.)


## Missing connections

None: every page and the help viewer are ported and there are no `todo!()` sites left.
The `--skip-unported` development flag is gone with them.

## Not ported yet

- **File logging**: Python logged to `<data dir>/fapolicy-analyzer.log` as well as stderr.
  Only stderr (env_logger) is wired; `RUST_LOG` works for targeted filtering.
- **`SU_OVERRIDE`** development override for daemon control.
- **Translations**: templates and `strings.rs` reuse the Python msgids, so existing `.po`
  files keep matching, but extraction must add `crates/gui/resources/ui/*.ui` and the Rust
  sources. EL9's xgettext (0.21) has no Rust parser; extract `tr("...")` with
  `xgettext --language=C --keyword=tr` or a small script. The About title msgid changed
  ("Acccess" typo fixed).

## Known issues outside this crate

- `fapolicy_trust::ops::Changeset::apply` unwraps I/O errors, so adding a file that
  disappears before the apply panics. The GUI applies on a worker thread and reports
  "Error applying changes", but a `try_apply` returning `Result` would be cleaner.
- `fapolicy_trust::filter` stores the error *kind* in `Line::Invalid` (e.g.
  `NonAbsRootElement`) instead of the offending line, and `Display` prints it. Saving a
  filter with an invalid line through "Confirm Config Save" therefore replaces that line
  with the error name (Python behaves the same, through the same crate). Keeping the
  source text in `Invalid` (and the kind as a separate field) would fix it.
- `fapolicy_daemon::conf` never produces `Line::Duplicate`, so repeated keys are not
  reported (the last one wins).
- `fapolicy_analyzer::events::analysis::analyze` unwraps the subject executable and object
  path, and the syslog date parser unwraps its numbers; the GUI does its own analysis
  and reads logs on a worker, so a bad line can at worst fail the load with a toast.
- `fapolicy_daemon::profiler::Profiler::deactivate` only restarts fapolicyd when the
  profiling instance is still alive, so if that instance dies on its own the system
  fapolicyd stays stopped. `Daemon::start` unwraps the spawn of `/usr/sbin/fapolicyd`
  on its thread (the GUI checks the binary first). Both affect Python the same way.
- `fapolicy_daemon::stats`: `read` unwraps the inotify watch and every parse and send
  on its thread, `RecTs::add` pushes `trust_db_max_pages` into `trust_db_pages_in_use`,
  and `Avg::reduce` sets `count` from `q_size` (and divides by zero with no samples).
  The GUI only uses `stats::parse`.
- `fapolicy_daemon::pipe` opens the FIFO with a blocking open, so any caller hangs while
  fapolicyd is not reading it.
- Memory: check results duplicate each entry's path and hash next to the system state's
  trust DB (about 320 MB RSS with 150k system entries, before the page is opened; the page
  adds about 25 MB). Sharing strings (`Arc<str>`) in `fapolicy-trust` would cut this.

## Next steps

1. **Workspace and packaging**: add `crates/gui` to the workspace; in the specs add
   `BuildRequires: gtk4-devel`, build `-p fapolicy-gui --release`, install the binary as
   `%{_sbindir}/fapolicy-analyzer` (or behind the existing `bin/fapolicy-analyzer` wrapper
   during the transition), and run `lock2spec.py --epel 9` / `--epel 10` to see which
   gtk-rs crates get vendored.
2. ~~Session manager and changeset serialization~~ (done). New pages only need to emit
   `Changeset` values through `operations::apply_changesets`; saving, autosave and
   restore work for all four types already.
3. ~~Trust database admin page~~ (done). Reuse its patterns: `TrustFileList` for other
   searchable lists, `unparent_children` in every custom widget's `dispose`, store
   selectors with a generation number for streamed results.
4. ~~Rules admin page~~ (done).
   ~~Config and trust filter pages~~ (done). `pages::editor::TextEditor` (syntax-tagged
   TextView with line marks) and `pages::tree::{TreeList, status_nodes}` are shared by
   all three editors.
5. ~~Deploy operation~~ (done).
6. ~~Policy analysis page~~ (done). `PageRequest::PolicyAnalysis(LogSource::DebugLog {
   from_profiler: true, .. })` is ready for the profiler to hand its log over.
7. ~~Profiler page~~ (done). ~~Stats page~~ (done).
8. ~~Help viewer~~ (done, built-in).
9. **Remove the Python UI**: drop `crates/pyo3`, maturin/uv and the python3-* Requires.

## Dev tools

`devtools/fake-systemd/run.sh` starts a private system bus with a fake
`org.freedesktop.systemd1` that answers for `fapolicyd.service` (status, start, stop)
and logs each call, so the daemon menu, status light and Deploy can be exercised
without a real fapolicyd:

```sh
eval "$(crates/gui/devtools/fake-systemd/run.sh)"
cargo run -p fapolicy-gui --features xdg -- -v
cat "$FAKE_SYSTEMD_DIR/calls.log"; kill $FAKE_SYSTEMD_PIDS
```

`devtools/fake-fapolicyd/fapolicyd` stands in for `/usr/sbin/fapolicyd` on a machine
without it (never where a real one is installed). With the fake systemd running and
the script copied to `/usr/sbin/fapolicyd`, Tool > Profiler runs end to end as root:

```sh
sudo install -m 755 crates/gui/devtools/fake-fapolicyd/fapolicyd /usr/sbin/fapolicyd
```
