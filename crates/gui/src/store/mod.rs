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

//! Application state store, replacing the reactivex-based redux in `fapolicy_analyzer/redux`.
//!
//! The shape is the same: typed [`Action`]s go through a pure [`reduce`] function and
//! subscribers are notified. Side effects (the Python "epics") are plain async tasks
//! that dispatch actions when they finish. Everything runs on the GTK main thread,
//! so the store is `Rc`-based and not `Send`.

mod changeset;
mod notification;
pub mod profiler;
mod serial;
pub mod stats;
pub mod trust;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::Arc;

pub use changeset::{Changeset, TrustActionKind, TrustChanges, TrustEdit};
pub use notification::{Notification, NotificationId, NotificationKind, PolicyCheck};
pub use profiler::{ProfilerAction, ProfilerPhase, ProfilerState};
pub(crate) use serial::Mutation;
pub use stats::{StatsAction, StatsState};
pub use trust::{CheckProgress, TrustAction, TrustCheck, TrustChecks};

use crate::daemon::FapdStatus;

/// Loaded fapolicy system state (`fapolicy_app::app::State`).
pub type SystemState = fapolicy_app::app::State;

/// Worker result. The journal lock may be held across a service operation,
/// so toolbar and close handlers only read this cached answer.
pub struct Draft {
    system: Arc<SystemState>,
    pending: bool,
}

impl Draft {
    pub(crate) fn new(system: SystemState) -> Self {
        let pending = match fapolicy_app::sys::pending_resources(&system) {
            Ok(resources) => !resources.is_empty(),
            Err(error) => {
                // Protect pending work and let the full plan explain the failure.
                log::warn!("Could not determine pending changes: {error}");
                true
            }
        };
        Self {
            system: Arc::new(system),
            pending,
        }
    }
}

#[derive(Default)]
pub struct AppState {
    /// Current system state, including applied changesets. `None` until loaded.
    /// `Arc` so background work (applying changes, deploying) can use it without a copy.
    pub system: Option<Arc<SystemState>>,
    /// System state as of the last load or deploy; the rollback target.
    pub checkpoint: Option<Arc<SystemState>>,
    /// Changesets applied since the checkpoint and not yet deployed.
    pub changesets: Vec<Changeset>,
    pending: bool,
    /// The disk or journal may have advanced without a matching checkpoint.
    /// Keep the session exportable, but require a fresh load before writing.
    recovery_required: bool,
    /// Advances only for complete changes to the draft or its base.
    pub revision: u64,
    /// Pending notifications, oldest first. The toast shows the first.
    pub notifications: VecDeque<Notification>,
    next_notification_id: u64,
    /// Last observed status of the online fapolicyd service.
    pub daemon_status: FapdStatus,
    /// On-disk check results for the system and ancillary trust databases.
    pub trust: TrustChecks,
    /// The profiling session (running or last finished).
    pub profiler: ProfilerState,
    /// fapolicyd cache statistics (Daemon > Cache Stats).
    pub stats: StatsState,
}

impl AppState {
    /// Whether the draft differs from the published resources. Session
    /// history also includes edits that cancel each other out.
    pub fn is_dirty(&self) -> bool {
        self.pending || self.recovery_required
    }

    pub fn can_deploy(&self) -> bool {
        self.pending && self.can_profile()
    }

    pub fn can_profile(&self) -> bool {
        !self.recovery_required && !self.profiler.is_running()
    }
}

pub enum Action {
    /// Initial system load finished.
    SystemLoaded(Arc<SystemState>),
    RecoveryRequired,
    /// A page applied changes. The draft already reflects them.
    ChangesetsApplied {
        revision: u64,
        changesets: Vec<Changeset>,
        draft: Draft,
    },
    /// One transition, after publication refresh and any required replay.
    Publication {
        revision: u64,
        checkpoint: Arc<SystemState>,
        /// None on Keep. On Revert retain the entire queue and its replayed draft.
        replay: Option<Draft>,
    },
    AddNotification {
        text: String,
        kind: NotificationKind,
        check: Option<PolicyCheck>,
    },
    ClearCheck(PolicyCheck),
    RemoveNotification(NotificationId),
    DaemonStatusChanged(FapdStatus),
    Trust(TrustAction),
    Profiler(ProfilerAction),
    Stats(StatsAction),
}

