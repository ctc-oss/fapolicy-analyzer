/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use super::event::Event;

/// Context is local to a single input stream. A request to change the policy
/// is not evidence that the daemon loaded the candidate.
#[derive(Default)]
pub(crate) struct Context {
    identity: Option<String>,
    awaiting_update: bool,
    permissive: Option<bool>,
}

impl Context {
    pub(crate) fn observe(&mut self, line: &str) {
        let message = line.trim();
        if let Some(hash) = message.strip_prefix("Ruleset identity: ") {
            self.identity = (hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()))
                .then(|| hash.to_ascii_lowercase());
            self.awaiting_update = true;
        } else if message == "Daemon rules updated" {
            if !self.awaiting_update {
                self.identity = None;
            }
            self.awaiting_update = false;
        } else if message.starts_with("# profiler ") {
            if message.starts_with("# profiler permissive session started") {
                self.permissive = Some(true);
            }
            if message.contains("active-policy=unknown") {
                self.identity = None;
                self.awaiting_update = false;
            }
        } else if message.starts_with("shutting down")
            || message.starts_with("Failed to hash rule identity")
        {
            *self = Self::default();
        }
    }

    pub(crate) fn apply(&mut self, event: &mut Event) {
        event.policy_identity.clone_from(&self.identity);
        event.permissive = self.permissive;
        self.awaiting_update = false;
    }
}
