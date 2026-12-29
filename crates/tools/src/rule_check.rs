// Copyright Concurrent Technologies Corporation 2021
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

use clap::Parser;
use fapolicy_daemon::fapolicyd::{self, Version};
use fapolicy_daemon::version::parse_version;
use fapolicy_rules::read::load_rules_db;
use fapolicy_rules::Target;
use std::error::Error;
use std::path::Path;
use std::process::ExitCode;

#[derive(Parser)]
#[clap(name = "Rule Checker", version)]
struct Opts {
    /// Path to *.rules or rules.d
    #[clap(default_value=fapolicyd::RULES_FILE_PATH)]
    rules_path: String,

    /// Validate for a specific fapolicyd release (for example, 1.6 or 2.0.3).
    #[arg(long, value_parser = target)]
    target_version: Option<Target>,
}

fn target(value: &str) -> Result<Target, String> {
    match parse_version(value) {
        Some(Version::Release {
            major,
            minor,
            patch,
        }) => Ok((major, minor, patch)),
        _ => Err(format!("Invalid fapolicyd release: {value}")),
    }
}

fn main() -> Result<ExitCode, Box<dyn Error>> {
    fapolicy_tools::setup_human_panic();
    env_logger::init();

    let opts = Opts::parse();
    let mut db = load_rules_db(&opts.rules_path)?;
    if let Some(version) = opts.target_version {
        db = db.validate_for(version);
    }

    // Keep definitions available to subsequent fragments and report errors
    // against the same snapshot used by the editor.
    let root = Path::new(&opts.rules_path);
    let mut errors = db.errors().peekable();
    let mut status = ExitCode::SUCCESS;
    for (name, _source) in db.source_files() {
        let path = if root.is_dir() {
            root.join(name)
        } else {
            root.to_owned()
        };
        let filename = path.display().to_string();
        let mut valid = true;
        while let Some((_, line, _, message)) = errors.next_if(|(file, ..)| *file == name) {
            valid = false;
            status = ExitCode::FAILURE;
            #[cfg(not(feature = "pretty"))]
            println!("[EE] {filename}:{line}: {message}");
            #[cfg(feature = "pretty")]
            {
                use ariadne::{Label, Report, ReportKind, Source};
                let source = Source::from(_source.as_str());
                let index = line.saturating_sub(1);
                let span = source.line(index).map(|line| line.span()).unwrap_or(0..0);
                Report::build(ReportKind::Error, filename.as_str(), span.start)
                    .with_label(Label::new((filename.as_str(), span)).with_message(message))
                    .finish()
                    .print((filename.as_str(), source))?;
            }
        }
        if valid {
            println!("[OK] {filename}");
        }
    }
    Ok(status)
}
