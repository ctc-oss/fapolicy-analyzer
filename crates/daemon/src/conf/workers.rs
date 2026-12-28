/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use super::config::ConfigToken::*;
use super::{Diagnostic, Line, Severity, DB};

/// Inputs to the fapolicyd 2.0 startup checks. The caller selects the target.
/// A missing observation is distinct from a known unlimited resource.
#[derive(Clone, Copy, Debug)]
pub struct WorkerLimits {
    pub online_cpus: Option<u64>,
    pub max_open_files: Option<u64>,
    pub memory_budget: Option<u64>,
}

impl WorkerLimits {
    /// Sample the same local limits as fapolicyd-cli --check-config.
    pub fn local() -> Self {
        let sysconf = |key| {
            // SAFETY: these sysconf keys take no pointer arguments.
            u64::try_from(unsafe { libc::sysconf(key) })
                .ok()
                .filter(|n| *n > 0)
        };
        let limit = |resource| {
            let mut value = libc::rlimit64 {
                rlim_cur: 0,
                rlim_max: 0,
            };
            // SAFETY: value is writable and the call does not retain the pointer.
            (unsafe { libc::getrlimit64(resource, &mut value) } == 0).then_some(value)
        };
        let physical = sysconf(libc::_SC_PHYS_PAGES)
            .and_then(|pages| pages.checked_mul(sysconf(libc::_SC_PAGESIZE)?));
        let address_space = limit(libc::RLIMIT_AS)
            .map(|r| r.rlim_cur)
            .filter(|n| *n != libc::RLIM64_INFINITY);
        let ceiling = physical.into_iter().chain(address_space).min();
        Self {
            online_cpus: sysconf(libc::_SC_NPROCESSORS_ONLN),
            max_open_files: limit(libc::RLIMIT_NOFILE).map(|r| r.rlim_max),
            // The daemon rounds down before multiplying by 25 percent.
            memory_budget: ceiling.map(|bytes| bytes / 100 * 25).filter(|b| *b > 0),
        }
    }
}

pub(super) fn validate(db: &DB, limits: Option<WorkerLimits>, result: &mut Vec<Diagnostic>) {
    // Compiled defaults from clear_daemon_config, independent of the order of
    // the assignments. Missing keys never get inserted into the user's file.
    let (mut threads, mut queue, mut subject, mut object) = (1, 800, 4099, 8191);
    let mut worker_line = None;
    let mut size_line = None;
    let mut queue_line = None;
    let mut first_setting = None;
    for (index, line) in db.iter().enumerate() {
        if matches!(line, Line::Valid(_)) {
            first_setting.get_or_insert(index + 1);
        }
        match line {
            // DB::from(Vec<Line>) also accepts programmatically built tokens.
            Line::Valid(DecisionThreads(n)) if !(1..=32).contains(n) => {
                result.push(Diagnostic {
                    line: index + 1,
                    severity: Severity::Error,
                    message: super::error::Error::ExpectedDecisionThreads.to_string(),
                });
                return;
            }
            Line::Valid(DecisionThreads(n)) => {
                threads = *n as u64;
                worker_line = Some(index + 1);
                continue;
            }
            Line::Valid(QSize(n)) => {
                queue_line = Some(index + 1);
                queue = *n as u64;
            }
            Line::Valid(SubjCacheSize(n)) => subject = *n as u64,
            Line::Valid(ObjCacheSize(n)) => object = *n as u64,
            _ => continue,
        }
        size_line.get_or_insert(index + 1);
    }
    let Some(line) = worker_line.or(size_line).or(first_setting) else {
        return;
    };
    let mut emit = |line, severity, message| {
        result.push(Diagnostic {
            line,
            severity,
            message,
        })
    };
    // The 32-worker ceiling plus eight maintenance readers also enforces
    // the daemon's maximum of 40 LMDB reader slots.
    if worker_line.is_some() || size_line.is_some() {
        let slots = threads + 8;
        emit(
            line,
            Severity::Info,
            format!(
            "Per worker, q_size = {queue}, subj_cache_size = {subject}, obj_cache_size = {object}. \
             {slots} of 40 LMDB reader slots required."
        ),
        );
    }
    let Some(limits) = limits else {
        if worker_line.is_some() || size_line.is_some() {
            emit(
                line,
                Severity::Info,
                "Offline target. CPU, memory and file descriptor limits are unknown.".into(),
            );
        }
        return;
    };
    match limits.online_cpus {
        None => emit(
            line,
            Severity::Error,
            "Cannot determine the online CPU count".into(),
        ),
        Some(n) if threads > n => emit(
            line,
            Severity::Error,
            format!("decision_threads = {threads} exceeds the online CPU count of {n}"),
        ),
        _ => (),
    }

    // The daemon raises the descriptor limit to at least 16384 at startup.
    // Sizes are bounded by u32::MAX and the worker count is at most 32.
    let descriptors = threads * queue + 64;
    match limits.max_open_files.map(|n| n.max(16384)) {
        None => emit(
            line,
            Severity::Error,
            "Cannot determine the file descriptor limit".into(),
        ),
        Some(n) if descriptors > n => {
            let source = worker_line.or(queue_line).unwrap_or(line);
            emit(source, Severity::Error, format!(
                "{threads} workers with q_size = {queue} need {descriptors} file descriptors, limit {n}"
            ));
        }
        _ => (),
    }
    if let Some(budget) = limits
        .memory_budget
        .filter(|b| *b != 0 && cfg!(all(target_pointer_width = "64", target_env = "gnu")))
    {
        let bytes = threads * fixed_bytes(queue, subject, object);
        if bytes > budget {
            emit(
                line,
                Severity::Error,
                format!(
                    "{threads} workers need {bytes} bytes of fixed memory, budget {budget} bytes"
                ),
            );
        }
    } else {
        emit(
            line,
            Severity::Warning,
            "Cannot verify fixed worker memory on this target".into(),
        );
    }
}

/// Mirror worker_memory_estimate in fapolicyd 2.0 daemon-config.c on glibc
/// LP64. Other ABIs have different queue, semaphore and pointer layouts.
fn fixed_bytes(queue: u64, subject: u64, object: u64) -> u64 {
    const OVERHEAD: u64 = 16384;
    const LRU_HEADER: u64 = 104 + 16; // Queue + Hash
    const LRU_SLOT: u64 = 32 + 8; // QNode + pointer
    const EVENT: u64 = 48;
    const QUEUE_HEADER: u64 = 72;
    const DEFERRED: u64 = EVENT + 2 * 8 + 3 * 4 + 16;
    OVERHEAD
        + 2 * LRU_HEADER
        + (subject + object) * LRU_SLOT
        + QUEUE_HEADER
        + queue * EVENT
        + (subject / 16).max(16) * DEFERRED
}
