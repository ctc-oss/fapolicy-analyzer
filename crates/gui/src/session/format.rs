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

//! Session file format, compatible with files written by the Python UI
//! (`changeset_wrapper.py` + `session_manager.save_edit_session`):
//!
//! ```json
//! [
//!     {
//!         "data": "{\"/usr/bin/env\":\"Add\"}",
//!         "type": "trust"
//!     },
//!     {
//!         "data": "[10-test.rules]\nallow perm=open all : all",
//!         "type": "rules"
//!     }
//! ]
//! ```
//!
//! `trust` data is compact JSON within a string, or a plain object on input.
//! Python keeps a legacy path map for unique undirected edits. Repeated paths
//! and explicit destinations require the ordered version 2 representation.
//! `rules`, `config` and `filter` data are the full edited text.

use std::collections::BTreeMap;
use std::fmt::Write;

use fapolicy_daemon::conf::ops::Changeset as DaemonConfigChanges;
use fapolicy_rules::ops::Changeset as RuleChanges;
use fapolicy_trust::filter::ops::Changeset as TrustFilterChanges;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::store::{Changeset, TrustActionKind, TrustChanges, TrustEdit};

#[derive(Debug, Error)]
pub enum FormatError {
    #[error("not a session file: {0}")]
    Json(#[from] serde_json::Error),
    #[error("changeset {index}: unknown type '{kind}'")]
    UnknownType { index: usize, kind: String },
    #[error("changeset {index}: {kind} data is not {expected}")]
    WrongData {
        index: usize,
        kind: &'static str,
        expected: &'static str,
    },
    #[error("changeset {index}: invalid {kind}: {message}")]
    Invalid {
        index: usize,
        kind: &'static str,
        message: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    // field order gives sorted keys, matching json.dump(sort_keys=True)
    data: Value,
    #[serde(rename = "type")]
    kind: String,
}

/// Serialize changesets, formatted like Python's `json.dump(sort_keys=True, indent=4)`.
pub fn to_json(changesets: &[Changeset]) -> String {
    let records: Vec<Record> = changesets.iter().map(record).collect();
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    records
        .serialize(&mut serializer)
        .expect("serializing strings to memory cannot fail");
    ensure_ascii(String::from_utf8(out).expect("serde_json writes UTF-8"))
}

/// Python's ensure_ascii=True also escapes DEL and uses two UTF-16 escapes
/// outside the BMP. Apply this once per JSON layer, before quoting trust data.
fn ensure_ascii(json: String) -> String {
    if json.as_bytes().iter().all(|&b| b < 0x7f) {
        return json;
    }
    let mut output = String::with_capacity(json.len());
    for unit in json.encode_utf16() {
        if unit < 0x7f {
            output.push(unit as u8 as char);
        } else {
            write!(output, "\\u{unit:04x}").expect("writing to String cannot fail");
        }
    }
    output
}

fn trust_text(cs: &TrustChanges) -> String {
    let action = |edit: &TrustEdit| match edit.action {
        TrustActionKind::Add => "Add",
        TrustActionKind::Del => "Del",
    };
    let mut map = BTreeMap::new();
    let ordered = cs
        .edits()
        .iter()
        .any(|edit| edit.destination.is_some() || map.insert(&edit.path, action(edit)).is_some());
    let json = if ordered {
        #[derive(Serialize)]
        struct Ordered<'a> {
            edits: Vec<(&'a str, &'static str, Option<&'a str>)>,
            version: u8,
        }
        let edits = cs
            .edits()
            .iter()
            .map(|e| (e.path.as_str(), action(e), e.destination.as_deref()))
            .collect();
        serde_json::to_string(&Ordered { edits, version: 2 })
    } else {
        serde_json::to_string(&map)
    };
    ensure_ascii(json.expect("trust edits contain only JSON strings, null and numbers"))
}

fn record(changeset: &Changeset) -> Record {
    let (kind, data) = match changeset {
        Changeset::Trust(cs) => ("trust", trust_text(cs)),
        Changeset::Rules(cs) => ("rules", cs.src().cloned().unwrap_or_default()),
        Changeset::DaemonConfig(cs) => ("config", cs.src().cloned().unwrap_or_default()),
        Changeset::TrustFilter(cs) => ("filter", cs.src().cloned().unwrap_or_default()),
    };
    Record {
        data: Value::String(data),
        kind: kind.to_string(),
    }
}

/// Parse a session file. Fails on the first invalid changeset, as `Changeset.load` did.
pub fn from_json(text: &str) -> Result<Vec<Changeset>, FormatError> {
    // Python wrote `null` for an empty session in some versions (`json.load(fp) or []`)
    let records: Option<Vec<Record>> = serde_json::from_str(text)?;
    records
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(index, record)| changeset(index, record))
        .collect()
}

fn changeset(index: usize, record: Record) -> Result<Changeset, FormatError> {
    let text = |kind: &'static str| match &record.data {
        // GTK text cannot represent an embedded NUL. Reject the whole
        // session before applying any record, as the file readers do.
        Value::String(s) if s.contains('\0') => Err(FormatError::Invalid {
            index,
            kind,
            message: "editor text contains a NUL character".into(),
        }),
        Value::String(s) => Ok(s.as_str()),
        _ => Err(FormatError::WrongData {
            index,
            kind,
            expected: "text",
        }),
    };
    let invalid = |kind: &'static str, e: &dyn std::fmt::Debug| FormatError::Invalid {
        index,
        kind,
        message: format!("{e:?}"),
    };

    match record.kind.as_str() {
        "trust" => trust(index, &record.data).map(Changeset::Trust),
        "rules" => {
            let mut cs = RuleChanges::default();
            cs.set(text("rules")?).map_err(|e| invalid("rules", &e))?;
            Ok(Changeset::Rules(cs))
        }
        "config" => {
            let mut cs = DaemonConfigChanges::default();
            cs.set(text("config")?).map_err(|e| invalid("config", &e))?;
            Ok(Changeset::DaemonConfig(cs))
        }
        "filter" => {
            let mut cs = TrustFilterChanges::default();
            cs.set(text("filter")?).map_err(|e| invalid("filter", &e))?;
            Ok(Changeset::TrustFilter(cs))
        }
        other => Err(FormatError::UnknownType {
            index,
            kind: other.to_string(),
        }),
    }
}

