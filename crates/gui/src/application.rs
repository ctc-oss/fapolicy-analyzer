// Copyright Concurrent Technologies Corporation 2026
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Application startup: splash screen, initial system load, then the main window.
//! Replaces `__main__.py` and `splash_screen.py`.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gio, glib};
use thiserror::Error;

use crate::cli::Options;
use crate::config::UiConfig;
use crate::daemon::Daemon;
use crate::profiler::ProfilerService;
use crate::session::{SessionConfig, SessionManager};
use crate::stats::StatsService;
use crate::store::{Action, Store, SystemState};
use crate::trust::TrustChecker;
use crate::window::{MainWindow, WindowContext, ACCELS};
use crate::{dialogs, i18n, privilege, APP_ID};

const STYLESHEETS: [&str; 4] = [
    include_str!("../resources/css/analyzer.css"),
    include_str!("../resources/css/notification.css"),
    include_str!("../resources/css/trust.css"),
    include_str!("../resources/css/rules.css"),
];

#[derive(Debug, Error)]
enum LoadError {
    #[error("failed to load configuration: {0}")]
    Config(fapolicy_app::error::Error),
    #[error("failed to load system state: {0}")]
    System(fapolicy_app::error::Error),
}

struct Loaded {
    system: SystemState,
    ui_config: UiConfig,
}

/// Run the GUI until the main window closes.
pub fn run(options: Options) -> glib::ExitCode {
    i18n::init();
    // A stale forwarded DISPLAY is indistinguishable from a live session
    // until GTK attempts the connection. Never touch logs or drafts first.
    if gtk::init().is_err() {
        eprintln!("{}", i18n::tr("fapolicy-analyzer: Cannot open a graphical display. Check your desktop session or reconnect with X11 forwarding (ssh -X)."));
        return glib::ExitCode::FAILURE;
    }
    crate::logging::init(&options);
    if options.verbose > 0 {
        eprintln!("Verbosity enabled");
    }
    println!("fapolicy-analyzer v{}", env!("CARGO_PKG_VERSION"));

    // NON_UNIQUE: the GUI usually runs as root via pkexec/sudo, where there is no
    // session bus to register a unique instance on.
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();

    let load_failed = Rc::new(Cell::new(false));

    app.connect_startup(|app| {
        load_css();
        for (action, accels) in ACCELS {
            app.set_accels_for_action(action, accels);
        }
    });

    let options = Rc::new(options);
    let failed = Rc::clone(&load_failed);
    app.connect_activate(move |app| activate(app, Rc::clone(&options), Rc::clone(&failed)));

    // Our flags were parsed by clap; don't let GApplication see them.
    let code = app.run_with_args::<&str>(&[]);
    if load_failed.get() {
        glib::ExitCode::FAILURE
    } else {
        code
    }
}

fn load_css() {
    let Some(display) = gtk::gdk::Display::default() else {
        log::warn!("no display; skipping stylesheet");
        return;
    };
    for css in STYLESHEETS {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(css);
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

fn activate(app: &gtk::Application, options: Rc<Options>, load_failed: Rc<Cell<bool>>) {
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }

    let splash = splash_window(app);
    splash.present();

    let app = app.clone();
    glib::spawn_future_local(async move {
        // Keep the application alive while no window is open (failure dialog).
        let _hold = app.hold();

        let loaded = gio::spawn_blocking(load).await;
        splash.close();

        match loaded {
            Ok(Ok(loaded)) => {
                let window = main_window(&app, &options, loaded);
                window.present();
                window.start().await;
            }
            Ok(Err(e)) => {
                log::error!("{e}");
                fail(&app, &load_failed).await;
            }
            Err(_) => {
                log::error!("system load panicked");
                fail(&app, &load_failed).await;
            }
        }
    });
}

/// Load config and system state off the main thread.
fn load() -> Result<Loaded, LoadError> {
    let config = fapolicy_app::cfg::All::load().map_err(LoadError::Config)?;
    let system = SystemState::load(&config).map_err(LoadError::System)?;
    let ui_config = UiConfig::load().unwrap_or_else(|e| {
        log::warn!("using default UI settings: {e}");
        UiConfig::default()
    });
    Ok(Loaded { system, ui_config })
}

fn main_window(app: &gtk::Application, options: &Options, loaded: Loaded) -> MainWindow {
    let store = Store::new();
    store.dispatch(Action::SystemLoaded(loaded.system.into()));
    let trust = TrustChecker::new(&store);
    let stop_trust = trust.clone();
    app.connect_shutdown(move |_| stop_trust.shutdown());
    let daemon = Daemon::new(privilege::is_root());
    let profiler = ProfilerService::new(&store, &daemon);
    // A running profiling session puts fapolicyd back before the app exits.
    let stop_profiler = profiler.clone();
    app.connect_shutdown(move |_| stop_profiler.shutdown());
    let stats = StatsService::new(&store, crate::stats::STATE_FILE);
    let stop_stats = stats.clone();
    app.connect_shutdown(move |_| stop_stats.shutdown());

    let session = SessionManager::new(SessionConfig::from_options(options));
    session.watch(&store);
    // A normal exit removes autosave files; they only survive a crash.
    let cleanup = session.clone();
    app.connect_shutdown(move |_| cleanup.cleanup());

    MainWindow::new(
        app,
        WindowContext {
            store,
            daemon,
            trust,
            profiler,
            stats,
            session,
            ui_config: loaded.ui_config,
        },
    )
}

async fn fail(app: &gtk::Application, load_failed: &Cell<bool>) {
    dialogs::trust_db_read_failure(None).await;
    load_failed.set(true);
    app.quit();
}

/// "Initializing File Access Policy Analyzer..." with a pulsing progress bar
/// (splash_screen.glade).
fn splash_window(app: &gtk::Application) -> gtk::Window {
    let label = gtk::Label::new(Some(&i18n::tr(
        "Initializing File Access Policy Analyzer...",
    )));
    let progress = gtk::ProgressBar::new();
    progress.pulse();

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build();
    content.append(&label);
    content.append(&progress);

    let window = gtk::Window::builder()
        .application(app)
        .title(i18n::tr("File Access Policy Analyzer"))
        .resizable(false)
        .child(&content)
        .build();

    let progress = progress.downgrade();
    glib::timeout_add_local(Duration::from_millis(100), move || {
        match progress.upgrade() {
            Some(progress) => {
                progress.pulse();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        }
    });

    window
}