/// Pure state transition. Kept free of GTK so it can be unit tested.
pub fn reduce(state: &mut AppState, action: Action) {
    match action {
        Action::SystemLoaded(system) => {
            state.recovery_required = false;
            state.checkpoint = Some(Arc::clone(&system));
            state.system = Some(system);
            state.changesets.clear();
            state.pending = false;
            state.revision += 1;
        }
        Action::ChangesetsApplied {
            revision,
            changesets,
            draft,
        } => {
            if state.revision != revision {
                return;
            }
            let config = changesets
                .iter()
                .any(|c| matches!(c, Changeset::DaemonConfig(_)));
            let rules = changesets.iter().any(|c| matches!(c, Changeset::Rules(_)));
            state.notifications.retain(|n| match n.check {
                Some(PolicyCheck::Config) => !config,
                Some(PolicyCheck::Rules) => !rules,
                None => true,
            });
            state.changesets.extend(changesets);
            state.pending = draft.pending;
            state.system = Some(draft.system);
            state.revision += 1;
        }
        Action::Publication {
            revision,
            checkpoint,
            replay,
        } => {
            if state.revision != revision {
                return;
            }
            if replay.is_none() {
                state.changesets.clear();
            }
            state.pending = replay.as_ref().is_some_and(|draft| draft.pending);
            state.system =
                Some(replay.map_or_else(|| Arc::clone(&checkpoint), |draft| draft.system));
            state.checkpoint = Some(checkpoint);
            state.revision += 1;
        }
        Action::RecoveryRequired => state.recovery_required = true,
        Action::ClearCheck(check) => state.notifications.retain(|n| n.check != Some(check)),
        Action::AddNotification { text, kind, check } => {
            if check.is_some() {
                state.notifications.retain(|n| n.check != check);
            }
            let id = NotificationId(state.next_notification_id);
            state.next_notification_id += 1;
            state.notifications.push_back(Notification {
                id,
                text,
                kind,
                check,
            });
        }
        Action::RemoveNotification(id) => state.notifications.retain(|n| n.id != id),
        Action::DaemonStatusChanged(status) => state.daemon_status = status,
        Action::Trust(action) => trust::reduce(&mut state.trust, action),
        Action::Profiler(action) => profiler::reduce(&mut state.profiler, action),
        Action::Stats(action) => stats::reduce(&mut state.stats, action),
    }
}

type Callback = Rc<dyn Fn(&AppState)>;

#[derive(Default)]
struct Inner {
    state: RefCell<AppState>,
    subscribers: RefCell<BTreeMap<u64, Callback>>,
    next_subscriber: Cell<u64>,
    queue: RefCell<VecDeque<Action>>,
    dispatching: Cell<bool>,
    mutations: serial::Queue,
}

/// Shared handle to the store. Clones refer to the same state.
#[derive(Clone, Default)]
pub struct Store(Rc<Inner>);

impl Store {
    pub fn new() -> Store {
        Store::default()
    }

