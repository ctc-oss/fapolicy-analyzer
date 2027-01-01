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

//! Pango markup of the "Target Output" pane (`handle_tick`, `display_log_output`,
//! `get_entry_dict_markup` in `profiler_page.py`). GTK-free apart from escaping.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use gtk::glib::markup_escape_text;

use super::args::ProfilerForm;
use crate::store::{ProfilerPhase, ProfilerState};

/// At most this much of each log is shown; the rest is in the file.
pub const MAX_LOG_BYTES: u64 = 1024 * 1024;

fn escape(text: &str) -> String {
    markup_escape_text(&text.replace('\0', "�")).to_string()
}

/// `str(datetime.timedelta(seconds=n))`: "0:00:05", "1:02:03".
pub fn format_elapsed(seconds: u64) -> String {
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        (seconds / 60) % 60,
        seconds % 60
    )
}

fn starting() -> String {
    crate::i18n::tr("<span size='large'><b>Starting profiler in permissive mode...</b></span>")
}

/// What the pane shows while a run is in progress; `None` when idle.
pub fn progress_markup(state: &ProfilerState) -> Option<String> {
    let executing = || match (state.pid, state.display.as_deref()) {
        (Some(pid), Some(cmd)) => {
            let elapsed = state.elapsed.map(format_elapsed).unwrap_or_default();
            format!(
                "<span size='large'><b>{pid}: Executing {} {elapsed}</b></span>",
                escape(cmd)
            )
        }
        _ => starting(),
    };
    match state.phase {
        ProfilerPhase::Idle => None,
        ProfilerPhase::Starting => Some(starting()),
        ProfilerPhase::Running => Some(executing()),
        ProfilerPhase::Stopping => Some(format!(
            "{}\n<span size='large'><b>Profiler terminating...</b></span>{}",
            executing(),
            ".".repeat(state.stopping_ticks as usize)
        )),
    }
}

/// "Target" header with the submitted fields (`get_entry_dict_markup`; empty
/// fields print as `None`, as in Python).
fn target_markup(form: &ProfilerForm) -> String {
    let field = |value: &str| {
        if value.is_empty() {
            "None".to_string()
        } else {
            escape(value)
        }
    };
    format!(
        "<span size='x-large' underline='single'><b>Target</b></span>\ncmd: {}\narg: {}\nuid: {}\npwd: {}\nenv: {}",
        field(&form.executable),
        field(&form.arguments),
        field(&form.user),
        field(&form.directory),
        field(&form.env),
    )
}

/// One log section to show after a run.
#[derive(Debug)]
pub struct LogSection {
    pub title: String,
    pub path: PathBuf,
    pub content: io::Result<String>,
}

/// Read up to [`MAX_LOG_BYTES`] of a log (blocking).
pub fn read_log(path: &Path) -> io::Result<String> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut bytes = Vec::new();
    file.take(MAX_LOG_BYTES).read_to_end(&mut bytes)?;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if size > MAX_LOG_BYTES {
        text.push_str(&format!(
            "\n[… {} more bytes in {}]\n",
            size - MAX_LOG_BYTES,
            path.display()
        ));
    }
    Ok(text)
}

/// The finished run: target fields, then each log (`display_log_output`).
pub fn done_markup(form: &ProfilerForm, sections: &[LogSection], error: Option<&str>) -> String {
    let mut markup = target_markup(form) + "\n\n";
    for section in sections {
        markup.push_str(&format!(
            "<span size='x-large' underline='single'><b>{}</b></span> (<b>{}</b>)\n",
            escape(&section.title),
            escape(&section.path.display().to_string())
        ));
        match &section.content {
            Ok(text) => {
                markup.push_str(&escape(text));
                markup.push('\n');
            }
            Err(e) => markup.push_str(&format!(
                "<span size='large'>Failed to open log: <span underline='error'>{}</span></span>\n",
                escape(&e.to_string())
            )),
        }
        markup.push_str("\n\n");
    }
    if let Some(error) = error {
        markup.push_str(&format!("<b>{}</b>", escape(error)));
    }
    markup.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::ProfilerState;

    #[test]
    fn elapsed() {
        assert_eq!(format_elapsed(5), "0:00:05");
        assert_eq!(format_elapsed(3723), "1:02:03");
    }

    #[test]
    fn progress() {
        let mut state = ProfilerState {
            phase: ProfilerPhase::Running,
            display: Some("ls <x>".into()),
            pid: Some(7),
            elapsed: Some(2),
            ..ProfilerState::default()
        };
        assert_eq!(
            progress_markup(&state).expect("running"),
            "<span size='large'><b>7: Executing ls &lt;x&gt; 0:00:02</b></span>"
        );
        state.phase = ProfilerPhase::Stopping;
        state.stopping_ticks = 2;
        assert!(progress_markup(&state)
            .expect("stopping")
            .ends_with("Profiler terminating...</b></span>.."));
        state.phase = ProfilerPhase::Idle;
        assert_eq!(progress_markup(&state), None);
    }

    #[test]
    fn done() {
        let markup = done_markup(
            &ProfilerForm {
                executable: "ls".into(),
                ..Default::default()
            },
            &[
                LogSection {
                    title: "`ls` stdout".into(),
                    path: "/var/tmp/x".into(),
                    content: Ok("a & b".into()),
                },
                LogSection {
                    title: "fapolicyd".into(),
                    path: "/var/tmp/y".into(),
                    content: Err(io::Error::from(io::ErrorKind::NotFound)),
                },
            ],
            Some("bad <policy> & restart\0 failed"),
        );
        assert!(markup.contains("bad &lt;policy&gt; &amp; restart� failed"));
        assert!(markup.contains("cmd: ls\narg: None"));
        assert!(markup.contains("(<b>/var/tmp/x</b>)\na &amp; b\n"));
        assert!(markup.contains("Failed to open log"));
        assert!(gtk::pango::parse_markup(&markup, '\0').is_ok());
    }

    #[test]
    fn long_logs_are_cut() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("big");
        std::fs::write(&path, vec![b'x'; (MAX_LOG_BYTES + 10) as usize]).expect("write");
        let text = read_log(&path).expect("read");
        assert!(text.ends_with(&format!("[… 10 more bytes in {}]\n", path.display())));
    }
}
