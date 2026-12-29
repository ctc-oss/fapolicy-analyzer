/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::db::Entry;
use crate::dir_type::DirType;
use crate::parser::value::check_glob;
use crate::{ObjPart, Rule, Set, SetReference, SubjPart};
use std::collections::BTreeMap;

/// Release of the target daemon. Offline checks without release information
/// use the latest grammar the analyzer understands.
pub type Target = (u8, u8, u8);
pub const DEFAULT_TARGET: Target = (2, 0, 3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Integer,
    Signed,
    Unsigned,
    String,
}

fn infer(set: &Set, target: Target) -> Kind {
    // Older daemons inspect the first token and have just one numeric type.
    if target < (1, 3, 7) {
        return if set
            .values
            .first()
            .is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()))
        {
            Kind::Integer
        } else {
            Kind::String
        };
    }
    let mut kind = Kind::Unsigned;
    for value in &set.values {
        match value.parse::<i64>() {
            Ok(v) if v < 0 => kind = Kind::Signed,
            Ok(_) => {}
            Err(_) => return Kind::String,
        }
    }
    kind
}

/// Effective definitions are distinct from source operations. A use may
/// only refer to a name already encountered in compilation order.
#[derive(Clone, Debug, Default)]
pub(crate) struct Registry {
    pub(crate) sets: BTreeMap<String, Set>,
}

impl Registry {
    fn define(&mut self, set: &Set, target: Target) -> Result<(), String> {
        let name = &set.name;
        if !set.append {
            if self.sets.contains_key(name) {
                return Err(format!("Set %{name} is already defined"));
            }
            self.sets.insert(name.clone(), set.clone());
            return Ok(());
        }
        if name != "languages" {
            return Err("Only %languages supports +=".into());
        }
        if target < (2, 0, 0) {
            return Err("%languages+= requires fapolicyd 2.0 or later".into());
        }
        let base = self
            .sets
            .get_mut(name)
            .ok_or("%languages must be defined before it can be extended")?;
        if infer(base, target) != Kind::String {
            return Err("%languages must be a string set".into());
        }
        for item in &set.values {
            check_glob("languages", item)?;
        }
        for item in &set.values {
            if !base.values.contains(item) {
                base.values.push(item.clone());
            }
        }
        Ok(())
    }

    fn reference(
        &self,
        reference: &SetReference,
        target: Target,
        warning: &mut Option<String>,
    ) -> Result<(), String> {
        let SetReference { field, name } = reference;
        let set = self
            .sets
            .get(name)
            .ok_or_else(|| format!("Set %{name} must be defined before use"))?;
        let expected = match field.as_str() {
            "uid" | "gid" | "pid" if target < (1, 3, 7) => Kind::Integer,
            "uid" | "gid" => Kind::Unsigned,
            "pid" => Kind::Signed,
            _ => Kind::String,
        };
        let actual = infer(set, target);
        if actual != expected {
            return Err(format!(
                "Cannot assign %{name} ({actual:?}) to {field} ({expected:?} expected)"
            ));
        }
        for item in &set.values {
            check_values(field, item, target, warning)?;
        }
        Ok(())
    }

    fn rule(&self, rule: &Rule, target: Target) -> Result<Option<String>, String> {
        let mut warning = None;
        for part in &rule.subj.parts {
            match part {
                SubjPart::SetRef(r) => self.reference(r, target, &mut warning)?,
                SubjPart::Exe(values) => check_values("exe", values, target, &mut warning)?,
                _ => {}
            }
        }
        for part in &rule.obj.parts {
            match part {
                ObjPart::SetRef(r) => self.reference(r, target, &mut warning)?,
                ObjPart::Path(values) => check_values("path", values, target, &mut warning)?,
                ObjPart::Dir(dir) => check_dir(dir, target, &mut warning)?,
                _ => {}
            }
        }
        Ok(warning)
    }

    /// Return a replacement only for entries with a semantic diagnostic.
    pub(crate) fn validate(&mut self, entry: &Entry, text: &str, target: Target) -> Option<Entry> {
        use Entry::*;
        let quoted = target < (2, 0, 0) && (text.contains("=\"") || text.contains(",\""));
        let quote_error = "Quoted values require fapolicyd 2.0 or later";
        match entry {
            ValidSet(set) | SetWithWarning(set, _) => {
                let result = if quoted {
                    Err(quote_error.into())
                } else {
                    self.define(set, target)
                };
                result.err().map(|error| InvalidSet {
                    text: text.into(),
                    error,
                })
            }
            ValidRule(rule) | RuleWithWarning(rule, _) => {
                let result = if quoted {
                    Err(quote_error.into())
                } else {
                    self.rule(rule, target)
                };
                match result {
                    Ok(None) => None,
                    Ok(Some(w)) => Some(RuleWithWarning(rule.clone(), w)),
                    Err(error) => Some(Invalid {
                        text: text.into(),
                        error,
                    }),
                }
            }
            _ => None,
        }
    }
}

fn check_dir(dir: &DirType, target: Target, warning: &mut Option<String>) -> Result<(), String> {
    match dir {
        DirType::Untrusted => check_values("dir", "untrusted", target, warning),
        DirType::Path(values) => check_values("dir", values, target, warning),
        _ => Ok(()),
    }
}

fn check_values(
    field: &str,
    values: &str,
    target: Target,
    warning: &mut Option<String>,
) -> Result<(), String> {
    for item in values.split(',') {
        check_glob(field, item)?;
        if target < (2, 0, 0) && item.starts_with("glob:") {
            return Err("Explicit glob: patterns require fapolicyd 2.0 or later".into());
        }
        if field == "path" && item == "ld_so" && target < (2, 0, 2) {
            *warning = Some("path=ld_so has no special meaning before fapolicyd 2.0.2".into());
        }
        if field == "dir" && item == "untrusted" && target >= (1, 6, 0) {
            *warning = Some(
                "dir=untrusted is deprecated. Review explicit object trust for execute rules."
                    .into(),
            );
        }
    }
    Ok(())
}