    /// Serialize work that takes a snapshot, yields to the main loop, and
    /// eventually commits a replacement. Notifications remain independent.
    pub(crate) async fn mutation(&self) -> Mutation<'_> {
        self.0.mutations.acquire().await
    }

    pub(crate) fn mutating(&self) -> bool {
        self.0.mutations.busy()
    }

    /// Apply an action and notify subscribers.
    ///
    /// Re-entrant: a subscriber may dispatch, and that action is processed after
    /// the current notification round completes, in order.
    pub fn dispatch(&self, action: Action) {
        self.0.queue.borrow_mut().push_back(action);
        self.process_queue();
    }

    fn process_queue(&self) {
        if self.0.dispatching.replace(true) {
            return;
        }
        loop {
            // Bind first so the queue borrow ends before reducing.
            let next = self.0.queue.borrow_mut().pop_front();
            let Some(action) = next else { break };
            reduce(&mut self.0.state.borrow_mut(), action);
            self.notify();
        }
        self.0.dispatching.set(false);
    }

    /// Run `f` while state is borrowed for reading; any dispatch it makes is
    /// queued and processed afterwards.
    fn deferring_dispatch(&self, f: impl FnOnce()) {
        if self.0.dispatching.replace(true) {
            f();
            return;
        }
        f();
        self.0.dispatching.set(false);
        self.process_queue();
    }

    /// Convenience for the common notification case.
    ///
    /// Returns the new notification's id so it can be dismissed early, or `None`
    /// when called from inside a subscriber (the add is then still queued).
    pub fn notify_user(
        &self,
        text: impl Into<String>,
        kind: NotificationKind,
    ) -> Option<NotificationId> {
        self.dispatch(Action::AddNotification {
            text: text.into(),
            kind,
            check: None,
        });
        if self.0.dispatching.get() {
            return None;
        }
        self.state().notifications.back().map(|n| n.id)
    }

    pub(crate) fn clear_check(&self, check: PolicyCheck) {
        if self
            .state()
            .notifications
            .iter()
            .any(|n| n.check == Some(check))
        {
            self.dispatch(Action::ClearCheck(check));
        }
    }

    fn notify(&self) {
        // Snapshot so subscribers may subscribe or unsubscribe while being called.
        let callbacks: Vec<Callback> = self.0.subscribers.borrow().values().cloned().collect();
        let state = self.0.state.borrow();
        for callback in callbacks {
            callback(&state);
        }
    }

    /// Read the current state. Do not hold the guard across a `dispatch`.
    pub fn state(&self) -> std::cell::Ref<'_, AppState> {
        self.0.state.borrow()
    }

    /// Call `callback` with the current state now and after every dispatch.
    /// The subscription ends when the returned guard is dropped.
    #[must_use = "the subscription ends when the guard is dropped"]
    pub fn subscribe(&self, callback: impl Fn(&AppState) + 'static) -> Subscription {
        let id = self.0.next_subscriber.get();
        self.0.next_subscriber.set(id + 1);
        let callback: Callback = Rc::new(callback);
        self.0
            .subscribers
            .borrow_mut()
            .insert(id, Rc::clone(&callback));
        self.deferring_dispatch(|| callback(&self.0.state.borrow()));
        Subscription {
            store: Rc::downgrade(&self.0),
            id,
        }
    }

    /// Subscribe to a derived value; `callback` runs now and then only when the
    /// selected value changes (the Python features' distinct-until-changed).
    #[must_use = "the subscription ends when the guard is dropped"]
    pub fn select<T, S, F>(&self, selector: S, callback: F) -> Subscription
    where
        T: PartialEq + 'static,
        S: Fn(&AppState) -> T + 'static,
        F: Fn(&T) + 'static,
    {
        let last: RefCell<Option<T>> = RefCell::new(None);
        self.subscribe(move |state| {
            let value = selector(state);
            if last.borrow().as_ref() != Some(&value) {
                callback(&value);
                last.replace(Some(value));
            }
        })
    }
}