fn trust(index: usize, data: &Value) -> Result<TrustChanges, FormatError> {
    let wrong = || FormatError::WrongData {
        index,
        kind: "trust",
        expected: "a path to action map or version 2 edits",
    };
    let decoded;
    let data = if let Value::String(raw) = data {
        decoded = serde_json::from_str::<Value>(raw).map_err(|_| wrong())?;
        &decoded
    } else {
        data
    };
    let map = data.as_object().ok_or_else(wrong)?;
    let mut edits = Vec::new();
    let mut push = |path: &str, action: &str, destination: Option<&str>| {
        let action = match action {
            "Add" => TrustActionKind::Add,
            "Del" => TrustActionKind::Del,
            unknown => {
                return Err(FormatError::Invalid {
                    index,
                    kind: "trust",
                    message: format!("unsupported trust action '{unknown}'"),
                })
            }
        };
        edits.push(TrustEdit {
            path: path.to_owned(),
            action,
            destination: destination.map(str::to_owned),
        });
        Ok(())
    };
    if let Some(version) = map.get("version") {
        if version.as_u64() != Some(2) {
            return Err(wrong());
        }
        let entries = map
            .get("edits")
            .and_then(Value::as_array)
            .ok_or_else(wrong)?;
        for edit in entries {
            let [Value::String(path), Value::String(action), destination] =
                edit.as_array().ok_or_else(wrong)?.as_slice()
            else {
                return Err(wrong());
            };
            let destination = match destination {
                Value::Null => None,
                Value::String(name) => Some(name.as_str()),
                _ => return Err(wrong()),
            };
            push(path, action, destination)?;
        }
    } else {
        for (path, action) in map {
            push(path, action.as_str().ok_or_else(wrong)?, None)?;
        }
    }
    Ok(TrustChanges::from_edits(edits))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written by the Python UI (json.dump(..., sort_keys=True, indent=4)).
    const PYTHON_SESSION: &str = r#"[
    {
        "data": "{\"/home/dev/build/myapp\":\"Del\",\"/usr/bin/env\":\"Add\"}",
        "type": "trust"
    },
    {
        "data": "[10-test.rules]\nallow perm=open all : all",
        "type": "rules"
    }
]"#;

    fn edits(cs: &Changeset) -> &[TrustEdit] {
        match cs {
            Changeset::Trust(t) => t.edits(),
            other => panic!("expected trust changeset, got {other:?}"),
        }
    }

    #[test]
    fn rejects_hidden_editor_suffixes_before_session_replay() {
        for doc in ["rules", "config", "filter"] {
            let records = serde_json::json!([
                {"type": "config", "data": "permissive = 1\n"},
                {"type": doc, "data": "# visible\0hidden"},
            ]);
            assert!(matches!(
                from_json(&records.to_string()),
                Err(FormatError::Invalid { index: 1, kind, .. }) if kind == doc
            ));
        }
    }

    #[test]
    fn reads_python_session() {
        let changesets = from_json(PYTHON_SESSION).expect("parse");
        assert_eq!(changesets.len(), 2);
        let actions = edits(&changesets[0]);
        assert_eq!(actions[0].path, "/home/dev/build/myapp");
        assert!(matches!(actions[0].action, TrustActionKind::Del));
        assert_eq!(actions[1].path, "/usr/bin/env");
        assert!(matches!(actions[1].action, TrustActionKind::Add));
        assert!(matches!(&changesets[1], Changeset::Rules(r)
            if r.src().map(String::as_str) == Some("[10-test.rules]\nallow perm=open all : all")));
    }

    #[test]
    fn writes_byte_identical_to_python() {
        let changesets = from_json(PYTHON_SESSION).expect("parse");
        assert_eq!(to_json(&changesets), PYTHON_SESSION);
    }

    #[test]
    fn round_trips_every_type() {
        let mut config = DaemonConfigChanges::default();
        config.set("permissive=1").expect("config");
        let mut filter = TrustFilterChanges::default();
        filter.set("+ /").expect("filter");
        let mut trust = TrustChanges::new();
        trust.add("/usr/bin/ls");

        let original = vec![
            Changeset::Trust(trust),
            Changeset::DaemonConfig(config),
            Changeset::TrustFilter(filter),
        ];
        let parsed = from_json(&to_json(&original)).expect("round trip");
        assert_eq!(to_json(&parsed), to_json(&original));
        assert!(matches!(parsed[1], Changeset::DaemonConfig(_)));
        assert!(matches!(parsed[2], Changeset::TrustFilter(_)));
    }

    #[test]
    fn accepts_trust_data_as_object_and_null_session() {
        let parsed = from_json(r#"[{"type": "trust", "data": {"/a": "Add"}}]"#).expect("parse");
        let edit = &edits(&parsed[0])[0];
        assert_eq!(edit.path, "/a");
        assert!(matches!(edit.action, TrustActionKind::Add));
        assert!(from_json("null").expect("null").is_empty());
        assert!(from_json("[]").expect("empty").is_empty());
    }

    #[test]
    fn rejects_bad_records() {
        assert!(matches!(
            from_json(r#"[{"type": "bogus", "data": ""}]"#),
            Err(FormatError::UnknownType { index: 0, .. })
        ));
        assert!(matches!(
            from_json(r#"[{"data": "x"}]"#),
            Err(FormatError::Json(_))
        ));
        assert!(matches!(
            from_json(r#"[{"type": "trust", "data": 5}]"#),
            Err(FormatError::WrongData { .. })
        ));
        assert!(matches!(
            from_json(r#"[{"type": "rules", "data": ""}]"#),
            Err(FormatError::Invalid { kind: "rules", .. })
        ));
        assert!(from_json("{not json").is_err());
    }

    #[test]
    fn all_four_types_match_upstream_python_bytes_in_both_directions() {
        let fixture = include_str!("fixtures/python-all.json");
        let parsed = from_json(fixture).expect("read Python session");
        assert_eq!(parsed.len(), 5);
        let ordered = edits(&parsed[1]);
        assert_eq!(ordered.len(), 4);
        assert!(matches!(ordered[0].action, TrustActionKind::Del));
        assert!(matches!(ordered[1].action, TrustActionKind::Add));
        assert_eq!(ordered[0].path, "/a/💾");
        assert_eq!(ordered[1].path, ordered[0].path);
        assert_eq!(ordered[0].destination.as_deref(), Some(""));
        assert_eq!(ordered[1].destination.as_deref(), Some("équipe.trust"));
        assert_eq!(ordered[2].destination, None);
        assert_eq!(ordered[3].destination.as_deref(), Some("source.trust"));
        assert_eq!(to_json(&parsed), fixture);

        // Start with a fresh Rust draft as well, including unsorted legacy paths.
        let mut legacy = TrustChanges::new();
        legacy.add("/usr/bin/😺");
        legacy.del("/a b/é \"Δ\"\\name\u{7f}");
        let mut moved = TrustChanges::new();
        moved.del_from("/a/💾", "");
        moved.add_to("/a/💾", "équipe.trust");
        moved.add("/auto");
        moved.del_from("/fragment", "source.trust");
        let mut rules = RuleChanges::default();
        rules
            .set("[10-test.rules]\r\n# α 😺\r\nallow perm=open all : all\r\n\r\n")
            .expect("rules");
        let mut config = DaemonConfigChanges::default();
        config
            .set("  # café\t💾\r\npermissive = 1\r\n\r\n")
            .expect("config");
        let mut filter = TrustFilterChanges::default();
        filter
            .set("\n# UTF-8 😺\n+ /\n  - /tmp/\t\n")
            .expect("filter");
        assert_eq!(
            to_json(&[
                Changeset::Trust(legacy),
                Changeset::Trust(moved),
                Changeset::Rules(rules),
                Changeset::DaemonConfig(config),
                Changeset::TrustFilter(filter),
            ]),
            fixture
        );
    }

    #[test]
    fn repeated_paths_and_explicit_primary_each_require_v2() {
        let fixture = include_str!("fixtures/python-v2.json");
        let parsed = from_json(fixture).expect("read ordered session");
        assert_eq!(edits(&parsed[0]).len(), 2);
        assert_eq!(edits(&parsed[1])[0].destination.as_deref(), Some(""));
        assert_eq!(to_json(&parsed), fixture);

        let bare = r#"[{"type":"trust","data":{"edits":[["/x","Add",null]],"version":2}}]"#;
        let changes = from_json(bare).expect("plain ordered object");
        assert_eq!(edits(&changes[0])[0].destination, None);
        assert_eq!(
            trust_text(&TrustChanges::from_edits(edits(&changes[0]).to_vec())),
            r#"{"/x":"Add"}"#
        );
    }

    #[test]
    fn invalid_edits_abort_the_entire_import() {
        for data in [
            r#"{"/x":"Ins"}"#,
            r#"{"/x":"Unknown"}"#,
            r#"{"edits":[["/x","Del",null],["/x","Bogus",""]],"version":2}"#,
            r#"{"edits":[["/x","Add"]],"version":2}"#,
            r#"{"edits":[["/x","Add",false]],"version":2}"#,
            r#"{"edits":[["/x","Add",null,null]],"version":2}"#,
            r#"{"edits":[],"version":3}"#,
            r#"{"version":2}"#,
        ] {
            let records = serde_json::json!([
                {"type":"trust","data":{"/first":"Del"}},
                {"type":"trust","data":data}
            ]);
            assert!(
                matches!(
                    from_json(&records.to_string()),
                    Err(FormatError::Invalid { index: 1, .. }
                        | FormatError::WrongData { index: 1, .. })
                ),
                "{data}"
            );
        }
    }
}
