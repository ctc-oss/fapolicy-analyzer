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

use std::fs::{self, File, OpenOptions};
use std::io;
use std::io::{BufReader, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use clap::Parser;
use lmdb::{Cursor, DatabaseFlags, Environment, EnvironmentFlags, Transaction, WriteFlags};
use thiserror::Error;

use fapolicy_app::cfg;
use fapolicy_daemon::fapolicyd::{TRUST_LMDB_NAME, TRUST_LMDB_PATH};
use fapolicy_trust::filter::{self, parse::Decider};
use fapolicy_trust::stat::Status::{Discrepancy, Missing, Trusted};
use fapolicy_trust::{check, load, read, Trust};
use fapolicy_util::sha::sha256_digest;

use crate::Error::{DirTrustError, ScratchOnly};
use crate::Subcommand::{Add, Check, Clear, Count, Del, Dump, Init, Load, Search};

#[cfg(test)]
#[path = "trust_db_util/tests.rs"]
mod tests;

/// An Error that can occur in this app
#[derive(Error, Debug)]
pub enum Error {
    #[error("dpkg-query not found on path")]
    DpkgNotFound,

    #[error("dpkg-query command failed, {0}")]
    DpkgCommandFail(io::Error),

    #[error("{0}")]
    RpmError(#[from] fapolicy_util::rpm::Error),

    #[error("{0}")]
    LmdbError(#[from] lmdb::Error),

    #[error("{0}")]
    TrustError(#[from] fapolicy_trust::error::Error),

    #[error("{0}")]
    AppError(#[from] fapolicy_app::error::Error),

    #[error("{0}")]
    Package(String),

    #[error("cant trust a directory")]
    DirTrustError,

    #[error("Refusing to write ({0}). Use --scratch with an explicit, isolated legacy test directory. For daemon trust edits, use file changesets in fapolicy-analyzer.")]
    ScratchOnly(&'static str),

    #[error("file io error, {0}")]
    FileError(#[from] io::Error),

    #[error("file hashing error, {0}")]
    HashError(#[from] fapolicy_util::sha::Error),

    #[error("error reading stdout")]
    ParseError(#[from] std::string::FromUtf8Error),
}

#[derive(Parser)]
#[clap(
    name = "Trust DB Util",
    version = "1.5.1",
    about = "Inspect active LMDB records without a trust file overlay",
    after_help = "Writes require --scratch and a separate legacy test directory. For real trust edits, use file changesets in fapolicy-analyzer."
)]
struct Opts {
    #[clap(subcommand)]
    cmd: Subcommand,

    /// Verbose output
    #[clap(short, long)]
    verbose: bool,

    /// Permit writes to an explicitly selected legacy test database only
    #[clap(long)]
    scratch: bool,

    /// Database directory (reads default to the configured directory)
    dbdir: Option<PathBuf>,
}

#[derive(Parser)]
enum Subcommand {
    /// Clear the trust database of all entries
    Clear(ClearOpts),
    /// Initialize the trust database from system trust
    Init(InitOpts),
    /// Add a file to the trust database
    Add(AddRecOpts),
    /// Remove a file from the trust database
    Del(DelRecOpts),
    /// Dump active LMDB entries to file or stdout without a trust file overlay
    Dump(DumpDbOpts),
    /// Search for all active entries matching a path or opaque SHA-512 key
    Search(SearchDbOpts),
    /// Check active LMDB entries against disk without a trust file overlay
    Check(CheckDbOpts),
    /// Count active LMDB entries
    Count(CountOpts),
    /// Load file trust entries
    Load(LoadOpts),
}

#[derive(Parser)]
struct ClearOpts {}

#[derive(Parser)]
struct InitOpts {
    /// create an empty database
    #[clap(long)]
    empty: bool,

    /// overwrite existing database
    #[clap(long)]
    force: bool,

    #[cfg(feature = "deb")]
    /// use dpkg to generate db
    #[clap(long)]
    dpkg: bool,

    /// number of records to generate
    #[clap(short, long)]
    count: Option<usize>,

    /// use par_iter
    #[clap(long)]
    par: bool,
}

#[derive(Parser)]
struct AddRecOpts {
    /// File to add
    path: String,
}

#[derive(Parser)]
struct DelRecOpts {
    /// File to delete
    path: String,
}

#[derive(Parser)]
struct DumpDbOpts {
    /// Create a new output file (defaults to stdout)
    #[clap(short, long)]
    outfile: Option<String>,
}

#[derive(Parser)]
struct SearchDbOpts {
    /// Path or opaque key to find
    #[clap(long)]
    key: std::ffi::OsString,
}

#[derive(Parser)]
struct CheckDbOpts {
    /// use par_iter
    #[clap(long)]
    par: bool,
}

#[derive(Parser)]
struct LoadOpts {
    /// File trust source
    path: String,
}

#[derive(Parser)]
struct CountOpts {}

fn main() {
    fapolicy_tools::setup_human_panic();
    env_logger::init();

    let opts = Opts::parse();
    if let Err(e) = cfg::All::load()
        .map_err(Error::from)
        .and_then(|cfg| run(opts, &cfg, &mut io::stdout()))
    {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run(opts: Opts, cfg: &cfg::All, out: &mut dyn Write) -> Result<(), Error> {
    let configured = Path::new(&cfg.system.trust_lmdb_path);
    let path = opts.dbdir.as_deref().unwrap_or(configured);
    if opts.verbose {
        if matches!(opts.cmd, Dump(_) | Search(_) | Check(_) | Count(_)) {
            eprintln!(
                "active LMDB without a trust file overlay: {}",
                path.display()
            );
        } else {
            eprintln!("trust database directory: {}", path.display());
        }
    }
    let initialize = matches!(opts.cmd, Init(_));
    let writer = || {
        if !opts.scratch || opts.dbdir.is_none() {
            return Err(ScratchOnly("missing --scratch or directory"));
        }
        if !initialize && !path.join("data.mdb").try_exists()? {
            return Err(ScratchOnly("initialize the scratch database first"));
        }
        open_scratch(path, configured)
    };

    match opts.cmd {
        Dump(args) => dump(args, path, out),
        Search(args) => find(args, path, out),
        Check(_) => check(path, out),
        Count(_) => count(path, out),
        Clear(_) => clear(&writer()?),
        Init(args) => init(args, opts.verbose, cfg, &writer()?),
        Add(args) => add(args, &writer()?),
        Del(args) => del(args, &writer()?),
        Load(args) => load(args, opts.verbose, &writer()?),
    }
}

fn open_scratch(path: &Path, configured: &Path) -> Result<Environment, Error> {
    let path = path.canonicalize()?;
    let selected = path.metadata()?;
    if !selected.is_dir() {
        return Err(ScratchOnly("expected a directory"));
    }
    // Compare filesystem identities to catch symlinks and bind mounts, even
    // when the analyzer configuration points away from the live default.
    for protected in [configured, Path::new(TRUST_LMDB_PATH)] {
        match protected.metadata() {
            Ok(dir) if (dir.dev(), dir.ino()) == (selected.dev(), selected.ino()) => {
                return Err(ScratchOnly("daemon directory"));
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    for name in ["data.mdb", "lock.mdb"] {
        match fs::symlink_metadata(path.join(name)) {
            Ok(file) if !file.is_file() || file.nlink() != 1 => {
                return Err(ScratchOnly("linked or nonregular database file"));
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    if path.join("data.mdb").try_exists()? {
        // The unnamed database is LMDB's catalog. Reject even partially
        // published layouts (orphan slots, absent or malformed current key).
        let env = Environment::new()
            .set_flags(EnvironmentFlags::READ_ONLY)
            .open_with_permissions(&path, 0o660)?;
        let catalog = env.open_db(None)?;
        let tx = env.begin_ro_txn()?;
        let mut cursor = tx.open_ro_cursor(catalog)?;
        if cursor
            .iter()
            .any(|(key, _)| key != TRUST_LMDB_NAME.as_bytes())
        {
            return Err(ScratchOnly("nonlegacy database layout"));
        }
    }

    Ok(Environment::new()
        .set_max_dbs(1)
        .set_map_size(104857600)
        .open_with_permissions(&path, 0o600)?)
}

fn clear(env: &Environment) -> Result<(), Error> {
    let db = env.open_db(Some(TRUST_LMDB_NAME))?;
    let mut tx = env.begin_rw_txn()?;
    tx.clear_db(db)?;
    tx.commit()?;
    Ok(())
}

fn package_filter(cfg: &cfg::All) -> Result<Decider, Error> {
    let path = &cfg.system.trust_filter_conf_path;
    let db = filter::read::file(path).map_err(|e| Error::Package(e.to_string()))?;
    if let Some(message) = db.first_error() {
        return Err(Error::Package(format!("{path}: {message}")));
    }
    filter::parse::decider(&db.text().lines().collect::<Vec<_>>())
        .map_err(|e| Error::Package(format!("{path}: {e}")))
}

fn rpm_records(cfg: &cfg::All) -> Result<Vec<Trust>, Error> {
    let filter = package_filter(cfg)?;
    let path = &cfg.system.config_file_path;
    let db = fapolicy_daemon::conf::from_file(path)
        .map_err(|e| Error::Package(format!("{path}: {e}")))?;
    if let Some(error) = db.first_error(fapolicy_daemon::conf::ValidationTarget {
        rpm: Some(true),
        ..Default::default()
    }) {
        return Err(Error::Package(format!("{path}: {error}")));
    }
    let settings = fapolicy_daemon::Config::from(&db);
    let sha256_only = settings.rpm_sha256_only.get() == Some(&true);
    Ok(read::rpm_trust_with_filter(
        Path::new(&cfg.system.system_trust_path),
        &filter,
        sha256_only,
    )?)
}

fn init(opts: InitOpts, verbose: bool, cfg: &cfg::All, env: &Environment) -> Result<(), Error> {
    if opts.empty {
        return initialize(env, opts.force, 1, &[]);
    }

    let start = std::time::Instant::now();
    #[cfg(feature = "deb")]
    let mut records = if opts.dpkg {
        dpkg_trust(opts.count)?
    } else {
        rpm_records(cfg)?
    };
    #[cfg(not(feature = "deb"))]
    let mut records = rpm_records(cfg)?;

    if let Some(count) = opts.count {
        records.truncate(count);
    }
    initialize(env, opts.force, 1, &records)?;
    if verbose {
        println!(
            "imported {} package records in {} seconds",
            records.len(),
            start.elapsed().as_secs()
        );
    }
    Ok(())
}

// Stage all package input before clearing anything. Even with --force, a
// failed query, match or LMDB insertion must leave prior rows available.
fn initialize(env: &Environment, force: bool, source: u8, records: &[Trust]) -> Result<(), Error> {
    let db = env.create_db(Some(TRUST_LMDB_NAME), DatabaseFlags::DUP_SORT)?;
    let mut tx = env.begin_rw_txn()?;
    if force {
        tx.clear_db(db)?;
    }
    for record in records {
        let value = format!("{} {} {}", source, record.size, record.hash);
        // Package queries are not sorted. DUP_SORT keeps distinct values
        // for the same path and coalesces exact duplicates.
        match tx.put(db, &record.path, &value, WriteFlags::empty()) {
            Err(lmdb::Error::BadValSize)
                if record.path.starts_with('/') && record.path.len() > 511 =>
            {
                let mut key =
                    fapolicy_util::sha::sha512_digest(record.path.as_bytes())?.into_bytes();
                key.push(0);
                tx.put(db, &key, &value, WriteFlags::empty())?;
            }
            result => result?,
        }
    }
    tx.commit()?;
    Ok(())
}

fn load(opts: LoadOpts, verbose: bool, env: &Environment) -> Result<(), Error> {
    let source = read::records(Path::new(&opts.path))?;

    let db = env.open_db(Some(TRUST_LMDB_NAME))?;
    let mut tx = env.begin_rw_txn()?;
    for (o, t) in source {
        let v = format!("{} {} {}", 2, t.size, t.hash);
        tx.put(db, &t.path, &v, WriteFlags::empty())?;
        if verbose {
            println!("{} {t}", o.display());
        }
    }
    tx.commit()?;

    Ok(())
}

fn add(opts: AddRecOpts, env: &Environment) -> Result<(), Error> {
    let trust = new_trust_record(&opts.path)?;
    let db = env.open_db(Some(TRUST_LMDB_NAME))?;
    let mut tx = env.begin_rw_txn()?;
    let v = format!("{} {} {}", 2, trust.size, trust.hash);
    tx.put(db, &trust.path, &v, WriteFlags::APPEND_DUP)?;
    tx.commit()?;

    Ok(())
}

fn del(opts: DelRecOpts, env: &Environment) -> Result<(), Error> {
    let db = env.open_db(Some(TRUST_LMDB_NAME))?;
    let mut tx = env.begin_rw_txn()?;
    tx.del(db, &opts.path, None)?;
    tx.commit()?;

    Ok(())
}

fn find(opts: SearchDbOpts, path: &Path, out: &mut dyn Write) -> Result<(), Error> {
    let results = load::lookup(path, opts.key.as_encoded_bytes())?;
    if results.is_empty() {
        writeln!(out, "entry not found")?;
    }
    for row in results {
        if let Some((_, value)) = row.raw_entry() {
            write!(out, "{}", value.escape_ascii())?;
            if let Some(msg) = &row.msg {
                write!(out, " [{msg}]")?;
            }
            writeln!(out)?;
        }
    }
    Ok(())
}

fn dump(opts: DumpDbOpts, path: &Path, out: &mut dyn Write) -> Result<(), Error> {
    let db = load::from_lmdb(path)?;
    // Never truncate an existing file, including an alias of data.mdb.
    let mut file;
    let dest: &mut dyn Write = if let Some(path) = opts.outfile {
        file = OpenOptions::new().write(true).create_new(true).open(path)?;
        &mut file
    } else {
        out
    };
    for row in db.active() {
        if let (Some(reason), Some((_, value))) = (&row.msg, row.raw_entry()) {
            writeln!(
                dest,
                "{} {} [{reason}]",
                row.trusted.path,
                value.escape_ascii()
            )?;
        } else if let Some(id) = row.source_id() {
            writeln!(dest, "{id} {}", row.trusted)?;
        }
    }
    Ok(())
}

fn check(path: &Path, out: &mut dyn Write) -> Result<(), Error> {
    let db = load::from_lmdb(path)?;

    let t = SystemTime::now();
    let db = check::disk_sync(&db)?;
    let duration = t.elapsed().expect("timer failure");

    for (_, v) in db.iter() {
        match &v.status {
            Some(Missing(t)) => writeln!(out, "missing: {}", t.path)?,
            Some(Discrepancy(t, _)) => writeln!(out, "mismatch: {}", t.path)?,
            Some(Trusted(_, _)) => {}
            None => writeln!(
                out,
                "{}: {} ({})",
                if v.is_verifiable() {
                    "read error"
                } else {
                    "unverified"
                },
                v.trusted.path,
                v.msg.as_deref().unwrap_or("unknown status")
            )?,
        }
    }

    let count = db.len();
    writeln!(
        out,
        "checked {} active LMDB entries in {} seconds",
        count,
        duration.as_secs()
    )?;

    Ok(())
}

fn count(path: &Path, out: &mut dyn Write) -> Result<(), Error> {
    let cnt = load::with_active_db(path, |tx, db, _| {
        let mut cursor = tx.open_ro_cursor(db)?;
        Ok(cursor.iter().count())
    })?;
    writeln!(out, "{cnt}")?;
    Ok(())
}

fn new_trust_record(path: &str) -> Result<Trust, Error> {
    if Path::new(path).is_dir() {
        return Err(DirTrustError);
    }

    let f = File::open(path)?;
    let sha = sha256_digest(BufReader::new(&f))?;

    Ok(Trust {
        path: path.to_string(),
        size: f.metadata()?.len(),
        hash: sha,
    })
}

#[cfg(feature = "deb")]
// number of lines to eliminate the `dpkg-query -l` header
const DPKG_QUERY_HEADER_LINES: usize = 6;
#[cfg(feature = "deb")]
const DPKG_QUERY: &str = "dpkg-query";
#[cfg(feature = "deb")]
fn dpkg_trust(count: Option<usize>) -> Result<Vec<Trust>, Error> {
    use crate::Error::{DpkgCommandFail, DpkgNotFound};
    use fapolicy_trust::load::keep_entry;
    use std::process::Command;

    // check that dpkg-query exists and can be called
    let _exists = Command::new(DPKG_QUERY)
        .arg("--version")
        .output()
        .map_err(|_| DpkgNotFound)?;

    let packages: Vec<String> = Command::new(DPKG_QUERY)
        .arg("-l")
        .output()
        .map_err(DpkgCommandFail)
        .map(output_lines)?
        .iter()
        .flatten()
        .skip(DPKG_QUERY_HEADER_LINES)
        .flat_map(|s| s.split_whitespace().nth(1))
        .map(String::from)
        .collect();

    let mut trust = vec![];
    'outer: for pkg in packages {
        if let Ok(lines) = Command::new(DPKG_QUERY)
            .args(vec!["-L", &pkg])
            .output()
            .map_err(DpkgCommandFail)
            .and_then(output_lines)
        {
            for line in lines {
                if keep_entry(&line) {
                    if let Ok(t) = new_trust_record(&line) {
                        trust.push(t);
                        if let Some(count) = count {
                            if trust.len() >= count {
                                break 'outer;
                            }
                        }
                    } else {
                        log::warn!("failed to create trust entry for [{line}]")
                    }
                }
            }
        } else {
            log::warn!("failed to {DPKG_QUERY} {pkg}")
        }
    }

    Ok(trust)
}

#[cfg(feature = "deb")]
fn output_lines(out: std::process::Output) -> Result<Vec<String>, Error> {
    Ok(String::from_utf8(out.stdout)?
        .lines()
        .map(String::from)
        .collect())
}
