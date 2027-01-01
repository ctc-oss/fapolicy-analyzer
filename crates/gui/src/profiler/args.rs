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

//! Profiler session arguments: the form, its validation and expansion, replacing
//! `FaProfArgs`, `_args_user_home_expansion`, `expand_path` and
//! `_make_profiling_args` in `profiler_page.py`. GTK-free.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use fapolicy_analyzer::users::User;
use fapolicy_util::tokenize;

use crate::i18n::tr;

/// The five entries of the profiler page, as typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfilerForm {
    pub executable: String,
    pub arguments: String,
    pub user: String,
    pub directory: String,
    pub env: String,
}

impl ProfilerForm {
    pub fn trimmed(&self) -> ProfilerForm {
        ProfilerForm {
            executable: self.executable.trim().to_string(),
            arguments: self.arguments.trim().to_string(),
            user: self.user.trim().to_string(),
            directory: self.directory.trim().to_string(),
            env: self.env.trim().to_string(),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == ProfilerForm::default()
    }
}

/// One problem with the form (`ProfArgsStatus`), in the order Python reported them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgError {
    UserDoesntExist(String),
    PwdDoesntExist(String),
    PwdIsntDir(String),
    EnvFormat(String),
    EnvName(String),
    ExecEmpty,
    ExecDoesntExist(String),
    ExecNotExec(String),
    ExecNotFound(String),
}

impl ArgError {
    /// Message with the Python msgids (`PROF_ARG_*`).
    pub fn message(&self) -> String {
        match self {
            ArgError::UserDoesntExist(u) => format!("{u}{}", tr(": user does not exist")),
            ArgError::PwdDoesntExist(p) => {
                format!("{p}{}", tr(": working directory does not exist"))
            }
            ArgError::PwdIsntDir(p) => {
                format!("{p}{}", tr(": working directory is not a directory"))
            }
            ArgError::EnvFormat(e) => {
                format!("{e}{}", tr(": env vars not formatted as CSV K=V pairs"))
            }
            // msgid spelling kept from strings.py
            ArgError::EnvName(k) => format!("{}: ' {k} '", tr("Unsupprted env variable name")),
            ArgError::ExecEmpty => tr("Executable field is empty"),
            ArgError::ExecDoesntExist(e) => format!("{e}{}", tr(": file does not exist")),
            ArgError::ExecNotExec(e) => format!("{e}{}", tr(": file is not executable")),
            ArgError::ExecNotFound(e) => format!("{e}{}", tr(": command not found")),
        }
    }
}

/// The notification for invalid arguments (`EnumErrorPairs2Str`).
pub fn errors_text(errors: &[ArgError]) -> String {
    let lines: Vec<String> = errors
        .iter()
        .map(|e| format!("Error: {}", e.message()))
        .collect();
    format!(
        "Invalid Profiler Session argument(s): \n  {}",
        lines.join("\n  ")
    )
}

/// A validated, expanded profiling target ready to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// "program args" as shown in the output (`state.cmd`).
    pub display: String,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub pwd: PathBuf,
    /// Added to the inherited environment.
    pub env: Vec<(String, String)>,
    /// The form as submitted, for the output header and to restore the page.
    pub form: ProfilerForm,
}

/// What validation needs from the system.
pub struct Context<'a> {
    pub users: &'a [User],
    /// Effective uid of the GUI; its user's name and home expand `$USER` / `$HOME`
    /// when no user is given.
    pub current_uid: u32,
    /// The GUI's `PATH`.
    pub path: &'a str,
}

/// `$USER` / `${USER}` and `$HOME` / `${HOME}` (`_expand_user_home`).
fn expand_user_home(text: &str, user: &str, home: &str) -> String {
    text.replace("${USER}", user)
        .replace("$USER", user)
        .replace("${HOME}", home)
        .replace("$HOME", home)
}

/// Comma separated `K=V` pairs, values unquoted (`comma_delimited_kv_string_to_dict`).
pub fn parse_env(text: &str) -> Result<Vec<(String, String)>, ArgError> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let mut pairs = Vec::new();
    for item in text.split(',') {
        let (key, value) = item
            .trim()
            .split_once('=')
            .ok_or_else(|| ArgError::EnvFormat(item.trim().to_string()))?;
        let key = key.trim();
        let valid_name = key
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid_name {
            return Err(ArgError::EnvName(key.to_string()));
        }
        pairs.push((key.to_string(), value.trim().trim_matches('"').to_string()));
    }
    Ok(pairs)
}

