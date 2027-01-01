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

//! Command line options, kept compatible with `fapolicy_analyzer/ui/__main__.py`.

use std::path::PathBuf;

use clap::{Parser, ValueEnum};

#[derive(Debug, Clone, Parser)]
#[command(
    name = "fapolicy-analyzer",
    version,
    about = "File Access Policy Analyzer"
)]
pub struct Options {
    /// Verbose output to stderr; -v for INFO, -vv for DEBUG.
    /// `--loglevel` overrides the level chosen here.
    #[arg(short, long, action = clap::ArgAction::Count)]
    pub verbose: u8,

    /// Enable edit session autosave mode
    #[arg(short, long)]
    pub autosave: bool,

    /// Edit session tmp file path/basename
    #[arg(short, long)]
    pub session: Option<PathBuf>,

    /// Max number of session tmp files
    #[arg(short, long)]
    pub count: Option<usize>,

    /// Set file verbosity (default INFO) and, with -v, stderr (default WARNING)
    #[arg(short, long, value_enum, ignore_case = true)]
    pub loglevel: Option<LogLevel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LogLevel {
    Critical,
    Error,
    Warning,
    Info,
    Debug,
}

impl Options {
    /// Like the Python launcher, keep stderr at WARNING unless -v was
    /// requested. An explicit level always applies to the file.
    pub fn log_filter(&self) -> log::LevelFilter {
        if self.verbose == 0 {
            log::LevelFilter::Warn
        } else {
            self.file_filter()
        }
    }

    pub fn file_filter(&self) -> log::LevelFilter {
        self.loglevel
            .map(Into::into)
            .unwrap_or(if self.verbose > 1 {
                log::LevelFilter::Debug
            } else {
                log::LevelFilter::Info
            })
    }
}

impl From<LogLevel> for log::LevelFilter {
    fn from(level: LogLevel) -> Self {
        match level {
            // `log` has no CRITICAL; ERROR is the closest match
            LogLevel::Critical | LogLevel::Error => log::LevelFilter::Error,
            LogLevel::Warning => log::LevelFilter::Warn,
            LogLevel::Info => log::LevelFilter::Info,
            LogLevel::Debug => log::LevelFilter::Debug,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Options {
        Options::parse_from(std::iter::once("fapolicy-analyzer").chain(args.iter().copied()))
    }

    #[test]
    fn default_level_is_warn() {
        assert_eq!(parse(&[]).log_filter(), log::LevelFilter::Warn);
    }

    #[test]
    fn verbosity_counts() {
        assert_eq!(parse(&["-v"]).log_filter(), log::LevelFilter::Info);
        assert_eq!(parse(&["-vv"]).log_filter(), log::LevelFilter::Debug);
    }

    #[test]
    fn loglevel_overrides_verbosity() {
        assert_eq!(
            parse(&["-vv", "--loglevel", "ERROR"]).log_filter(),
            log::LevelFilter::Error
        );
    }

    #[test]
    fn file_and_terminal_verbosity_are_independent() {
        use log::LevelFilter::{Debug, Error, Info, Warn};
        for (args, terminal, file) in [
            (vec![], Warn, Info),
            (vec!["-v"], Info, Info),
            (vec!["-vv"], Debug, Debug),
            (vec!["-l", "DEBUG"], Warn, Debug),
            (vec!["-v", "-l", "ERROR"], Error, Error),
            (vec!["-vv", "-l", "CRITICAL"], Error, Error),
        ] {
            let opts = parse(&args);
            assert_eq!((opts.log_filter(), opts.file_filter()), (terminal, file));
        }
    }

    #[test]
    fn session_options() {
        let opts = parse(&["-a", "-s", "/tmp/sess", "-c", "3"]);
        assert!(opts.autosave);
        assert_eq!(opts.session, Some(PathBuf::from("/tmp/sess")));
        assert_eq!(opts.count, Some(3));
    }
}
