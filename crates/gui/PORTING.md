# fapolicy-gui GTK4 port

**Checkpoint 1B · 1 January 2027 · Backend and UI reference `eec2f2b` (PR #1157)**

This is a development preview of the Rust UI for EL9 and EL10. Preserve the
existing Python code, tests, Glade files, resources, translations, launchers,
packages and PyO3 bindings. The existing Rust crates are read-only dependencies.
The two GUIs must remain independently launchable.

**Use only isolated, disposable data.** The inherited deployment path can report
a successful Revert without restoring the original bytes. The profiler creates
an event file that HEAD requires to be absent. Version 2 trust sessions are
unsupported. Do not use this preview to deploy, profile or edit real sessions.

## Building and testing

Place `crates/gui` beside the PR #1157 crates in a private workspace. Add it to
that copy's workspace members. The checkpoint package includes separate locked
build inputs, an isolated display harness and the test logs. Leave upstream
`Cargo.toml` and `Cargo.lock` unchanged.

The GUI pins gtk4-rs 0.11.5 with the GTK 4.12 API floor and requires Rust 1.92.
PR #1157 keeps its existing Rust 1.88 workflow. The 1B runs used upstream Rust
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
  current lmdb-sys build compiles its own LMDB C source even with lmdb-devel
  present. Check the packaging treatment of this copy at checkpoint 6.
  The detail panes use `stat` from coreutils.

`audit` enables the Audit Log action, `stats` the Cache Stats action and `xdg`
per-user XDG paths. The current EL packages enable audit only. On each target,
default, audit only, stats only, XDG only and all features passed the 144 GUI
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
| `time_select_dialog.py`, `trust_reconciliation_dialog.py`, `confirm_change_dialog.py` | `src/pages/analysis/dialogs.rs` |
| PyO3 `EventLog`, import diagnostics, rule links and identity queries | `src/analysis/mod.rs` and `src/pages/analysis/mod.rs` |
| list markup and colors (`_trust_markup`, `__markup`, `__colors`) | `src/analysis/markup.rs` |
| `util/acl.py` (`id`, `getgrgid`), `util/fs.py` `stat` | `src/analysis/details.rs` |
| `profiler_page.py` (+ glade) | `src/pages/profiler.rs`, `resources/ui/profiler_page.ui` |
| `FaProfArgs`, `_args_user_home_expansion`, `expand_path`, `_make_profiling_args` | `src/profiler/args.rs` |
| pyo3 `Profiler` / `ProcHandle` / `ExecHandle` (`profile_all`) | `src/profiler/run.rs` |
| `profiler_feature.py` (start / kill epics) | `src/profiler/mod.rs` (`ProfilerService`) |
| `profiler_reducer.py` | `src/store/profiler.rs` |
| output markup (`handle_tick`, `display_log_output`) | `src/profiler/output.rs` |
| `stats/stats_view_page.py` (+ glade) | `src/pages/stats/mod.rs`, `resources/ui/stats_page.ui` |
| `stats/views.py` (matplotlib figures) | `src/pages/stats/chart.rs` (`StatsChart`), `src/stats/chart.rs` (scales), `src/stats/series.rs` (samples and gaps) |
| `stats_feature.py`, pyo3 `start_stat_stream`, `stats::read_reports` | `src/stats/service.rs` (`StatsService`) |
| `stats_reducer.py`, pyo3 `Rec.summary` | `src/store/stats.rs`, `src/stats/mod.rs` |
| `signal_flush_cache` | `pages::stats` (Flush) |
| `help_browser.py` (WebKit2 window), `on_helpMenu_activate` | `src/help/window.rs` (`HelpWindow`), `src/help/mod.rs` |
| (WebKit's HTML rendering) | `src/help/html.rs` (tokenizer), `src/help/document.rs` (text layout) |
| `help/unavailable.html` | `resources/help/unavailable.html` (embedded) |

## Inherited screens and controls

The following descriptions document the recovered implementation. Earlier timing
figures and tests are historical. Checkpoint 1A exercised Cache Stats and the
syslog identity view. Checkpoint 1B covered startup and shutdown for all routes.
Deployment and profiling remain separate checkpoints.

The main window uses menu sensitivity rules (root/PROF_UI_ENABLE/`/tmp/prof_ui_enable` for the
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

The session manager supports the legacy changeset array and autosave rotation.
Byte equivalence for Unicode, ordered version 2 trust edits, repeated paths and
explicit destinations must be established at 2A. Keep real sessions away from
this build.

The Deploy dialog offers a preview, optional archive and a 30-second countdown.
Keep the controls isolated until checkpoint 3A switches to the service-aware
backend transaction and tests Keep, timeout, close and Revert.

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

## Policy analysis at 1A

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

The identity panes still require the keys they group by. The imported count
includes observations missing those keys. Checkpoint 4A adds the separate All
Events view, raw-record search and login-ID filtering. The current UI shows
counts and sampled problems in the identity view. File metadata and account
details continue to use the recovered GTK4 controls.

## Cache Stats at 1A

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

**Deliberate difference.** The spec keeps the stream alive across navigation.
The Python UI at PR #1157 stops it after the last viewer closes. Returning to
Cache Stats here includes samples received while another page was visible.
The chart legend is placed above the plot to leave isolated points visible.

## Other inherited behavior

The profiler page contains a command form, log viewer and Stop and Analyze
actions. The old backend call sequence is incompatible with HEAD. Checkpoint
3B will adopt the backend-managed lifecycle before real runs are considered.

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

### Config and trust filter pages in the recovered GUI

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


## Known issues and next steps

- **2A and 2B** — Preserve ordered trust operations, source identity, complete
  diagnostics and original editor text. The backend now exposes
  `try_apply_trust_changes`, `DB::text()` and target-aware validation.
  Checkpoint 1A updated two stale test expectations in these areas.
- **3A and 3B** — Use `deploy_with_service` with explicit rollback. Let the
  profiler create its own log and manage cancellation, reload and restoration.
  Upstream now bounds FIFO writes and waits for daemon readiness.
- **4A and 4B** — Complete event and administration workflows, Help, icon and
  shortcut checks, file logging and translation extraction. Keep the existing
  Python catalogs unchanged.
- **5 and 6** — Measure scale and shutdown behavior. Package a separate Rust
  preview with independent ownership using current target-specific EPEL
  vendoring checks. Leave the existing default launcher intact.

## Development tests

The checkpoint bundle contains separate build scripts and an Xvfb harness
using synthetic files, a private display and a private D-Bus daemon without
systemd or service activation. The GUI runs in the matching read-only RPM root.
The recovered `devtools/fake-systemd` and `devtools/fake-fapolicyd` helpers are
for future disposable-guest integration tests. Never install them over live
system files. No service operation is needed to run the model tests.
