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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_hash_does_not_establish_the_active_policy() {
        let digest = "fe".repeat(32);
        let mut context = Context::default();
        let mut event = Event::default();
        context.observe("# profiler permissive session started active-policy=unknown");
        context.observe(&format!("Ruleset identity: {digest}"));
        context.observe("Daemon rules updated");
        context.apply(&mut event);
        assert_eq!(event.policy_identity.as_ref(), Some(&digest));
        assert_eq!(event.permissive, Some(true));
        context.observe(&format!(
            "# profiler reload requested candidate-sha256={digest} active-policy=unknown"
        ));
        context.apply(&mut event);
        assert_eq!(event.policy_identity, None);
        context.observe("Ruleset identity: invalid");
        context.apply(&mut event);
        assert_eq!(event.policy_identity, None);
        context.observe(&format!("Ruleset identity: {digest}"));
        context.observe("Daemon rules updated");
        context.observe("Daemon rules updated");
        context.apply(&mut event);
        assert_eq!(event.policy_identity, None);
        context.observe("shutting down...");
        context.apply(&mut event);
        assert_eq!(event.permissive, None);
    }
}
