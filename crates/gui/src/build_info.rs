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

//! Build metadata shown in the About dialog (see build.rs).

use serde::Deserialize;

const RAW: &str = include_str!(concat!(env!("OUT_DIR"), "/build-info.json"));

#[derive(Debug, Default, Deserialize, PartialEq, Eq)]
pub struct BuildInfo {
    pub os_info: Option<String>,
    pub time_info: Option<String>,
}

impl BuildInfo {
    pub fn embedded() -> BuildInfo {
        Self::parse(RAW)
    }

    fn parse(raw: &str) -> BuildInfo {
        let mut info: Self = serde_json::from_str(raw).unwrap_or_else(|e| {
            log::warn!("about dialog failed to load build info: {e}");
            BuildInfo::default()
        });
        // Metadata is optional. Invalid strings must not reach GTK.
        for field in [&mut info.os_info, &mut info.time_info] {
            if field
                .as_ref()
                .is_some_and(|s| s.trim().is_empty() || s.contains('\0'))
            {
                *field = None;
            }
        }
        info
    }

    /// "<os> <time>", with "?" for anything missing.
    pub fn summary(&self) -> String {
        format!(
            "{} {}",
            self.os_info.as_deref().unwrap_or("?"),
            self.time_info.as_deref().unwrap_or("?")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_summary() {
        let info =
            BuildInfo::parse(r#"{"os_info": "host-x86_64", "time_info": "2026-10-05 12:00:00"}"#);
        assert_eq!(info.summary(), "host-x86_64 2026-10-05 12:00:00");
    }

    #[test]
    fn missing_fields() {
        assert_eq!(BuildInfo::parse("{}").summary(), "? ?");
        assert_eq!(BuildInfo::parse("not json").summary(), "? ?");
        assert_eq!(
            BuildInfo::parse(r#"{"os_info":"bad\u0000value","time_info":"2027"}"#).summary(),
            "? 2027"
        );
        assert_eq!(
            BuildInfo::parse(r#"{"os_info":"Rocky","time_info":" "}"#).summary(),
            "Rocky ?"
        );
    }
}