/// Keeps a store subscription alive; unsubscribes on drop.
pub struct Subscription {
    store: Weak<Inner>,
    id: u64,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(inner) = self.store.upgrade() {
            inner.subscribers.borrow_mut().remove(&self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(text: &str) -> Action {
        Action::AddNotification {
            text: text.to_string(),
            kind: NotificationKind::Info,
            check: None,
        }
    }

    #[test]
    fn notifications_get_unique_ids() {
        let mut state = AppState::default();
        reduce(&mut state, add("one"));
        reduce(&mut state, add("two"));
        let ids: Vec<_> = state.notifications.iter().map(|n| n.id).collect();
        assert_eq!(ids, vec![NotificationId(0), NotificationId(1)]);

        reduce(&mut state, Action::RemoveNotification(NotificationId(0)));
        assert_eq!(state.notifications.len(), 1);
        assert_eq!(state.notifications[0].text, "two");
    }

    #[test]
    fn daemon_status_updates() {
        let mut state = AppState::default();
        assert_eq!(state.daemon_status, FapdStatus::Unknown);
        reduce(&mut state, Action::DaemonStatusChanged(FapdStatus::Running));
        assert_eq!(state.daemon_status, FapdStatus::Running);
    }

    #[test]
    fn subscribe_fires_immediately_and_on_dispatch() {
        let store = Store::new();
        let seen = Rc::new(Cell::new(0));
        let _sub = store.subscribe({
            let seen = Rc::clone(&seen);
            move |_| seen.set(seen.get() + 1)
        });
        assert_eq!(seen.get(), 1);
        store.dispatch(add("x"));
        assert_eq!(seen.get(), 2);
    }

    #[test]
    fn dropping_subscription_unsubscribes() {
        let store = Store::new();
        let seen = Rc::new(Cell::new(0));
        let sub = store.subscribe({
            let seen = Rc::clone(&seen);
            move |_| seen.set(seen.get() + 1)
        });
        drop(sub);
        store.dispatch(add("x"));
        assert_eq!(seen.get(), 1);
    }

    #[test]
    fn select_only_fires_on_change() {
        let store = Store::new();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let _sub = store.select(|s| s.daemon_status, {
            let seen = Rc::clone(&seen);
            move |status| seen.borrow_mut().push(*status)
        });
        store.dispatch(add("unrelated"));
        store.dispatch(Action::DaemonStatusChanged(FapdStatus::Running));
        store.dispatch(Action::DaemonStatusChanged(FapdStatus::Running));
        store.dispatch(Action::DaemonStatusChanged(FapdStatus::Stopped));
        assert_eq!(
            *seen.borrow(),
            vec![
                FapdStatus::Unknown,
                FapdStatus::Running,
                FapdStatus::Stopped
            ]
        );
    }

    #[test]
    fn dispatch_from_subscriber_is_queued() {
        let store = Store::new();
        let _sub = store.select(|s| s.daemon_status, {
            let store = store.clone();
            move |status| {
                if *status == FapdStatus::Running {
                    store.notify_user("daemon started", NotificationKind::Success);
                }
            }
        });
        store.dispatch(Action::DaemonStatusChanged(FapdStatus::Running));
        let state = store.state();
        assert_eq!(state.notifications.len(), 1);
        assert_eq!(state.notifications[0].text, "daemon started");
    }

    #[test]
    fn dispatch_from_initial_subscribe_call_is_queued() {
        let store = Store::new();
        let _sub = store.subscribe({
            let store = store.clone();
            move |state| {
                if state.notifications.is_empty() {
                    store.notify_user("hello", NotificationKind::Info);
                }
            }
        });
        assert_eq!(store.state().notifications.len(), 1);
    }

    #[test]
    fn notify_user_returns_id_for_early_dismissal() {
        let store = Store::new();
        let id = store
            .notify_user("working...", NotificationKind::Info)
            .expect("id outside a subscriber");
        store.notify_user("failed", NotificationKind::Error);
        store.dispatch(Action::RemoveNotification(id));
        let state = store.state();
        assert_eq!(state.notifications.len(), 1);
        assert_eq!(state.notifications[0].text, "failed");
    }

    #[test]
    fn publication_and_replay_are_one_transition() {
        let mut state = AppState::default();
        let snapshot = || Arc::new(SystemState::empty(&Default::default()));
        let checkpoint = snapshot();
        let draft = snapshot();
        state.changesets.push(Changeset::Rules(Default::default()));
        reduce(
            &mut state,
            Action::Publication {
                revision: 0,
                checkpoint: checkpoint.clone(),
                replay: Some(Draft {
                    system: draft.clone(),
                    pending: true,
                }),
            },
        );
        assert!(state.is_dirty());
        assert!(Arc::ptr_eq(state.system.as_ref().unwrap(), &draft));
        assert!(Arc::ptr_eq(state.checkpoint.as_ref().unwrap(), &checkpoint));
        assert_eq!(state.revision, 1);
        // An old completion must not clear the replayed changes.
        reduce(
            &mut state,
            Action::Publication {
                revision: 0,
                checkpoint,
                replay: None,
            },
        );
        assert!(state.is_dirty());
        assert_eq!(state.revision, 1);
    }

    #[test]
    fn no_op_edits_remain_in_the_session_without_enabling_deploy() {
        let mut state = AppState::default();
        let system = || SystemState::empty(&Default::default());
        reduce(&mut state, Action::SystemLoaded(system().into()));
        let checkpoint = state.checkpoint.clone().unwrap();
        for pending in [true, false] {
            let revision = state.revision;
            reduce(
                &mut state,
                Action::ChangesetsApplied {
                    revision,
                    changesets: vec![Changeset::Rules(Default::default())],
                    draft: Draft {
                        system: Arc::new(system()),
                        pending,
                    },
                },
            );
            assert_eq!(state.is_dirty(), pending);
            assert!(Arc::ptr_eq(state.checkpoint.as_ref().unwrap(), &checkpoint));
        }
        assert_eq!(state.changesets.len(), 2);
        assert!(!state.is_dirty());
    }

    #[test]
    fn profiling_reserves_service_control_without_discarding_pending_work() {
        let mut state = AppState {
            pending: true,
            ..Default::default()
        };
        assert!(state.can_deploy());
        reduce(
            &mut state,
            Action::Profiler(ProfilerAction::Started(Default::default())),
        );
        assert!(!state.can_deploy());
        assert!(!state.can_profile());
        reduce(&mut state, Action::Profiler(ProfilerAction::Stopping));
        assert!(!state.can_deploy());
        reduce(
            &mut state,
            Action::Profiler(ProfilerAction::Done { error: None }),
        );
        assert!(state.can_deploy());
        assert!(state.can_profile());
        reduce(&mut state, Action::RecoveryRequired);
        assert!(!state.can_profile());
    }

    #[test]
    fn failed_recovery_preserves_export_and_blocks_writes_until_reload() {
        let mut state = AppState::default();
        let system = || Arc::new(SystemState::empty(&Default::default()));
        reduce(&mut state, Action::SystemLoaded(system()));
        reduce(&mut state, Action::RecoveryRequired);
        reduce(
            &mut state,
            Action::ChangesetsApplied {
                revision: 1,
                changesets: vec![Changeset::Rules(Default::default())],
                draft: Draft {
                    system: system(),
                    pending: true,
                },
            },
        );
        assert_eq!(state.changesets.len(), 1);
        assert!(state.is_dirty());
        assert!(!state.can_deploy());
        reduce(&mut state, Action::SystemLoaded(system()));
        assert!(!state.is_dirty());
        assert!(!state.recovery_required);
    }

    #[test]
    fn editing_only_clears_corresponding_native_failures() {
        let store = Store::new();
        store.notify_user("preserve this", NotificationKind::Error);
        for check in [PolicyCheck::Rules, PolicyCheck::Config, PolicyCheck::Rules] {
            store.dispatch(Action::AddNotification {
                text: format!("{check:?}"),
                kind: NotificationKind::Error,
                check: Some(check),
            });
        }
        store.clear_check(PolicyCheck::Config);
        assert_eq!(store.state().notifications.len(), 2);
        store.clear_check(PolicyCheck::Rules);
        assert_eq!(store.state().notifications.len(), 1);
        assert_eq!(store.state().notifications[0].text, "preserve this");
    }

    #[test]
    fn deploy_clears_changesets() {
        let mut state = AppState::default();
        state.changesets.push(Changeset::Rules(Default::default()));
        state.pending = true;
        assert!(state.is_dirty());
        let checkpoint = Arc::new(SystemState::empty(&Default::default()));
        reduce(
            &mut state,
            Action::Publication {
                revision: 0,
                checkpoint,
                replay: None,
            },
        );
        assert!(!state.is_dirty());
        assert!(Arc::ptr_eq(
            state.system.as_ref().unwrap(),
            state.checkpoint.as_ref().unwrap()
        ));
    }

    #[test]
    fn stale_worker_cannot_overwrite_a_new_system_or_queue() {
        let mut state = AppState::default();
        let system = || SystemState::empty(&Default::default());
        reduce(&mut state, Action::SystemLoaded(system().into()));
        let loaded = state.system.clone().unwrap();
        reduce(
            &mut state,
            Action::ChangesetsApplied {
                revision: 0,
                changesets: vec![Changeset::Rules(Default::default())],
                draft: Draft {
                    system: Arc::new(system()),
                    pending: true,
                },
            },
        );
        assert!(Arc::ptr_eq(&loaded, state.system.as_ref().unwrap()));
        assert!(!state.is_dirty());
        assert_eq!(state.revision, 1);
    }
}
