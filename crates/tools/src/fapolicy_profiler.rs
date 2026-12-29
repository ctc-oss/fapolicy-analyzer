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
use fapolicy_daemon::fapolicyd::START_POLLING_EVENTS_MESSAGE;
use fapolicy_daemon::profiler::{run_target, Profiler};
use fapolicy_rules::read::load_rules_db;
use std::error::Error;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::prelude::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use strip_ansi_escapes::strip_str;

#[derive(Parser)]
#[clap(name = "File Access Policy Profiler", version = "1.5.1")]
struct Opts {
    /// do not write events to stdout
    #[clap(long)]
    quiet: bool,

    /// path to *.rules or rules.d
    #[clap(long)]
    rules: Option<String>,

    /// path to write daemon log
    #[clap(long)]
    dlog: Option<String>,

    /// path to write command log
    #[clap(long)]
    clog: Option<String>,

    /// the profiling uid
    #[clap(long)]
    uid: Option<u32>,

    /// the profiling gid
    #[clap(long)]
    gid: Option<u32>,

    /// the literal target to run, prefix by double hyphens
    /// faprofiler -- ls -al /tmp
    #[clap(required = true, allow_hyphen_values = true)]
    target: Vec<String>,
}

static CANCELLED: AtomicBool = AtomicBool::new(false);

extern "C" fn cancel(_: libc::c_int) {
    CANCELLED.store(true, Ordering::Relaxed);
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Profiling failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    fapolicy_tools::setup_human_panic();
    env_logger::init();

    let opts: Opts = Opts::parse();
    log::info!("profiling: {:?}", opts.target);
    let target = opts.target.first().expect("target not specified");
    let args: Vec<&String> = opts.target.iter().skip(1).collect();
    let mut profiler = Profiler::new();
    let db = opts.rules.as_deref().map(load_rules_db).transpose()?;
    profiler.events_log = opts.dlog.as_ref().map(PathBuf::from);

    // The signal handler only sets a flag. Reap the children and restore
    // the policy and systemd state on the normal worker path.
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        if unsafe { libc::signal(signal, cancel as *const () as libc::sighandler_t) }
            == libc::SIG_ERR
        {
            return Err(io::Error::last_os_error().into());
        }
    }
    let mut cmd = Command::new(target);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null());
    if let Some(path) = opts.clog {
        cmd.stdout(
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)?,
        );
    }
    if let Some(uid) = opts.uid {
        cmd.uid(uid);
    }
    if let Some(gid) = opts.gid {
        cmd.gid(gid);
    }

    let outfile = profiler.activate_cancellable(db.as_ref(), &CANCELLED)?;
    if !opts.quiet {
        eprintln!("Profiling in permissive mode. Active policy is unconfirmed.");
    }
    let result = run_target(&mut cmd, &CANCELLED, || profiler.is_active(), |_, _| {});
    profiler.finish(result)?;
    if CANCELLED.load(Ordering::Relaxed) {
        return Err("profiling cancelled".into());
    }

    // if the events file was not specified we will dump to the screen
    if !opts.quiet {
        let f = File::open(outfile)?;
        let bufrdr = BufReader::new(&f);
        let mut ready = false;
        for line in bufrdr.lines() {
            let line = line?;
            if !ready {
                ready = line.contains(START_POLLING_EVENTS_MESSAGE);
                continue;
            }
            if strip_str(&line).contains("[ INFO ]") {
                if let Some((_, rhs)) = line.split_once("]: ") {
                    println!("{rhs}");
                } else {
                    log::warn!("failed to split output line \"{line}\", ignoring");
                }
            }
        }
    }

    if let Some(path) = opts.dlog.map(PathBuf::from) {
        log::info!("wrote daemon output to {}", path.display());
    }

    Ok(())
}
