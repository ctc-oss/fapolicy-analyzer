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
//! `trust` data is a JSON object (path to "Add" / "Del"), itself encoded as a
//! compact JSON string; Python also accepted a plain object, so we do too.
//! `rules`, `config` and `filter` data are the full edited text.

use std::collections::BTreeMap;

use fapolicy_daemon::conf::ops::Changeset as DaemonConfigChanges;
use fapolicy_rules::ops::Changeset as RuleChanges;
use fapolicy_trust::filter::ops::Changeset as TrustFilterChanges;
use fapolicy_trust::ops::{get_path_action_map, Changeset as TrustChanges};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::store::Changeset;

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
    String::from_utf8(out).expect("serde_json writes UTF-8")
}

fn record(changeset: &Changeset) -> Record {
    let (kind, data) = match changeset {
        Changeset::Trust(cs) => {
            // BTreeMap: sorted keys, like json.dumps(sort_keys=True, separators=(",", ":"))
            let actions: BTreeMap<String, String> = get_path_action_map(cs).into_iter().collect();
            let text = serde_json::to_string(&actions).expect("string map serializes");
            ("trust", text)
        }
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
        Value::String(s) => Ok(s.trim().to_string()),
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
            cs.set(&text("rules")?).map_err(|e| invalid("rules", &e))?;
            Ok(Changeset::Rules(cs))
        }
        "config" => {
            let mut cs = DaemonConfigChanges::default();
            cs.set(&text("config")?)
                .map_err(|e| invalid("config", &e))?;
            Ok(Changeset::DaemonConfig(cs))
        }
        "filter" => {
            let mut cs = TrustFilterChanges::default();
            cs.set(&text("filter")?)
                .map_err(|e| invalid("filter", &e))?;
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
        expected: "a path to action map",
    };
    let map: BTreeMap<String, String> = match data {
        Value::String(s) => serde_json::from_str(s).map_err(|_| wrong())?,
        Value::Object(_) => serde_json::from_value(data.clone()).map_err(|_| wrong())?,
        _ => return Err(wrong()),
    };

    let mut changes = TrustChanges::new();
    for (path, action) in &map {
        match action.as_str() {
            "Add" => changes.add(path),
            "Del" => changes.del(path),
            // "Ins" carried size/hash that the map format cannot hold; Python skipped it too
            other => log::warn!("session: ignoring trust action '{other}' for {path}"),
        }
    }
    Ok(changes)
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

    fn trust_actions(cs: &Changeset) -> BTreeMap<String, String> {
        match cs {
            Changeset::Trust(t) => get_path_action_map(t).into_iter().collect(),
            other => panic!("expected trust changeset, got {other:?}"),
        }
    }

    #[test]
    fn reads_python_session() {
        let changesets = from_json(PYTHON_SESSION).expect("parse");
        assert_eq!(changesets.len(), 2);
        let actions = trust_actions(&changesets[0]);
        assert_eq!(actions["/usr/bin/env"], "Add");
        assert_eq!(actions["/home/dev/build/myapp"], "Del");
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
        assert_eq!(trust_actions(&parsed[0])["/a"], "Add");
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
}
