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

//! Privilege checks that gate fapolicyd control and the profiler.

use std::env;
use std::fs;
use std::path::Path;

/// Effective UID of this process, read from `/proc/self/status`.
///
/// Avoids a libc dependency (and `unsafe`) for a single `geteuid()` call.
pub fn effective_uid() -> Option<u32> {
    fs::read_to_string("/proc/self/status")
        .ok()
        .as_deref()
        .and_then(parse_effective_uid)
}

/// `Uid:` lists real, effective, saved and filesystem UIDs, in that order.
fn parse_effective_uid(status: &str) -> Option<u32> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .and_then(|ids| ids.split_whitespace().nth(1))
        .and_then(|euid| euid.parse().ok())
}

pub fn is_root() -> bool {
    effective_uid() == Some(0)
}

/// The profiler is enabled for root, or in development via `PROF_UI_ENABLE`
/// or the `/tmp/prof_ui_enable` marker file (same rules as the Python UI).
pub fn profiler_enabled(is_root: bool) -> bool {
    let env_enabled = env::var("PROF_UI_ENABLE")
        .map(|v| !v.eq_ignore_ascii_case("false"))
        .unwrap_or(false);
    is_root || env_enabled || Path::new("/tmp/prof_ui_enable").exists()
}

/// `DISABLE_DAEMON_MONITORING` turns off the periodic fapolicyd status poll.
pub fn daemon_monitoring_enabled() -> bool {
    env::var("DISABLE_DAEMON_MONITORING")
        .map(|v| v.eq_ignore_ascii_case("false"))
        .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_effective_uid() {
        let status =
            "Name:\tcat\nUmask:\t0022\nUid:\t1000\t0\t0\t0\nGid:\t1000\t1000\t1000\t1000\n";
        assert_eq!(parse_effective_uid(status), Some(0));
    }

    #[test]
    fn missing_uid_line() {
        assert_eq!(parse_effective_uid("Name:\tcat\n"), None);
    }

    #[test]
    fn current_process_has_uid() {
        assert!(effective_uid().is_some());
    }
}
