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

//! GTK4 user interface for the fapolicy-analyzer.
//!
//! This crate replaces the PyGObject UI in `fapolicy_analyzer/ui`; every screen is
//! ported. PORTING.md maps the Python modules to their replacements and lists the
//! deliberate differences.

#![forbid(unsafe_code)]

pub mod analysis;
pub mod application;
pub mod build_info;
pub mod cli;
pub mod config;
pub mod daemon;
pub mod deploy;
pub mod dialogs;
pub mod help;
pub mod i18n;
mod logging;
pub mod notification;
pub mod operations;
pub mod page;
pub mod pages;
pub mod privilege;
pub mod profiler;
pub mod rules;
pub mod session;
pub mod stats;
pub mod store;
pub mod strings;
pub mod textdoc;
pub mod toolbar;
pub mod trust;
pub mod widget;
pub mod window;

/// Reverse-DNS application id. Underscores rather than hyphens, per the GApplication rules.
pub const APP_ID: &str = "io.github.ctc_oss.FapolicyAnalyzer";

/// Whether this build includes audit log analysis (`audit` feature).
pub const AUDIT_AVAILABLE: bool = cfg!(feature = "audit");

/// Whether this build includes the fapolicyd cache stats view (`stats` feature).
pub const STATS_AVAILABLE: bool = cfg!(feature = "stats");

pub use application::run;
