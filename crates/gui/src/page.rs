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

//! Main content pages and the router that builds them.
//!
//! Replaces `router()` / `UIPage` in the Python UI. Each page is a GTK widget plus
//! the toolbar actions it contributes. Pages talk back to the main window through
//! [`PageContext`] instead of the Python event hooks (`refresh_toolbar`,
//! `analyze_button_pushed`, `rule_view_activate`).

use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::str::FromStr;

use crate::daemon::Daemon;
use crate::pages;
use crate::profiler::ProfilerService;
use crate::stats::StatsService;
use crate::store::Store;
use crate::textdoc::TextDoc;
use crate::toolbar::ActionGroups;
use crate::trust::TrustChecker;

/// Pages selectable from the menus or as `[ui] initial_view`.
/// String values match `PAGE_SELECTION` in `fapolicy_analyzer/ui/types.py`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageSelection {
    TrustDatabaseAdmin,
    RulesAdmin,
    AnalyzeAudit,
    AnalyzeFromDebug,
    AnalyzeSyslog,
    Profiler,
    Config,
    TrustFilter,
    StatsView,
}

impl PageSelection {
    pub const ALL: [PageSelection; 9] = [
        PageSelection::TrustDatabaseAdmin,
        PageSelection::RulesAdmin,
        PageSelection::AnalyzeAudit,
        PageSelection::AnalyzeFromDebug,
        PageSelection::AnalyzeSyslog,
        PageSelection::Profiler,
        PageSelection::Config,
        PageSelection::TrustFilter,
        PageSelection::StatsView,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PageSelection::TrustDatabaseAdmin => "trust",
            PageSelection::RulesAdmin => "rules",
            PageSelection::AnalyzeAudit => "audit",
            PageSelection::AnalyzeFromDebug => "debug log",
            PageSelection::AnalyzeSyslog => "syslog",
            PageSelection::Profiler => "profiler",
            PageSelection::Config => "config",
            PageSelection::TrustFilter => "trust filter",
            PageSelection::StatsView => "stats view",
        }
    }
}

impl fmt::Display for PageSelection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownPage(pub String);

impl fmt::Display for UnknownPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown page '{}'", self.0)
    }
}

impl std::error::Error for UnknownPage {}

impl FromStr for PageSelection {
    type Err = UnknownPage;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        PageSelection::ALL
            .into_iter()
            .find(|p| p.as_str() == s)
            .ok_or_else(|| UnknownPage(s.to_string()))
    }
}

/// Source of events for the policy analysis page (`LogType` in types.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogSource {
    Syslog,
    Audit,
    /// A fapolicyd debug log file. `from_profiler` is set when the profiler page
    /// hands its output over (the Python code passed `False` as the log type there).
    DebugLog {
        path: PathBuf,
        from_profiler: bool,
    },
}

/// A fully specified navigation request: a page plus the data it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageRequest {
    TrustDatabaseAdmin,
    RulesAdmin { highlight_rule: Option<usize> },
    PolicyAnalysis(LogSource),
    Profiler,
    Config,
    TrustFilter,
    StatsView,
}

/// Which kind of unsaved edit a page is holding; selects the warning text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedChanges {
    Rules,
    Config,
    Filter,
}

/// A main content page.
pub trait Page {
    /// Root widget packed into the main window's content area.
    fn widget(&self) -> gtk::Widget;

    /// Toolbar actions this page contributes, merged after the window's own.
    fn actions(&self) -> ActionGroups {
        ActionGroups::default()
    }

    /// Unsaved edits that would be lost by navigating away (`_unsaved_changes`).
    fn unsaved_changes(&self) -> Option<UnsavedChanges> {
        None
    }
}

/// Callbacks from a page into the main window.
pub trait Navigator {
    /// Replace the current page (e.g. rule view activation, profiler -> analyzer).
    fn navigate(&self, request: PageRequest);
    /// Re-evaluate toolbar button sensitivity.
    fn refresh_toolbar(&self);
}

/// Everything a page needs from the application. Cheap to clone.
#[derive(Clone)]
pub struct PageContext {
    pub store: Store,
    pub daemon: Daemon,
    pub trust: TrustChecker,
    pub profiler: ProfilerService,
    pub stats: StatsService,
    pub navigator: Rc<dyn Navigator>,
}

/// Build the page for a request. Replaces `router()` in main_window.py.
pub fn route(request: PageRequest, ctx: &PageContext) -> Box<dyn Page> {
    // Unported arms name the Python class they are waiting for.
    match request {
        PageRequest::TrustDatabaseAdmin => Box::new(pages::trust::DatabaseAdminPage::new(ctx)),
        PageRequest::RulesAdmin { highlight_rule } => {
            Box::new(pages::rules::RulesPage::new(ctx, highlight_rule))
        }
        PageRequest::PolicyAnalysis(source) => {
            Box::new(pages::analysis::AnalysisPage::new(ctx, source))
        }
        PageRequest::Profiler => Box::new(pages::profiler::ProfilerPage::new(ctx)),
        PageRequest::Config => Box::new(pages::text::TextPage::new(ctx, TextDoc::Config)),
        PageRequest::TrustFilter => Box::new(pages::text::TextPage::new(ctx, TextDoc::Filter)),
        PageRequest::StatsView => Box::new(pages::stats::StatsPage::new(ctx)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_round_trips() {
        for page in PageSelection::ALL {
            assert_eq!(page.as_str().parse::<PageSelection>(), Ok(page));
        }
    }

    #[test]
    fn python_values_parse() {
        assert_eq!("debug log".parse(), Ok(PageSelection::AnalyzeFromDebug));
        assert_eq!("trust filter".parse(), Ok(PageSelection::TrustFilter));
        assert!("Rules".parse::<PageSelection>().is_err());
    }
}
