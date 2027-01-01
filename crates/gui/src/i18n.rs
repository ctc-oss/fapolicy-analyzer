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

//! gettext setup using the same `fapolicy-analyzer` domain as the Python UI.
//!
//! `.ui` templates declare `domain="fapolicy-analyzer"` so GtkBuilder translates
//! their `translatable="yes"` strings through the same catalog.

use gettextrs::{bind_textdomain_codeset, bindtextdomain, setlocale, textdomain, LocaleCategory};

pub const DOMAIN: &str = "fapolicy-analyzer";

/// Install location of the compiled catalogs; packaging may override at build time.
const LOCALE_DIR: &str = match option_env!("FAPOLICY_LOCALEDIR") {
    Some(dir) => dir,
    None => "/usr/share/locale",
};

/// Initialize the process locale and text domain. Failures are logged, not fatal:
/// the UI falls back to the untranslated (English) strings.
pub fn init() {
    setlocale(LocaleCategory::LcAll, "");
    let result = bindtextdomain(DOMAIN, LOCALE_DIR)
        .and_then(|_| bind_textdomain_codeset(DOMAIN, "UTF-8"))
        .and_then(|_| textdomain(DOMAIN));
    if let Err(e) = result {
        log::warn!("translations unavailable: {e}");
    }
}

/// Translate a message id.
pub fn tr(msgid: &str) -> String {
    gettextrs::gettext(msgid)
}
