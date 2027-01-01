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

//! Cell markup, colors and tooltips of the subject and object lists
//! (`subject_list.py` `_trust_markup`, `__markup`, `__colors`; `object_list.py`).

use super::{Access, FileTrust, ObjectRow, SubjectRow, TrustSource};
use crate::i18n::tr;
use crate::trust::TrustStatus;

/// `Colors.RED` / `Colors.GREEN` in configs.py
const RED: &str = "#9B2637";
const GREEN: &str = "#10613D";

/// Row color classes, shared with the trust lists (resources/css/trust.css).
pub const ALLOWED_CLASS: &str = "trust-trusted";
pub const PARTIAL_CLASS: &str = "trust-unknown";
pub const DENIED_CLASS: &str = "trust-discrepancy";

/// "ST / AT / U" with the file's source highlighted, and its tooltip.
pub fn trust_markup(trust: FileTrust) -> (String, String) {
    let trusted = trust.status == TrustStatus::Trusted && trust.source != TrustSource::Unknown;
    let tag = |source: TrustSource, label: &str| -> (String, Option<String>) {
        if trust.source != source {
            return (label.to_string(), None);
        }
        match (source, trusted) {
            (TrustSource::Unknown, _) => (
                format!(r#"<span color="{GREEN}"><u><b>{label}</b></u></span>"#),
                Some(tr("File trust is unknown")),
            ),
            (TrustSource::System, true) => (
                format!(r#"<span color="{GREEN}"><u><b>{label}</b></u></span>"#),
                Some(tr("File is trusted in the System Trust Database")),
            ),
            (TrustSource::Ancillary, true) => (
                format!(r#"<span color="{GREEN}"><u><b>{label}</b></u></span>"#),
                Some(tr("File is trusted in the Ancillary Trust Database")),
            ),
            (TrustSource::System, false) => (
                format!(r#"<span color="{RED}"><b>{label}</b></span>"#),
                Some(tr("File is untrusted in the System Trust Database")),
            ),
            (TrustSource::Ancillary, false) => (
                format!(r#"<span color="{RED}"><b>{label}</b></span>"#),
                Some(tr("File is untrusted in the Ancillary Trust Database")),
            ),
        }
    };
    let parts = [
        tag(TrustSource::System, "ST"),
        tag(TrustSource::Ancillary, "AT"),
        tag(TrustSource::Unknown, "U"),
    ];
    let markup = parts
        .iter()
        .map(|(m, _)| m.as_str())
        .collect::<Vec<_>>()
        .join(" / ");
    let tooltip = parts
        .into_iter()
        .filter_map(|(_, t)| t)
        .collect::<Vec<_>>()
        .join("\n");
    (markup, tooltip)
}

/// "A / P / D" (subjects) or "A / D" (objects) with `access` underlined.
pub fn access_markup(access: Access, options: &[Access]) -> String {
    match access {
        Access::Fallback => return gtk::glib::markup_escape_text(&tr("Fallback")).to_string(),
        Access::Unknown => return "?".to_string(),
        _ => {}
    }
    options
        .iter()
        .map(|option| {
            let letter = option.letter();
            if *option == access {
                format!("<u><b>{letter}</b></u>")
            } else {
                letter.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

fn access_tooltip(access: Access) -> String {
    tr(match access {
        Access::Allowed => "File access fully allowed",
        Access::Partial => "File access partially allowed",
        Access::Denied => "File access denied",
        Access::Unknown | Access::Fallback => "No allow or deny decision recorded",
    })
}

/// Everything a subject or object row draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowLook {
    pub trust: String,
    pub access: String,
    pub css_class: &'static str,
    pub tooltip: String,
}

pub fn subject_look(row: &SubjectRow) -> RowLook {
    let (trust, trust_tooltip) = trust_markup(row.trust);
    RowLook {
        trust,
        access: access_markup(
            row.access,
            &[Access::Allowed, Access::Partial, Access::Denied],
        ),
        css_class: match row.access {
            Access::Allowed => ALLOWED_CLASS,
            Access::Partial => PARTIAL_CLASS,
            Access::Denied => DENIED_CLASS,
            Access::Fallback | Access::Unknown => "trust-plain",
        },
        tooltip: format!("{trust_tooltip}\n{}", access_tooltip(row.access)),
    }
}

pub fn object_look(row: &ObjectRow) -> RowLook {
    let (trust, trust_tooltip) = trust_markup(row.trust);
    let css_class = if matches!(row.access, Access::Fallback | Access::Unknown) {
        "trust-plain"
    } else if row.access != Access::Allowed {
        DENIED_CLASS
    } else if row.trust.is_trusted() {
        ALLOWED_CLASS
    } else {
        PARTIAL_CLASS
    };
    RowLook {
        trust,
        access: access_markup(row.access, &[Access::Allowed, Access::Denied]),
        css_class,
        tooltip: format!("{trust_tooltip}\n{}", access_tooltip(row.access)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trust(source: TrustSource, status: TrustStatus) -> FileTrust {
        FileTrust { source, status }
    }

    #[test]
    fn trust_markup_matches_python() {
        let (m, t) = trust_markup(trust(TrustSource::System, TrustStatus::Trusted));
        assert_eq!(
            m,
            r##"<span color="#10613D"><u><b>ST</b></u></span> / AT / U"##
        );
        assert_eq!(t, "File is trusted in the System Trust Database");

        let (m, t) = trust_markup(trust(TrustSource::Ancillary, TrustStatus::Discrepancy));
        assert_eq!(m, r##"ST / <span color="#9B2637"><b>AT</b></span> / U"##);
        assert_eq!(t, "File is untrusted in the Ancillary Trust Database");

        let (m, t) = trust_markup(FileTrust::UNKNOWN);
        assert_eq!(
            m,
            r##"ST / AT / <span color="#10613D"><u><b>U</b></u></span>"##
        );
        assert_eq!(t, "File trust is unknown");
    }

    #[test]
    fn access_and_colors() {
        assert_eq!(
            access_markup(
                Access::Partial,
                &[Access::Allowed, Access::Partial, Access::Denied]
            ),
            "A / <u><b>P</b></u> / D"
        );
        let object = |access, trust| ObjectRow {
            file: "/x".into(),
            observation: 0,
            trust,
            access,
            perm: "open".into(),
            rule_id: Some(1),
            link: None,
        };
        let trusted = FileTrust {
            source: TrustSource::Ancillary,
            status: TrustStatus::Trusted,
        };
        assert_eq!(
            object_look(&object(Access::Allowed, trusted)).css_class,
            ALLOWED_CLASS
        );
        assert_eq!(
            object_look(&object(Access::Allowed, FileTrust::UNKNOWN)).css_class,
            PARTIAL_CLASS
        );
        let fallback = object_look(&object(Access::Fallback, trusted));
        assert_eq!(fallback.access, "Fallback");
        assert_eq!(fallback.css_class, "trust-plain");
        assert_eq!(object_look(&object(Access::Unknown, trusted)).access, "?");
        let denied = object_look(&object(Access::Denied, trusted));
        assert_eq!(denied.css_class, DENIED_CLASS);
        assert_eq!(denied.access, "A / <u><b>D</b></u>");
        assert_eq!(
            denied.tooltip,
            "File is trusted in the Ancillary Trust Database\nFile access denied"
        );
    }
}