/// A user given `PATH`: `$PATH` / `${PATH}` is the GUI's path, empty or `.` entries
/// are the working directory and `..` its parent (`expand_path`).
pub fn expand_path(path: &str, gui_path: &str, cwd: &Path) -> String {
    let path = path.replace("${PATH}", gui_path).replace("$PATH", gui_path);
    path.split(':')
        .map(|entry| match entry {
            "" | "." => cwd.display().to_string(),
            ".." => cwd.parent().unwrap_or(cwd).display().to_string(),
            other => other.to_string(),
        })
        .collect::<Vec<_>>()
        .join(":")
}

fn is_executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// `shutil.which`: a name containing `/` is taken relative to `cwd`; otherwise the
/// first executable match in `search_path` (relative entries against `cwd`).
pub fn which(name: &str, search_path: &str, cwd: &Path) -> Option<PathBuf> {
    if name.contains('/') {
        let candidate = cwd.join(name);
        return is_executable(&candidate).then_some(candidate);
    }
    search_path
        .split(':')
        .filter(|dir| !dir.is_empty())
        .map(|dir| cwd.join(dir).join(name))
        .find(|candidate| is_executable(candidate))
}

/// Validate and expand the form (`validateArgs` + `_make_profiling_args`). All
/// problems are reported together, as the Python notification listed them.
pub fn validate(form: &ProfilerForm, ctx: &Context<'_>) -> Result<Session, Vec<ArgError>> {
    let form = form.trimmed();
    let mut errors = Vec::new();

    // user: a name, or a numeric uid
    let user = if form.user.is_empty() {
        None
    } else {
        let found = ctx.users.iter().find(|u| {
            u.name == form.user || form.user.parse::<u32>().is_ok_and(|uid| uid == u.uid)
        });
        if found.is_none() {
            errors.push(ArgError::UserDoesntExist(form.user.clone()));
        }
        found
    };
    // $USER / $HOME come from the target user, else the GUI's user
    let expansion_user = user.or_else(|| ctx.users.iter().find(|u| u.uid == ctx.current_uid));
    let (user_name, home) = expansion_user
        .map(|u| (u.name.clone(), u.home.clone()))
        .unwrap_or_default();
    let expand = |text: &str| expand_user_home(text, &user_name, &home);

    // working directory, defaulting to the user's home
    let pwd = if form.directory.is_empty() {
        PathBuf::from(if home.is_empty() { "/" } else { home.as_str() })
    } else {
        PathBuf::from(expand(&form.directory))
    };
    let label = || {
        if form.directory.is_empty() {
            pwd.display().to_string()
        } else {
            form.directory.clone()
        }
    };
    if !pwd.exists() {
        errors.push(ArgError::PwdDoesntExist(label()));
    } else if !pwd.is_dir() {
        errors.push(ArgError::PwdIsntDir(label()));
    }
    // Resolve once. The child changes directory before it executes the target.
    let pwd = std::path::absolute(&pwd).unwrap_or_else(|_| {
        errors.push(ArgError::PwdDoesntExist(label()));
        pwd.clone()
    });

    // environment, with PATH expanded against the working directory
    let mut env = match parse_env(&expand(&form.env)) {
        Ok(env) => env,
        Err(e) => {
            errors.push(e);
            Vec::new()
        }
    };
    let mut search_path = ctx.path.to_string();
    for (key, value) in env.iter_mut() {
        if key == "PATH" {
            *value = expand_path(value, ctx.path, &pwd);
            search_path = value.clone();
        }
    }

    // executable
    let program = if form.executable.is_empty() {
        errors.push(ArgError::ExecEmpty);
        None
    } else {
        let given = Path::new(&form.executable);
        if given.is_absolute() {
            if !given.exists() {
                errors.push(ArgError::ExecDoesntExist(form.executable.clone()));
                None
            } else if !is_executable(given) {
                errors.push(ArgError::ExecNotExec(form.executable.clone()));
                None
            } else {
                Some(given.to_path_buf())
            }
        } else {
            let found = which(&form.executable, &search_path, &pwd);
            if found.is_none() {
                errors.push(ArgError::ExecNotFound(form.executable.clone()));
            }
            found
        }
    };

    match program {
        Some(program) if errors.is_empty() => {
            let arguments = expand(&form.arguments);
            let display = if arguments.is_empty() {
                form.executable.clone()
            } else {
                format!("{} {arguments}", form.executable)
            };
            Ok(Session {
                program,
                args: tokenize(&arguments),
                display,
                uid: user.map(|u| u.uid),
                gid: user.map(|u| u.gid),
                pwd,
                env,
                form,
            })
        }
        _ => Err(errors),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn users() -> Vec<User> {
        vec![
            User {
                name: "root".into(),
                uid: 0,
                gid: 0,
                home: "/".into(),
                shell: "/bin/bash".into(),
            },
            User {
                name: "alice".into(),
                uid: 1000,
                gid: 1001,
                home: "/tmp".into(),
                shell: "/bin/bash".into(),
            },
        ]
    }

    fn ctx(users: &[User]) -> Context<'_> {
        Context {
            users,
            current_uid: 0,
            path: "/usr/bin:/bin",
        }
    }

    fn form(executable: &str) -> ProfilerForm {
        ProfilerForm {
            executable: executable.into(),
            ..ProfilerForm::default()
        }
    }

    #[test]
    fn relative_executable_is_found_and_args_expanded() {
        let users = users();
        let session = validate(
            &ProfilerForm {
                executable: "ls".into(),
                arguments: "-l '$HOME/a b'".into(),
                user: "alice".into(),
                ..ProfilerForm::default()
            },
            &ctx(&users),
        )
        .expect("valid");
        assert!(session.program.ends_with("ls"));
        assert!(session.program.is_absolute());
        assert_eq!(session.args, vec!["-l", "/tmp/a b"]);
        assert_eq!(session.uid, Some(1000));
        assert_eq!(session.gid, Some(1001));
        // the user's home is the default working directory
        assert_eq!(session.pwd, PathBuf::from("/tmp"));
        assert_eq!(session.display, "ls -l '/tmp/a b'");
    }

    #[test]
    fn errors_are_collected_in_python_order() {
        let users = users();
        let errors = validate(
            &ProfilerForm {
                executable: "/definitely/not/here".into(),
                user: "nobody-here".into(),
                directory: "/definitely/not/a/dir".into(),
                env: "1BAD=x".into(),
                ..ProfilerForm::default()
            },
            &ctx(&users),
        )
        .expect_err("invalid");
        assert_eq!(
            errors,
            vec![
                ArgError::UserDoesntExist("nobody-here".into()),
                ArgError::PwdDoesntExist("/definitely/not/a/dir".into()),
                ArgError::EnvName("1BAD".into()),
                ArgError::ExecDoesntExist("/definitely/not/here".into()),
            ]
        );
        assert_eq!(
            errors_text(&errors[..1]),
            "Invalid Profiler Session argument(s): \n  Error: nobody-here: user does not exist"
        );
        assert_eq!(
            validate(&form(""), &ctx(&users)).expect_err("empty"),
            vec![ArgError::ExecEmpty]
        );
        assert_eq!(
            validate(&form("no-such-command-xyz"), &ctx(&users)).expect_err("missing"),
            vec![ArgError::ExecNotFound("no-such-command-xyz".into())]
        );
        let file = tempfile::NamedTempFile::new().expect("non-executable fixture");
        let path = file.path().to_string_lossy();
        assert_eq!(
            validate(&form(&path), &ctx(&users)).expect_err("not exec"),
            vec![ArgError::ExecNotExec(path.into_owned())]
        );
    }

    #[test]
    fn numeric_user_and_env() {
        let users = users();
        let session = validate(
            &ProfilerForm {
                executable: "/bin/sh".into(),
                user: "1000".into(),
                directory: "/".into(),
                env: r#"FOO="bar baz", PATH=$PATH:.,X=a=b"#.into(),
                ..ProfilerForm::default()
            },
            &ctx(&users),
        )
        .expect("valid");
        assert_eq!(session.uid, Some(1000));
        assert_eq!(
            session.env,
            vec![
                ("FOO".to_string(), "bar baz".to_string()),
                ("PATH".to_string(), "/usr/bin:/bin:/".to_string()),
                ("X".to_string(), "a=b".to_string()),
            ]
        );
        assert_eq!(
            parse_env("nonsense"),
            Err(ArgError::EnvFormat("nonsense".into()))
        );
    }

    #[test]
    fn implicit_home_must_exist_and_relative_cwd_is_absolute() {
        let mut entries = users();
        entries[0].home = "/nonexistent-home-3b".into();
        let error = validate(&form("/bin/sh"), &ctx(&entries)).expect_err("missing home");
        assert_eq!(
            error,
            vec![ArgError::PwdDoesntExist(entries[0].home.clone())]
        );
        let mut target = form("/bin/sh");
        target.directory = ".".into();
        let session = validate(&target, &ctx(&entries)).expect("cwd");
        assert!(session.pwd.is_absolute());
    }

    #[test]
    fn path_expansion() {
        let cwd = Path::new("/home/a/work");
        assert_eq!(
            expand_path(":bin:.:..:${PATH}", "/usr/bin", cwd),
            "/home/a/work:bin:/home/a/work:/home/a:/usr/bin"
        );
    }
}
