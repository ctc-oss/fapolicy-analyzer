# fapolicy-gui GTK4 port

**Checkpoint 6 · 1 January 2027 · Backend and UI reference `eec2f2b` (PR #1157)**

This is a development preview of the Rust UI for EL9 and EL10. Preserve the
existing Python code, tests, Glade files, resources, translations, launchers,
packages and PyO3 bindings. The existing Rust crates are read-only dependencies.
The two GUIs must remain independently launchable.

**Use only isolated, disposable data.** Deployment and rollback have been
exercised against a private D-Bus service with synthetic policy files. Real
systemd and production recovery remain unverified. The profiler worker also
ran against real fapolicyd 2.0.1 in two diskless guests, each with its own
kernel and a simulated inactive service. Never install the test daemon or
test policy on a live system.

## Building and testing

Place `crates/gui` beside the PR #1157 crates in a private workspace. Add it to
that copy's workspace members. The checkpoint package includes separate locked
build inputs, an isolated display harness and the test logs. Leave upstream
`Cargo.toml` and `Cargo.lock` unchanged. The GUI manifest and EL9 binding
adjustment are unchanged from checkpoint 5. Packaging regenerates the lock
offline against the approved target registry. No new GUI dependencies were added.

The GUI pins gtk4-rs 0.11.5 with the GTK 4.12 API floor and requires Rust 1.92.
PR #1157 keeps its existing Rust 1.88 workflow. The checkpoint 6 builds use upstream Rust
1.92.0 on x86_64 in separate Rocky 9.9 and 10.3 RPM roots with matching EPEL
repositories enabled. These roots shared the host kernel. The scripts use
checksum-verified, locked sources with Cargo offline and the network isolated.

- EL9 ships GTK 4.12.3 and Pango 1.48.7. The stock binding requests Pango 1.50.
  Use the supplied EL9 lock and gtk4-rs patch. It gates seven unused TextTag
  methods. Do not enable the override's optional `pango_1_50` feature.
- EL10.3 ships GTK 4.16.7 and Pango 1.54.0. Use the stock binding and EL10 lock.
  Both builds use the distribution's native Pango.
- Native inputs include GTK, D-Bus, audit/auparse, libclang, gettext and
  `openssl-devel` for the existing util crate's libcrypto dependency. The
  packaging step supplies the liblmdb.pc alias for EL's lmdb.pc and excludes
  bundled LMDB, libdbus and gettext C sources. Both targets use system LMDB.

`audit` enables the Audit Log action, `stats` the Cache Stats action and `xdg`
per-user XDG paths. The current EL packages enable audit only. At checkpoint 5,
default, audit only, stats only, XDG only and all features passed the 222 GUI
library tests, Clippy on all GUI targets with warnings denied, symbol checks
and CLI help. Package formatting passed. The binary has no separate tests.
The profiler argument test now creates its own non-executable file because
an extracted root may have no `/etc/hostname`. Its validation rules are unchanged.

## Window and toolbar at 1B

The window releases its overlay child before disposing the composite template.
This fixes the GTK critical on Ctrl+Q found in 1A. Toolbar buttons still request
the original icons first. Where a theme omits them, the buttons can use symbolic
equivalents. Deploy can use `software-update-available-symbolic`. Two new tests
cover artwork selection, the missing-image placeholder and text-only rendering.

All nine startup selections opened and closed cleanly on each system under
Xvfb with Cairo and fatal GTK criticals. The tests exercised the debug chooser,
syslog, a complete and a partial audit event, and synthetic reports. They did
not start profiling, change a live policy or test Wayland. The desktop and RPM
checks remain separate milestones.

## Mapping from Python and PyO3

| Python | Rust |
|---|---|
| `main_window.py`, `main_window.glade` | `src/window/`, `resources/ui/main_window.ui` |
| GtkMenuBar / GtkImageMenuItem | GMenu model + `GtkPopoverMenuBar`, `win.*` actions |
| `action_toolbar.py`, `UIAction`, `UIPage.merge_actions` | `src/toolbar.rs` |
| `notification.py`, `notification.glade`, `notification.css` | `src/notification.rs`, `resources/` |
| `router()`, `UIPage`, `PAGE_SELECTION`, `LogType` | `src/page.rs` |
| redux store, system/application/notification features (main-window parts) | `src/store/` |
| `fapd_manager.py` (online instance: status, start, stop, monitor thread) | `src/daemon.rs` |
| `__main__.py` (CLI and logs), `splash_screen.py` | `src/cli.rs`, `src/logging.rs`, `src/application.rs` |
| `unapplied_changes_dialog`, restore prompt, trust-failure dialog | `src/dialogs.rs` |
| `[ui] initial_view` read in `application_feature.py` | `src/config.rs` |
| `strings.py` (main-window strings, same msgids) | `src/strings.rs` |
| About dialog + build-info.json | `src/window/mod.rs`, `build.rs`, `src/build_info.rs` |
| `database_admin_page.py` | `src/pages/trust/mod.rs` |
| `system_feature.py` draft, checkpoint and refresh | `src/operations.rs`, `src/store/mod.rs`, `src/store/serial.rs` |
| `system_trust_database_admin.py`, `ancillary_trust_database_admin.py` (+ glade) | `src/pages/trust/admin.rs`, `resources/ui/trust_admin.ui` |
| `searchable_list.py`, `trust_file_list.py`, `ancillary_trust_file_list.py` | `src/pages/trust/list.rs`, `src/pages/trust/row.rs`, `resources/ui/trust_file_list.ui` |
| `trust_file_details.py` (+ glade) | `src/pages/trust/details.rs`, `resources/ui/trust_file_details.ui` |
| `add_file_button.py`, `remove_deleted_dialog.py`, whitespace warning | `src/pages/trust/admin.rs` |
| `check.rs` (pyo3), trust epics in `system_feature.py`, `trust_reducer.py` | `src/trust/checker.rs`, `src/store/trust.rs`, shutdown in `src/application.rs` |
| `TrustChangeset` apply, `_changesets_to_map` | `src/trust/apply.rs`, `src/trust/changes.rs` |
| `session_manager.py` | `src/session/mod.rs`, `src/session/autosave.rs` |
| `changeset_wrapper.py` serialize/load, `apply_to_system` | `src/session/format.rs`, `Changeset::apply_to`, `operations::apply_changesets` |
| `operations/deploy_changesets_op.py`, deploy/checkpoint epics | `src/deploy/mod.rs` |
| `confirm_deployment_dialog.py` (+ glade), `deploy_revert_dialog.py` | `src/deploy/dialogs.rs`, `resources/ui/confirm_deployment_dialog.ui` |
| rules/config/filter difference dialogs, `filter_*_diff` | `src/deploy/summary.rs`, `deploy::dialogs::show_diff` |
| `daemon::deploy` / `rollback_fapolicyd` (PyO3) | `src/deploy/backend.rs` and the upstream service transaction |
| `util/fapd_dbase.py`, archive naming in `util/xdg_utils.py` | `src/deploy/backup.rs` |
| `main_window.py` pending changes, published trust and replay | `src/store/mod.rs`, `src/operations.rs`, `src/window/mod.rs` |
| `rules/rules_admin_page.py` (+ glade) | `src/pages/rules/mod.rs`, `resources/ui/rules_admin_page.ui` |
| `editable_text_view.py`, `rules_text_view.py`, sourceview lang + style | `src/pages/editor.rs`, `src/rules/highlight.rs` |
| `rules_list_view.py`, `rules_status_info.py`, `editor_status_info.py` | `src/pages/rules/view.rs`, `src/pages/tree.rs` |
| `config/config_admin_page.py`, `config/trust_filter_admin_page.py` (+ glade) | `src/pages/text.rs` (one page, `TextDoc::{Config, Filter}`), `resources/ui/text_admin_page.ui` |
| `config_text_view.py`, `trust_filter_text_view.py`, `fapolicyd-config.lang`, `fapolicyd-filter.lang` | `src/pages/editor.rs` (`Syntax::Doc`), `src/textdoc/highlight.rs` |
| `config_status_info.py`, `trust_filter_status_info.py` | `pages::tree::status_nodes` |
| pyo3 `config_text`/`trust_filter_text`, `config_info`/`trust_filter_info`, `ConfigChangeset`/`TrustFilterChangeset` | `src/textdoc/mod.rs` |
| pyo3 `PyRule`, `to_vec`, `to_text`, `RuleChangeset.parse` | `src/rules/mod.rs` |
| `rules/rules_admin_page.py`, pyo3 `reload_profiler_rules` | `src/pages/rules/mod.rs`, `ProfilerService::reload`, `src/profiler/run.rs` |
| `policy_rules_admin_page.py` (+ glade), `Switcher` | `src/pages/analysis/mod.rs`, `resources/ui/policy_analysis_page.ui` |
| `event_list.py`, All Events, login filter, diagnostics and evidence | `src/analysis/records.rs`, `src/pages/analysis/events.rs` |
| `acl_list.py`, `subject_list.py`, `object_list.py` (on `searchable_list.py`) | `src/pages/analysis/list.rs` |
| `time_select_dialog.py`, `trust_reconciliation_dialog.py`, `confirm_change_dialog.py` | `src/pages/analysis/dialogs.rs` |
| PyO3 `EventLog`, import diagnostics, rule links and identity queries | `src/analysis/mod.rs` and `src/pages/analysis/mod.rs` |
| list markup and colors (`_trust_markup`, `__markup`, `__colors`) | `src/analysis/markup.rs` |
| `util/acl.py` (`id`, `getgrgid`), `util/fs.py` `stat` | `src/analysis/details.rs` |
| `profiler_page.py` (+ glade) | `src/pages/profiler.rs`, `resources/ui/profiler_page.ui` |
| `FaProfArgs`, `_args_user_home_expansion`, `expand_path`, `_make_profiling_args` | `src/profiler/args.rs` |
| pyo3 `Profiler` / `ProcHandle` / `ExecHandle` (`profile_all`) | `src/profiler/run.rs` |
| `profiler_feature.py` (start / kill epics and shutdown) | `src/profiler/mod.rs` (`ProfilerService`), `src/application.rs`, `src/window/imp.rs` |
| Profiler Stop outside the current page, service control | `src/window/mod.rs`, `src/daemon.rs`, `src/store/mod.rs` |
| `profiler_reducer.py` | `src/store/profiler.rs` |
| output markup (`handle_tick`, `display_log_output`) | `src/profiler/output.rs` |
| `stats/stats_view_page.py` (+ glade) | `src/pages/stats/mod.rs`, `resources/ui/stats_page.ui` |
| `stats/views.py` (matplotlib figures) | `src/pages/stats/chart.rs` (`StatsChart`), `src/stats/chart.rs` (scales), `src/stats/series.rs` (samples and gaps) |
| `stats_feature.py`, pyo3 `start_stat_stream`, `stats::read_reports` | `src/stats/service.rs` (`StatsService`) |
| `stats_reducer.py`, pyo3 `Rec.summary` | `src/store/stats.rs`, `src/stats/mod.rs` |
| `signal_flush_cache` | `pages::stats` (Flush) |
| `help_browser.py` (WebKit2 window), `on_helpMenu_activate` | `src/help/window.rs` (`HelpWindow`), `src/help/mod.rs` |
| (WebKit's HTML rendering) | `src/help/html.rs` (tokenizer), `src/help/document.rs` (text layout), `src/help/loader.rs` (documents and images) |
| `help/unavailable.html` | `resources/help/unavailable.html` (embedded) |

## Trust, drafts and sessions at 2A

### Behavior kept

The System tab checks the last published LMDB records. The Ancillary tab
checks the editable primary file and fragments, including pending changes.
A row retains the backend record and its source through verification,
selection, the detail view and edits. Two sources for one path can have
different results. Add File accepts spaces. The empty destination selects the
primary file, a relative name selects a fragment, and a null destination
delegates an older path-only edit to the backend. Incomplete sources or
unavailable snapshots make trust edits read-only. Session replay enforces
the same guard even if the user never opens the trust page.

The GUI preserves the complete ordered edit queue. It displays only net
trust changes relative to the checkpoint, by source and path. A temporary
add followed by removal leaves no marker for a previously absent entry.
Rules, configuration and filter sessions retain the original input text.
The Python JSON array uses sorted keys, four-space indentation and ASCII
escaping. Trust data is itself a JSON string, either a legacy map or a
version 2 edit list for repeated paths or explicit destinations. The two
fixtures in `src/session/fixtures` come from the PR #1157 Python writer.

Open and Restore layer whole sessions over the draft. A failed batch
commits nothing. The main loop queues draft operations, takes their base
snapshots in order and rejects stale completions. Session Save waits for
pending edits. Quit waits for the queue before prompting. The autosave
writer serializes and rotates successful writes in order. Normal shutdown
joins the writer before removing this run's autosaves.

After a successful file operation, Keep refreshes the published view against
the old checkpoint. Revert uses the opposite pair, refreshes the old base and
replays the queue privately. The store swaps the checkpoint, draft and queue
together. An unconfirmed publication or a failed read produces a warning.
Replay failure preserves the recoverable draft and queue. These post-write
paths were tested with simulated publication results. The 2A display tests
only previewed and canceled deployment. The 3A tests exercise the writer.

## Rules, configuration and trust filters at 2B

### Behavior kept

Rules Editor and Rules View share the Status Information pane. Validate checks the
current text. Save is available for changed text and the editor tab gains an asterisk.
Rules View groups rules by source, supports search and selects a requested rule.
The profile action still depends on a running profiler and a clean buffer.
The configuration and filter pages share one editor with their own Validate and
Save actions. All three pages prompt on navigation with unsaved text. Quit checks
both editor text and pending changes after queued writes finish. Cancel keeps the
text. Deploy has its own unsaved changes prompt.

- **Rules.** Load the backend's `editor_text()` representation. It orders fragments
  by version, generates a marker and LF per file and separates bodies with one
  LF. The bodies retain spaces, tabs, blank lines, CRLF and missing final newlines.
  A markerless policy receives the backend's default name `00-analyzer.rules`
  on reload. Session records keep the submitted text, including typed marker order.
  Set `rules_target()` on the changeset before parsing. Check `validation_error()`
  for the entire policy. A bad set can require confirmation even if every rule
  is valid. Structural errors such as a malformed marker or an empty policy
  cannot be staged. Rules View shows rule rows. Status lists both sets and rules.
- **Configuration.** Use the loaded database text and `config_target()` for
  daemon version, capabilities and available worker limits. Use the parser's
  one-based line numbers. A `DraftOnly` diagnostic permits a normal save.
  The upstream publication plan rejects such a change until it is resolved.
- **Trust filter.** Read the selected path from the loaded system. An explicit
  setting wins. Otherwise the backend prefers a readable `rpm-filter.conf`,
  even if malformed, then `fapolicyd-filter.conf`. Keep the raw text. The backend
  supplies a `Line N: ` prefix for located diagnostics and emits warnings only
  for a complete tree. Unlocated diagnostics stay in the status pane.
- **Save.** A readable draft with errors shows “This draft failed validation.
  Save it anyway?” under “Confirm Rule Save” or “Confirm Config Save”. The
  filter retains the latter title and the configuration wording for navigation.
  Config and filter validation remains available after errors. The status headings
  keep the original strings, including “invalid filters(s) found”. A confirmed
  save adds the change to the draft. Session Save As, autosave and replay use
  that exact text. Publication has additional checks.

### Deliberate differences from Python

- GTK TextView supplies undo on EL9 without requiring GtkSourceView. Tokenizers
  follow the original language files and rule style. Config keys use the theme
  foreground for dark-theme readability. Red and orange wavy underlines mark
  errors and warnings. Errors take priority. Absolute character offsets keep
  the marks aligned through Unicode, CRLF and paragraph separators.
- Status rows include the physical file and line for rule and set problems.
  Loaded files use the backend's source boundaries. Before save, typed markers
  locate diagnostics even if the user reordered files. This avoids highlighting
  an identical line in the wrong fragment. Rules View search keeps matching
  rules with their file and messages so a matching child remains visible.
- The filter frame shows the selected path to make legacy precedence visible.
  Draft-only configuration warnings explicitly say “Draft only. Resolve before
  deployment.” to distinguish them from ordinary advice.
- Editing clears obsolete messages, underlines and rule rows. A new target
  invalidates previous validation. A save waits for the writer, checks that the
  page and requested edit are still current, then validates. Later typing survives
  imports and delayed saves, even when it restores the previous text. Clearing a
  document counts as an edit to prevent silent loss on navigation or quit.
- The editor reads the loaded state directly. An unreadable source stops startup
  before a partial editor can open. Parser panics during validation become errors.
  Session import rejects embedded NULs in editor records to prevent a hidden
  suffix from being lost when passing text through GTK.

## Deployment and rollback at 3A

### Behavior kept

- The store keeps the entire edit history for session saves. A worker calls
  `pending_resources` on each new draft. The title, Deploy action and quit
  check use its cached answer so edits that cancel out leave a clean window.
  A planning error leaves the work protected.
- A single writer reservation covers planning, confirmation, publication,
  the decision and the published trust refresh. A worker calls
  `deployment_plan` before preview and again after confirmation. Empty plans
  skip the archive, service and countdown. The backend rechecks its snapshots
  under the policy lock before writing.
- The preview includes only planned resources. Review the previous and new
  configuration, filter and rules in separate searchable panes with unchanged
  context. The GUI uses `similar`, the same line comparator as PyO3. Duplicates,
  moves, whitespace, empty lines and missing final newlines remain visible.
  The trust rows identify effective changes by path and source.
- Save As writes the requested tar.gz before the automatic backup. The
  manifest is `fapolicy_backup_manifest.txt` in the application configuration
  directory. Its absence selects `/var/lib/fapolicyd` and `/etc/fapolicyd`.
  Archive members omit the leading slash. The application data directory
  holds the last three automatic `Fapolicyd_Backup_*.tgz` archives. Failure
  of the automatic copy is logged and deployment proceeds, as in Python.
  The backend independently creates recovery material for its transaction.
- Use `deploy_with_service(draft, false)` for publication. The backend stops
  and restarts a running daemon, and leaves a stopped service inactive. Keep
  promotes the deployed snapshot and clears pending edits. No, Escape, closing
  the decision window or reaching 30 seconds invokes
  `deploy_with_service(checkpoint, true)` on the exact pre-edit checkpoint.
  Its shared journal records original bytes and which paths were absent.
  The earlier forward call on the checkpoint could return success without
  restoring any files. PR #1157's Python binding already uses explicit rollback.
- Keep and rollback refresh published trust from LMDB against the previous
  inventory. After rollback the GUI privately replays the saved queue and
  swaps the base and draft together. A delayed publication or a read failure
  produces a warning. A replay failure leaves the queue available for export.
  Show native checker output, source locations, local-grammar warnings and
  recovery paths. Editing the corresponding document clears its stale native
  checker notice.

### Deliberate differences from Python

- The unsaved editor prompt identifies the affected document and explains
  that unstaged text stays in the editor and is excluded from deployment.
  The confirmation explains that a stopped service will remain stopped.
  Start, Stop and Deploy are disabled during the flow to avoid competing
  service requests. A progress notification covers the write. Success is
  reported after the user's decision and the state transition so a rollback
  failure cannot appear alongside an earlier success message.
- Canceling the requested archive or failing to write it cancels deployment.
  Python can proceed in both cases. Treat the user's request as a prerequisite
  so a write never proceeds without the chosen backup.
- The Rust writer uses private temporary
  files, finishes and synchronizes the archive before publishing it and
  preserves an existing destination on failure. It rejects unsafe destinations
  including symlinks, source overlap, policy paths, the manifest and automatic
  backup names in the rotation directory. Blank manifest lines are ignored.
  Broken or empty manifests fail to avoid backing up the wrong files.
  Automatic archives stay in the data directory
  without a fallback to a shared temporary directory. Rotation only considers
  regular files with timestamped names and runs after a successful save.
  This protects unrelated files and retains previous backups if the new
  archive fails.
- Diff panes mark changes in bold and label CRLF and lone CR explicitly to
  expose differences that GTK would otherwise render identically. A monotonic
  timer rejects late Keep clicks even when the main loop was delayed.
- After partial publication, a failed rollback or failed reconciliation,
  preserve session export and require a fresh load before another deployment.
  This prevents a subsequent write from using a checkpoint that no longer
  agrees with the backend journal. Check the recovery path and service status
  before reloading. A failed restart can leave the service stopped and the new
  files on disk.

## Inherited screens and controls

The following descriptions document the recovered implementation. Earlier timing
figures and tests are historical. Checkpoint 1A exercised Cache Stats and the
syslog identity view. Checkpoint 1B covered startup and shutdown for all routes.
See the 3B section for the current profiling flow.

The main window uses menu sensitivity rules (root/PROF_UI_ENABLE/`/tmp/prof_ui_enable` for the
profiler, audit/stats features, daemon start/stop by status and root), `*` title marker
while effective edits are pending, Deploy enabled only when dirty, unapplied-changes prompt
on close/quit, unsaved-page prompt on navigation, 5 s auto-dismiss toast (errors persist),
5 s daemon poll (`DISABLE_DAEMON_MONITORING`), session file filters, load failure dialog
with exit status 1.

The ancillary tab opens first. Both tabs keep status colors, multi-selection,
progress, modification dates and selection details. The Changes column appears
only while trust edits have an effect. Pending deletes cannot be edited again.
Missing files require confirmation before removal. Read errors and unverifiable
entries remain distinguishable from missing files.

## Policy analysis at 4A

The worker uses the backend importers for syslog, audit and debug files. The
model retains all parsed observations, including both logged trust values, raw
records, timestamps, permissive state, policy identity and partial decisions.
Rejected and ignored counts and sampled diagnostics stay with the report.
The identity view lists the observed users and groups, including numeric IDs
without a local account. It applies a single absolute cutoff before aggregating
access. The time limit defaults on for audit and off for syslog. Untimed records
remain available when the limit is off.

Each repeated object observation has its own selection key. Bulk trust prompts
count each selected path once. Go To Rule needs a matching policy digest and a
valid ordinal. The handler rechecks the current draft before navigation and
rejects stale links. Fallback and unknown decisions cannot masquerade as
denials. Current inventory is independent of logged trust.

All Events is the opening tab. It includes observations missing the keys
needed for By Identity. Rows initially follow import order. Each points back
to its original observation even after sorting or searching. The worker builds
the display strings and case-folded search index with GLib. Login, text and
time filters combine. The login list reflects the current window and keeps an
absent login distinct from Unset (4294967295). Text matches displayed cells
and raw evidence. Changing the time window resets the other two filters.
The summary keeps full import totals and a separate visible count. The first
sampled problem appears below it. Open Import details to select and copy all
the samples with Ctrl+A and Ctrl+C.

The evidence pane shows both sets of fields, the raw record and any policy
identity. Partial, permissive, fallback, rule zero and unverified outcomes
have individual explanations. A missing or relative path has unknown inventory.
An absolute path with no database record shows no match. A completed check
updates current inventory without changing logged trust. Both tabs resolve
rule links through the same worker and discard results from older loads.

### Deliberate differences in analysis

- GTK4 column headings allow an optional sort, including numeric rule and
  credential order. The first credential determines numeric order for lists.
  Cell tooltips expose long values, and the lower pane has room to copy
  evidence. By Identity sorts access and trust by their values so colors
  and translated markup cannot affect ordering.
- The backend retains repeated field names. Display each occurrence in stable
  key order so no evidence is lost when a key repeats. Control characters
  are escaped for display. GTK receives plain text for paths and log fields.
- File metadata runs on a worker with a literal path after the option
  terminator. Account details use the loaded account snapshot. This keeps
  lookups off the GTK thread. Missing local accounts use numeric labels.
  Filtering removes hidden selections from dependent panes. Refresh disables
  both views while the old log is being replaced.

## Cache Stats at 4A

The application starts one backend `read_reports` stream on first use. It reads
both `/run/fapolicyd/fapolicyd.state` and `/run/fapolicyd/fapolicyd.metrics`.
The backend handles legacy combined reports, missing and replaced files,
independent timestamps, reset detection and the five-minute window. Each store
update replaces the summary and both timelines together. Pending callbacks
are ignored after shutdown. A watcher error preserves the last readable sample
and allows a later page open to retry.

The report matches the PyO3 summary. Missing counters show an em dash. A count
without a percentage remains a count. Per-worker capacities and totals are
separate. The GTK4 charts use Cairo and Pango. Hits, misses and evictions use
the metrics clock, while slot usage follows the state clock. Markers show
isolated measurements. Gaps and dashed reset boundaries prevent false lines.
Exact 64-bit counts are retained until conversion to drawing coordinates.
Flush reports submission without claiming activation.

**Deliberate differences.** The spec keeps the stream alive across navigation.
The Python UI at PR #1157 stops it after the last viewer closes. Returning to
Cache Stats here includes samples received while another page was visible.
Cairo and Pango draw the charts with compact tick labels and a legend above
the plot to keep isolated points visible. Clocks and endpoints round to the
nearest microsecond with ties to even, including rollover to the next second.
The selectable summary label keeps the first lines visible when a report
is missing during initial layout. The status above the label explains the retry.
Flush runs on a worker to avoid blocking input and preserves the backend path
and reason on failure. A replacement character in damaged reset text prevents
a NUL from hiding the rest of the report. Debug logging records stream starts,
sample counts and cancellation without logging report contents.

## Profiler lifecycle and reload at 3B

### Behavior kept

- Start validates the five form fields together. A worker resolves the selected
  user or numeric UID, primary GID, executable, arguments, working directory and
  environment. The target inherits the environment with the submitted overrides.
  A missing program or working directory prevents activation.
- The application owns the run across page changes. One worker owns one
  `fapolicy_daemon::profiler::Profiler` from `activate_cancellable` through
  `run_target`, any calls to `reload`, and `finish`. The backend holds the policy
  lock, records the prior service state and starts a foreground permissive
  daemon. Readiness precedes launch. An initially inactive service stays
  inactive. Cancellation during startup also runs backend cleanup.
- The target writes stdout and stderr directly to separate files. The form
  is read-only during the run. The page shows the PID, command and elapsed
  time, restores the form on return, and offers Clear Fields when idle.
  On completion, Target Output includes the capture paths, escaped output
  and any execution and recovery errors. Analyze opens the debug event
  import for a run that reached Exec, including targets that exited nonzero.
- Start uses the existing policy. Apply to Profiler on Rules submits the
  saved rules through the active session. An unsaved buffer cannot be
  submitted. The backend validates the candidate and can restore the
  previous override when the FIFO write fails. A successful submission
  still says “Rules submitted. Active policy is unconfirmed.” Only a
  daemon report can establish the active ruleset identity.
- Stop requests cancellation and waits for the worker to finish. The
  backend supervises the immediate child, restores the original compiled
  rules or their prior absence, and attempts to restart a previously active
  service. A failed restore can retain a backup and suppress service restart.
  The GUI presents the reported path and both errors when available.
  Inspect the policy and service before trying again.

### Deliberate differences from Python

- Reserve one private `/var/tmp/.fapa-*` directory per attempt, with mode
  0700 and separate 0600 files named `stdout`, `stderr` and `events`.
  The backend creates `events` exclusively. The recovered GUI used to create
  that file first, making every activation collide. PR #1157's Python
  binding already leaves the path unused. Private directories keep the
  three files together and prevent reuse of names from a previous run.
  Only keep the directory once a target starts. Failed setup leaves no
  new logs. A completed capture stays on disk for later analysis.
- Resolve relative working directories once and check the default home
  before stopping the service. Clear earlier output when starting a new
  attempt. Use a run serial across Clear to reject late reads. Bound each
  displayed stream to its first MiB to keep the viewer responsive. Identify
  omitted bytes and preserve the full file. Invalid UTF-8 and embedded NULs
  render as replacement characters so binary output does not truncate a log.
- Show Stop on other pages during a run. Disable Deploy and manual service
  control from validation through recovery to avoid overlapping service
  requests. Editing and saving rules remain available. Enable Profile only
  while a target runs with a clean buffer and no pending request. The worker
  processes one reload at a time to keep writes ordered with restoration.
- After the ordinary discard prompt, closing the window requests Stop while
  the main loop remains responsive. A failure or a 30-second deadline keeps
  the window open to show the diagnostic. The deadline does not claim successful
  recovery or force a restart. Application shutdown has a separate bounded
  fallback if it bypasses the window.

## Desktop, notifications and Help at 4B

### Behavior kept

GTK checks the requested display before logging, loading policy or registering
session cleanup. A missing or unreachable X11 display returns status 1 with the
existing translated diagnostic. Help and version flags work without a display.
The checks preserve both old logs and a recoverable autosave down to its mtime.

The window keeps the existing shortcuts for Open, Save, Save As, Quit and Help.
F1 raises one guide per application. Alt+H then A opens About. The optional
`FAPOLICY_BUILD_INFO` JSON override and the existing checkout resource use
`os_info` and `time_info`. Missing or damaged fields display as question marks.
The active build, privilege checks and service state still control Audit Log,
Cache Stats, Profiler, Start and Stop. Restore requires a recoverable session.

Policy text, highlighting, selections and trust rows use the reading colors
from PR #1157. Window controls follow the desktop theme. A notification leaves
the toolbar above the overlay. Errors wait for dismissal. Information, warning
and success messages each get five seconds at the front of the queue. Repeating
the same text still gives each message its own turn and clears selection.
Wrapped diagnostics can scroll and the user can select and copy literal text.

The file log defaults to INFO, stderr to WARNING. One or two verbosity flags
select INFO or DEBUG on both. An explicit log level always sets the file level
and sets the terminal level only in verbose mode. Open relative to a pinned
directory descriptor, refuse symlinks, require a single regular file owned
by the effective user and tighten modes before truncation. Leave the process
umask alone. New files get 0640 in the packaged path or 0600 with XDG.
Stricter local modes survive. Use isolated log directories for tests.

### Deliberate differences from Python

- Use `fapolicy-analyzer-gui.log` to avoid truncating the Python log. In a
  non-XDG build it lives under `/var/log/fapolicy-analyzer`. Development
  builds follow the Rust state path under `$XDG_STATE_HOME/fapolicy-analyzer`
  or `~/.local/state/fapolicy-analyzer`. Python uses its data directory.
  Reject a foreign-owned or group/world-writable parent. On open failure
  report the path and continue with stderr. A terminal-only `RUST_LOG`
  override supports Rust diagnostics. CRITICAL maps to Rust ERROR.
- A selectable, height-limited status overlay keeps Close within reach for
  long unbroken paths. Escape dismisses the front message after focused
  controls have had their turn. Dismissal from the message restores the last
  live editor focus. A toolbar refresh clears focus only in the toolbar before
  removing buttons, then restores an enabled action with the same group and
  name. This fixes a GTK critical observed during Stop on the Rules page.
  A notice can still temporarily cover controls inside the page.
- Use the native GTK4 About dialog and menus. Preserve the original Glade
  title key, including its spelling, for translation. The application name
  itself is spelled correctly. Some icon themes use symbolic alternatives.
- Keep the existing Python catalog intact. 244 of the 278 keys extracted
  from the reference UI and Glade match. The 34 other reference messages
  and 65 GTK4-specific keys are listed in the review bundle. Many are
  tied to replaced controls or diagnostics. The Spanish file has 36
  nonempty entries, 22 used by the current reference and 18 shared.
  The four other keys are two unused constants, a page identifier and the
  Glade countdown placeholder. Keep English fallback where translations
  are absent. Preserve both the reference restore prompt's mention of
  File (the action is under Session) and the Config wording on Trust Filter
  confirmation. Format existing placeholders after gettext lookup.
- Use a read-only GTK text viewer on both systems because EL9 lacks WebKitGTK
  6. Look in each language under `/usr/share/help` and `~/.local/share/help`
  for `fapolicy-analyzer/User-Guide.html`, then fall back to C, a checkout
  at `help/C/User-Guide.html` and the embedded unavailable page. The Python
  viewer defaults to C. Installation of the Spanish guide alone does not
  translate missing prose.
- Support the generated guide's headings, lists, emphasis, code, quotations,
  simple tables, local media, links and history. A worker locates, reads and
  parses the guide and decodes images. The viewer ignores stale completions
  and resizes images to the pane. Navigation supports encoded paths and
  fragments, a contents sidebar, Back and Forward, Ctrl+F and next/previous
  matches. No scripts, web styles or remote image downloads. Missing media
  uses alt text. Local HTML stays in the viewer. Other links use the desktop
  handler or show a copyable address if launching fails.

## Sessions and trust

### Deliberate differences in session and draft handling

- A single ordered queue and revision checks prevent older workers from replacing
  newer drafts. Typing during a save updates the comparison baseline without
  replacing the more recent editor buffer.
- File I/O runs off the GTK thread. Saves use GLib consistent and durable writes
  with private permissions for new files. A write failure leaves the last good
  file intact. A failed Open leaves the previous Save destination unchanged.
- Restore examines only files present at startup. It tries older candidates on
  decode or apply failure. A successful fallback warns once and retains newer
  failed files under `unrestored-` names. If a recovery link cannot be created,
  the original is preserved. An entirely failed restore remains retryable.
- Autosave discovery accepts timestamped regular files only, protecting manual
  exports and symlinks. A clean draft clears this run's autosaves. Normal
  cleanup waits for pending writes. The Python restore prompt still names
  the File menu. The GUI retains its existing translation and Session menu.

### Trust administration at 4A

Search, counters, source labels and sorting follow the displayed rows.
Checked details stay available if the underlying file disappears. A new
check can then report the file missing. Both system and ancillary lists
discard hidden selections and keep matches as incremental filters settle.
The action handler reads the current selected rows again before staging
an edit. This fixes the recovered GUI's stale Untrust action on an empty list.
Refresh checks the loaded database again. After repairing a malformed
fragment, reopen the application so it reads the changed sources. Closing
the window clears focus before detaching the template. This prevents a
GTK critical on Ctrl+Q while the System tab has focus.

### Deliberate differences in trust handling

- Search stays usable during loading so matching entries can be inspected
  before all checks finish. Equal paths use the source as a tie-breaker to
  keep repeated destinations distinct. An em dash marks an unavailable
  modification time so it cannot be confused with a missing file.
- GTK4 puts the destination control above the list because the native chooser
  lacks the old extra widget. Select an existing fragment, Primary or New.
  Ambiguous path-only analysis edits are disabled to avoid guessing a source.
- Details show the same checked snapshot as the row, avoiding a second hash
  of a potentially different file. Refresh starts a new check. The diagnostic
  markers distinguish missing (U), failed reads (E) and unverifiable records (?).
- Checks persist across navigation. Editing a draft leaves the published
  check running. Incoming batches carry their run generation. Older results
  cannot replace newer rows. Verification uses bounded worker messages and
  coalesced updates. Search filters live, modification times sort numerically
  and the highlight gradient keeps selections visible over row colors.
- The store retains every trust edit for session replay. The trust page and
  deployment preview compare only touched paths against their previous sources,
  so canceled edits do not appear as pending writes.

### Large trust databases at checkpoint 5

**Behavior kept.** The Ancillary tab opens first. Both checks still start
independently of the visible tab. Returning from Rules reuses the published
results. Sorting, file counts, duplicate sources, stored and checked hashes,
status markers and destination-specific edits use the same trust entries.
A new generation clears obsolete selections even on an unmapped tab.

**Deliberate differences from Python and the reason for each change**

- A cached System check created a long pause even when the user only wanted
  the Ancillary tab. Defer building System rows until mapped and append up to
  2,048 checked results per callback. Each continuation holds a weak page
  reference and reads the latest generation. The progress display includes
  any remaining row construction. This preserves the check across navigation.
- Share a live row's path with its check and format its date at cell binding
  to avoid allocating a second path and formatted date for every result.
  Pending removals keep their own path. Numeric time sorting is unchanged.
- A cleared search bypasses per-row matching. Check for an empty query on
  the next GTK idle turn so replacing text skips a transient empty search
  and a full list rebuild. When GTK moves a selection without reporting a
  new selection, refresh details and button sensitivity
  by row identity. In 4B the row could stay selected with an empty pane.
  If filtering hides the row, clear details and actions.
- Refresh and shutdown mark the previous work cancelled and close its queue
  so blocked senders can wake. Workers check between records and drop partial
  batches. GTK never waits for a filesystem read. Debug logs include generation,
  status totals and worker time to distinguish hashing from display latency.
  A read already in progress may finish before cancellation takes effect.

## Preview packages at checkpoint 6

The private source package is `fapolicy-analyzer-gtk4`. The existing RPM named
`fapolicy-analyzer-gui` contains the Python UI. Keep these package names
distinct. Start the Rust preview with `/usr/bin/fapolicy-analyzer-gui` or the
**File Access Policy Analyzer (GTK4 Preview)** desktop entry. The desktop
filename follows the GTK application ID. It requests no privilege escalation.
No default handler, daemon action or migration runs at package installation.
The packaging directory, specs and source preparation tools ship separately
in the checkpoint bundle. Existing specs and vendoring scripts stay unchanged.

| Existing component | Preview counterpart |
| --- | --- |
| `data/fapolicy-analyzer.desktop` | `io.github.ctc_oss.FapolicyAnalyzer.desktop` |
| `ui/__main__.py` and `session_manager.py` | `src/session/mod.rs` and `src/logging.rs` |
| `application_feature.py` and shared settings | `src/config.rs`, `src/application.rs` |
| EL Python GUI subpackage | Separate `fapolicy-analyzer-gtk4` source and binary RPMs |

**Behavior kept.** The normal RPM enables audit. A separate build also
exercises statistics. Site settings select the initial page and the same
backend paths. Explicitly saved sessions and the `--session` override remain
compatible. The preview reads an installed shared guide when available and
retains its embedded unavailable page otherwise.

**Deliberate differences for coexistence**

- The preview reads both settings views from one snapshot. A missing
  config uses defaults in memory so starting it cannot create Python's
  `/etc/fapolicy-analyzer/config.toml`. Invalid settings still fail visibly.
  A broken symlink is an error. An invalid optional UI setting falls back
  to Rules. Startup applies the same build feature gates as the menus.
- The new default recovery basename is `fapolicy-analyzer-gtk4.tmp`.
  Python and the previous Rust preview used `fapolicy-analyzer.tmp`.
  An older draft can be opened explicitly under Session. This prevents
  automatic recovery or cleanup of the other application's work, including
  in shared XDG locations. Do not give concurrent instances the same
  explicit autosave basename or edit live policy concurrently.
- The Rust log and packaged Spanish catalog have distinct paths. The catalog
  still uses the original gettext domain and msgids. The RPM owns no Python
  modules, PyO3 extension, common configuration, policy or service files.
- Each target resolves the whole workspace to keep optional dependencies
  visible. EL9's CLI-only sysinfo 0.39.6 declares Rust 1.95. It is outside
  the GUI dependency graph. The preview builds only `fapolicy-gui` with
  Rust 1.92. Recheck the CLI before any attempt at a unified package.

## Known issues and next steps

- **Shared backend limitation.** A literal line like `[other.rules]` in a
  malformed on-disk fragment is displayed as a body line. On reparse, the
  upstream editor format treats it as a marker. Python uses the same format.
  Check fragment boundaries when repairing malformed input. The load failure
  dialog shared with Python still mentions the trust database and rules even
  when a configuration or filter read fails. Consult the log for the cause.
- **Profiler limitations.** The shared backend stops the direct child.
  Descendants that detach can outlive it. This also affects Python. A
  successful FIFO write has no acknowledgement. A service restart can fail
  even after the correct policy is back on disk.
  The shared profiler can return a recovery failure when its private
  daemon exited unexpectedly even if the files and service were restored.
  Both front ends need the underlying error and service state for diagnosis.
  Events before the session marker have no inferred permissive flag.
- **Statistics limitation.** Both UIs depend on a backend watcher with a
  cancellation flag and no join handle. A normal exit verifies cancellation
  was requested. It cannot prove the exact instant the watcher returned.
- **Log path handling.** The shared XDG helper expects a UTF-8 path. The
  GUI uses an OS string for its log path. Other calls to shared configuration
  helpers retain the same limitation, including through Python bindings.
- **Release review** — Keep these unsigned preview builds private. Review
  the source licenses, repository snapshot and EL9 binding override before
  distribution. Default launcher changes and Python removal are outside
  this roadmap.

## Development tests

Earlier checkpoint bundles contain separate build scripts and an Xvfb harness
using synthetic files, a private display and a private D-Bus daemon without
systemd or service activation. The GUI runs in the matching read-only RPM root.
The bundle also includes Python fixture verification and xdotool interaction
tests for all three editors, trust editing, preview cancellation and session
recovery. In 4A a separate offline probe ran the GUI models and upstream file writer
in a new guest with temporary `/etc` and `/tmp` for each filter selection.
It checked exact bytes, file presence and rejection of invalid publication plans.
The separate deployment harness uses a private implementation of
`org.freedesktop.systemd1` with a synthetic LMDB publisher. The 4A transaction
probe checked partial writes, stale input and a simulated native checker
refusal. Both use disposable mounts. The original development helpers
remain unchanged. Never install test helpers over live system files.

The 3B Xvfb controller uses the script in `devtools/fake-fapolicyd` inside
a private guest. Its modes cover delayed readiness, timeout, startup refusal
and early death. A prior worker probe checked policy locks, exact recovery,
output volume and reload backpressure. The earlier diskless EL9 and EL10.3 guests
linked the all-feature GUI library, used real fapolicyd, its native checker
and kernel fanotify, and compared the reported ruleset identity with the
candidate. Service control is simulated. SELinux is disabled in those
guests. See the checkpoint report for reproduction and evidence.


The 4A controllers exercise the installed GTK libraries in each RPM root
with private syslog, audit, debug, inventory and report fixtures. They
check selection, navigation, sorting, visible counts, clipboard text,
access failures and recovery. The cache tests include a report received
on another page, gaps, resets, both FIFO paths and shutdown. All fixtures
and controllers live outside the crate. No host service is signaled.

The 4B bundle reruns the GTK workflows above with simulated services. It adds
invalid displays, log paths, About, keyboard and focus checks, light and dark
themes, a 4A notification comparison, and isolated gettext and Help installs.
The installed guide rendered 29 headings, 33 images and 28 links. No live
browser, real daemon, systemd, screen reader, Wayland compositor or RPM
installation was used in 4B. The earlier low-level worker and
diskless guest results remain historical.

The checkpoint 5 bundle includes a separate release-mode launcher linked
to the all-feature GUI library. It checks the GTK display type, actual model
counts, selected object, details, navigation and release of the prior tab
and model. A second controller drives the unmodified executable and quits
during a replacement check. Both targets use Xvfb, nested Xephyr and native
Wayland clients of nested Weston. The fixture holds 150,001 LMDB records
and 150,000 distinct 4 KiB files on tmpfs. It covers one altered file and
one missing path. The bundle's MEASUREMENTS.md reports timings and RSS,
including the 4B controls. These runs measure software rendering and
in-memory filesystem work. Physical disk, direct GPU, full desktop sessions
and cancellation inside a single blocked read remain unmeasured.
