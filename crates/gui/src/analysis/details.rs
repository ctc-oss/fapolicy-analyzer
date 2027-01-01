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

//! Text for the details panes under the lists (`util/acl.py`, `util/fs.py`).

use std::path::Path;
use std::process::Command;

use fapolicy_analyzer::users::{Group, User};

/// `id <uid>` as the Python page showed it, one field per line, built from the
/// loaded user and group lists instead of running `id` through a shell.
pub fn user_details(uid: u32, users: &[User], groups: &[Group]) -> String {
    let Some(user) = users.iter().find(|u| u.uid == uid) else {
        return String::new();
    };
    let group_name = |gid: u32| {
        groups
            .iter()
            .find(|g| g.gid == gid)
            .map(|g| format!("{gid}({})", g.name))
            .unwrap_or_else(|| gid.to_string())
    };
    let mut member_of = vec![user.gid];
    member_of.extend(
        groups
            .iter()
            .filter(|g| g.gid != user.gid && g.users.contains(&user.name))
            .map(|g| g.gid),
    );
    let member_of: Vec<String> = member_of.into_iter().map(group_name).collect();
    [
        format!("uid={}({})", user.uid, user.name),
        format!("gid={}", group_name(user.gid)),
        format!("groups={}", member_of.join(",")),
    ]
    .join("\n")
}

/// `name=… gid=… users=…`, one field per line (`get_group_details`).
pub fn group_details(gid: u32, groups: &[Group]) -> String {
    groups
        .iter()
        .find(|g| g.gid == gid)
        .map(|g| {
            [
                format!("name={}", g.name),
                format!("gid={}", g.gid),
                format!("users={}", g.users.join(",")),
            ]
            .join("\n")
        })
        .unwrap_or_default()
}

/// `stat <path>` output (blocking). Runs without a shell, so any path is safe
/// (`fs.stat` used `getoutput` with the path quoted into a command line).
pub fn stat(path: &Path) -> String {
    match Command::new("stat").arg("--").arg(path).output() {
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&out.stderr));
            text.trim_end().to_string()
        }
        Err(e) => format!("stat: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::tests::{groups, users};

    #[test]
    fn user_like_id() {
        assert_eq!(
            user_details(1000, &users(), &groups()),
            "uid=1000(alice)\ngid=1000(alice)\ngroups=1000(alice),10(wheel)"
        );
        assert_eq!(
            user_details(65534, &users(), &groups()),
            "uid=65534(nobody)\ngid=65534\ngroups=65534"
        );
        assert_eq!(user_details(4242, &users(), &groups()), "");
    }

    #[test]
    fn group_fields() {
        assert_eq!(
            group_details(10, &groups()),
            "name=wheel\ngid=10\nusers=alice"
        );
        assert_eq!(group_details(4242, &groups()), "");
    }

    #[test]
    fn stat_treats_option_like_paths_as_filenames() {
        let text = stat(Path::new("--version"));
        assert!(text.contains("--version"), "{text}");
    }

    #[test]
    fn stat_reports_missing_files() {
        let text = stat(Path::new("/definitely/not/here"));
        assert!(text.contains("/definitely/not/here"), "{text}");
    }
}
