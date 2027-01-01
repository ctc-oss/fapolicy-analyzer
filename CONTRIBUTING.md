Contributing Guide
===

Thank you for your efforts to improve the fapolicy-analyzer project. This guide
will help you regarding various aspects like submitting issues, contributing a
feature, etc.

### Building

See [BUILD.md](BUILD.md) for native dependencies and launch commands.
The packaged desktop uses Python and GTK3. Develop the
[Rust GTK4 prototype](crates/gui/README.md) in `crates/gui` and leave the
existing Python implementation unchanged when porting a workflow. Compare
the two interfaces with the same sample data on a test system.

### Before Submitting a Pull Request

Create a branch from `master`. Run the checks for your change from the
repository root. For the GTK4 prototype, test both the default build and
the optional `audit`, `stats` and `xdg` features.

```sh
cargo fmt --all -- --check
cargo test --locked -p fapolicy-gui --all-targets
cargo test --locked -p fapolicy-gui --all-targets --all-features
cargo clippy --locked -p fapolicy-gui --all-targets --all-features --no-deps -- -D warnings
```

[Rust CI](.github/workflows/rust.yml) also checks the whole workspace,
which needs the GTK4 development files even when you work on another crate.

```sh
cargo check --workspace --locked
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
```

For the combined Python and Rust checks, set up the Python environment
described in [BUILD.md](BUILD.md#python-requirements). Run formatting and
linting, then check that tests pass and Python coverage stays above 90%.

```bash
make format
make lint
make test
```

### Changelog updates

We use [towncrier](https://towncrier.readthedocs.io/en/stable/index.html) to generate a CHANGELOG for each release.

To include your change in the release notes please create a news article in the `news` directory.

Valid articles should be saved as `<PR>.<CATEGORY>.md` where `<PR>` is the pull request number and `<CATEGORY>` is one of:

- `fixed` - for bug fixes
- `added` - added a new feature
- `changed` - changed an existing feature
- `removed` - removed capability
- `packaging` - an RPM or dependency changes

PRs may be excluded from the documentation requirement if they fall into one of the following categories:

- `ci` - Continuous Integration changes do not need reported to users
- `documentation` - Documentation improvements do not usually need reported to users
- `release` - Release PRs do not need a news article

To exclude the news check on a PR label the PR with the category or tag PR title with a prefix + `:`, eg. `ci: Updated the build`.

### Getting Help
Feel free to ask a question or start a discussion in the [Discussion](https://github.com/ctc-oss/fapolicy-analyzer/discussions) section of this project.

### More Resources

As mentioned above, there is a dedicated [Development](https://github.com/ctc-oss/fapolicy-analyzer/wiki/Development) section on the wiki.

See the [Wiki](https://github.com/ctc-oss/fapolicy-analyzer/wiki) for more general resources.

The [fapolicyd](https://github.com/linux-application-whitelisting/fapolicyd) project.

## Reporting an issue

Give the issue a clear title and include the steps to reproduce it, what you
expected and what happened. Identify the desktop, distribution and version.
For GTK4 include `git rev-parse --short HEAD`, the Cargo command with its
features and the output of `pkg-config --modversion gtk4 pango`. Use sample
logs or remove private paths and account details from screenshots and logs.
