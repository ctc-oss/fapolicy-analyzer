/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::fmt::{Display, Formatter};

/// A definition or append. Source operations remain separate from the
/// effective set, which is resolved in policy order.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Set {
    pub name: String,
    pub values: Vec<String>,
    pub append: bool,
}

impl Set {
    pub fn new(name: &str, list: Vec<String>) -> Self {
        Set {
            name: name.into(),
            values: list,
            append: false,
        }
    }
}

impl Display for Set {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let list: String = crate::parser::value::render(&self.values.join(","));
        let op = if self.append { "+=" } else { "=" };
        write!(f, "%{}{op}{list}", self.name)
    }
}

/// The name is kept in the AST even after resolving the reference.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct SetReference {
    pub field: String,
    pub name: String,
}

impl Display for SetReference {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}=%{}", self.field, self.name)
    }
}
