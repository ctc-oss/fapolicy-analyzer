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

//! Help > User Guide: a built-in viewer for the installed HTML user guide,
//! replacing `help_browser.py` (a WebKit2 window). WebKitGTK for GTK 4 is not in
//! EL9, so the guide is rendered into a text view instead; it only needs the HTML
//! that `help build` produces from the wiki (headings, paragraphs, lists, code,
//! links and images).

pub mod document;
pub mod html;
mod loader;
mod window;

use std::cell::RefCell;
use std::env;
use std::path::{Path, PathBuf};

use gtk::prelude::*;
use gtk::{gio, glib};

pub use window::HelpWindow;

/// The guide inside a help language directory.
const GUIDE: &str = "fapolicy-analyzer/User-Guide.html";
/// Development checkout (`help update` output), relative to the working directory.
const DEV_GUIDE: &str = "help/C/User-Guide.html";
/// Shown when no guide is installed (`help/unavailable.html`).
pub const UNAVAILABLE_HTML: &str = include_str!("../../resources/help/unavailable.html");

/// What the viewer shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    File(PathBuf),
    /// The built-in "documentation unavailable" page.
    Unavailable,
}

/// Help directories in lookup order: system, then per user (as the Python
/// `help:` scheme handler searched them).
fn help_roots(home: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/usr/share/help")];
    if let Some(home) = home {
        roots.push(home.join(".local/share/help"));
    }
    roots
}

/// Candidate guide files: each help root in each of the user's languages (the
/// `help build` output is per language; Python only looked at `C`), then the
/// development checkout.
fn candidates(languages: &[String], roots: &[PathBuf], cwd: &Path) -> Vec<PathBuf> {
    let mut languages: Vec<&str> = languages
        .iter()
        .map(String::as_str)
        .filter(|lang| !lang.is_empty() && !matches!(*lang, "." | "..") && !lang.contains('/'))
        .collect();
    if !languages.contains(&"C") {
        languages.push("C");
    }
    let mut paths: Vec<PathBuf> = languages
        .iter()
        .flat_map(|lang| roots.iter().map(move |root| root.join(lang).join(GUIDE)))
        .collect();
    paths.push(cwd.join(DEV_GUIDE));
    paths
}

/// The guide to open (`on_helpMenu_activate`).
pub fn user_guide() -> Source {
    let languages: Vec<String> = glib::language_names()
        .iter()
        .map(|l| l.to_string())
        .collect();
    let home = env::var_os("HOME").map(PathBuf::from);
    let cwd = env::current_dir().unwrap_or_default();
    candidates(&languages, &help_roots(home.as_deref()), &cwd)
        .into_iter()
        .find(|p| p.is_file())
        .map_or(Source::Unavailable, Source::File)
}

thread_local! {
    /// The open viewer; Help reuses it like the Python main window did.
    static VIEWER: RefCell<glib::WeakRef<HelpWindow>> = RefCell::default();
}

/// Show the user guide, reusing an open viewer. It closes with `parent`.
pub fn show_user_guide(parent: &impl IsA<gtk::Window>) {
    if let Some(viewer) = VIEWER.with(|v| v.borrow().upgrade()) {
        viewer.present();
        return;
    }
    let viewer = HelpWindow::new();
    viewer.set_transient_for(Some(parent));
    viewer.set_destroy_with_parent(true);
    VIEWER.with(|v| v.replace(viewer.downgrade()));
    viewer.present();
    let weak = viewer.downgrade();
    glib::spawn_future_local(async move {
        let source = gio::spawn_blocking(user_guide)
            .await
            .unwrap_or(Source::Unavailable);
        if let Some(viewer) = weak.upgrade() {
            viewer.open(source, None);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_order() {
        let roots = help_roots(Some(Path::new("/home/u")));
        let paths = candidates(&["es_ES".into(), "es".into()], &roots, Path::new("/src"));
        let shown: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        assert_eq!(
            shown,
            vec![
                "/usr/share/help/es_ES/fapolicy-analyzer/User-Guide.html",
                "/home/u/.local/share/help/es_ES/fapolicy-analyzer/User-Guide.html",
                "/usr/share/help/es/fapolicy-analyzer/User-Guide.html",
                "/home/u/.local/share/help/es/fapolicy-analyzer/User-Guide.html",
                "/usr/share/help/C/fapolicy-analyzer/User-Guide.html",
                "/home/u/.local/share/help/C/fapolicy-analyzer/User-Guide.html",
                "/src/help/C/User-Guide.html",
            ]
        );
    }

    #[test]
    fn language_names_are_single_directory_names() {
        let roots = help_roots(None);
        let names = [
            "..".into(),
            "/outside".into(),
            "es/other".into(),
            "es".into(),
        ];
        assert_eq!(
            candidates(&names, &roots, Path::new("/src")),
            candidates(&["es".into()], &roots, Path::new("/src"))
        );
    }

    #[test]
    fn unavailable_page_parses() {
        let doc = document::parse(UNAVAILABLE_HTML);
        assert_eq!(
            doc.title.as_deref(),
            Some("Local Documentation Unavailable")
        );
        assert!(doc.plain_text().starts_with("Oops!"));
        assert!(doc.plain_text().ends_with(
            "documentation at https://github.com/ctc-oss/fapolicy-analyzer/wiki/User-Guide"
        ));
        assert_eq!(
            doc.links,
            vec!["https://github.com/ctc-oss/fapolicy-analyzer/wiki/User-Guide".to_string()]
        );
    }
}
