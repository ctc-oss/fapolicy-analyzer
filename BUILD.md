Building
===

Choose the desktop or tools you want to build. The source tree includes
both interfaces while the Fedora and EPEL packages ship Python and GTK3.

## Minimal Build Environment

Install [Rust](#rust-requirements) and the [native dependencies](#system-dependencies)
for your target, then work from the repository root.

| Target | Command | Result |
| --- | --- | --- |
| Python GTK3 desktop | `make run` | Builds the PyO3 extension and launches the Python GUI with `uv` |
| Rust GTK4 prototype | `cargo build --locked -p fapolicy-gui` | Builds `fapolicy-analyzer-gui` |
| Command-line tools | `cargo build --locked -p fapolicy-tools --bins` | Builds `tdb`, `rulec` and `faprofiler` |

Cargo writes debug binaries to `target/debug/` by default. Use `--release`
for optimized binaries in `target/release/`. The GTK4 desktop and CLI use
Cargo directly. Only the Python desktop needs `uv` and Maturin.

## Rust GTK4 prototype

The [GUI crate](crates/gui/Cargo.toml) pins gtk4-rs `0.11.5` with `v4_12`.
Check for GTK 4.12 or later **and** Pango 1.50 or later. The first two
commands exit successfully without output when the versions are sufficient.

```sh
pkg-config --atleast-version=4.12 gtk4
pkg-config --atleast-version=1.50 pango
pkg-config --modversion gtk4 pango
cargo run --locked -p fapolicy-gui -- --help
```

The help command works without a display or an initialized trust database.
To open a window on a test system, run `cargo run --locked -p fapolicy-gui`.
Add `--features audit` for **Audit Log**. See the [prototype guide](crates/gui/README.md)
for startup requirements, optional features, session recovery and a sample log.

| System checked | GTK | Pango | With the locked bindings |
| --- | --- | --- | --- |
| EL 10.3 | 4.16.7 | 1.54.0 | Meets both requirements |
| EL 9.9 | 4.12.3 | 1.48.7 | Pango is too old |

The GTK feature chain enables `pango/v1_50` even with the GUI's default
features. The workspace uses the system Pango library and unmodified
bindings. On EL9 use the packaged Python desktop or build the prototype in
an environment with compatible libraries. The RPM build matrix tests the
packaged application separately.

## Python Requirements

Install `uv` and the GTK3 dependencies. `make build` uses Maturin to build
the extension. `make run` includes the `pypiui` dependency group for the
Python GTK bindings. Use `make run2` if those bindings are already available
in the environment.

The minimum supported Python version is 3.9. The [Python workflow](.github/workflows/python.yml)
tests every CPython minor from 3.9 (RHEL 9.9) through 3.15 (Fedora Rawhide).
Update the matrix when the default interpreter on either distribution changes.

To reproduce a matrix job on Ubuntu 24.04, install the
[native packages](.github/actions/install-deps/action.yml) including the GTK
dependencies, generate the `es_ES.UTF-8` locale and select the minor to test.

```sh
uv sync --locked --dev --group pypiui --managed-python --python 3.15
xvfb-run -a .venv/bin/python -m pytest -q --cov=fapolicy_analyzer fapolicy_analyzer/tests/
```

The sync step builds the PyO3 extension with Maturin. Use the environment's
interpreter directly to keep the optional GTK 3 bindings installed for the test run.

See the [pyproject.toml](pyproject.toml) for project dependencies.

## Rust Requirements

Use Rust **1.97.1** to reproduce the locked workspace check in
[Rust CI](.github/workflows/rust.yml). The GUI crate declares Rust 1.92 as
its minimum. CI runs formatting, Clippy and tests on stable Rust. Keep
`Cargo.lock` and `uv.lock` in version control when updating dependencies.
Fedora RPM builds use the distribution's packaged Rust crates. Only EPEL
builds use a crate archive generated from `Cargo.lock`.

See the Cargo.toml files in each individual [crate](crates) for detailed Rust dependencies.

## Release builds

The [release workflow](.github/workflows/release.yml) runs on a `v*` tag.
The release tag must match the version in each spec below and exist on the
upstream wiki. The PDF and packaged HTML guide use the same wiki revision.
One job creates the draft release with all three specs, the guide, CLI tools
and RPM artifacts.

[Packaging CI](.github/workflows/rpm.yml) selects each target's spec from
[the build matrix](.github/rpm-matrix.json).

| Target | Spec |
| --- | --- |
| Fedora 46, 45, 44 and 43 | [fapolicy-analyzer.spec](fapolicy-analyzer.spec) |
| EPEL 9 | [scripts/srpm/fapolicy-analyzer.el9.spec](scripts/srpm/fapolicy-analyzer.el9.spec) |
| EPEL 10 | [scripts/srpm/fapolicy-analyzer.el10.spec](scripts/srpm/fapolicy-analyzer.el10.spec) |

During `%prep` all three specs remove the `crates/gui` workspace member
from the build copy of `Cargo.toml` before Cargo resolves dependencies.
The `gui` build option still controls the Python desktop. The
`fapolicy-analyzer-gui` RPM contains that desktop, while the Cargo binary
of the same name is available only from source.

The three specs share the application and help archives. Fedora uses
`%cargo_generate_buildrequires` to request Rust dependencies from the system
repositories and builds offline. Keep the updates repository enabled on
Fedora 43 and 44. A missing crate fails the build. Get explicit approval
before vendoring any Rust crates for Fedora. Fedora 46 currently uses the Rawhide
COPR chroot. Fedora 43 remains a compatibility target after end of life.

The EPEL specs use short RPM names such as `rust-clap+derive-devel`.
Keep `+default` when the crate uses its default features so DNF also pulls
their dependencies. EL10 uses short `crate(name/feature)` requirements for
confy and PyO3 because Rocky and Stream package them under different names.
EPEL 9 builds the PyO3 extension directly with Cargo. EPEL 10 and Fedora use
Maturin. Each target rebuilds its own SRPM and checks the resulting packages
in a clean container.

### EPEL Rust dependencies

Use EPEL 9 as the baseline when changing Cargo requirements. Check EPEL 10
independently. To prepare both Source2 archives on a machine with Cargo,
GNU tar, gzip and Python 3.11+ (or Python 3.9+ with tomli), run from the
repository root with the version from the specs.

```sh
python3 -m unittest discover -s scripts/srpm
scripts/srpm/vendor-rs.sh 1.5.1 dist
```

The temporary Cargo vendor directory covers the full workspace, including
the prototype, using the upstream lock. The two
`vendor-rs-<version>.elN.tar.gz` files contain only the reviewed fallbacks in
[epel_vendor.py](scripts/srpm/epel_vendor.py). Both include dbus, libdbus-sys,
lmdb and lmdb-sys. EL10 also includes pyo3-log. The script drops the staged
dbus manifest's Windows-only dependency and the C source trees for D-Bus
and LMDB. Both native libraries must come from the distribution.

The RPM build combines these archives with installed registry sources.
It generates a local lock offline because RPMs can patch manifests and
provide different versions and checksums. The checkout's lock stays intact.
The build prints the selected RPM and fallback versions and uses `--frozen`
for compilation. It fails on missing crate sources or unused fallbacks.

When the workspace or repositories change, run these checks.

1. Run `cargo2rpm --path Cargo.toml buildrequires --with-check --all-features`
   in the RPM build tree after `%prep`. Running it in the original checkout
   would include GTK4 dependencies outside the RPM build. Use DNF to match
   the generated version ranges and features to the short package names
   in each EPEL spec.
   Compare the selected source and feature RPMs on every target. Keep the
   full version range wherever shortening it would lose a required package.
   Include `pyo3/extension-module` and the dependencies of any fallbacks.
   Cargo resolves test and optional dependencies even for release builds.
2. In each target with EPEL and CRB enabled, run
   `python3 scripts/srpm/epel_vendor.py el9 --check-repos` or the EL10
   equivalent. A newly available compatible RPM triggers a review. Remove
   its fallback, add the corresponding BuildRequires and recheck the graph.
   A new gap requires an explicit lock version and capability range.
3. Rebuild both SRPMs in clean environments with documentation installed.
   Inspect the printed crate lists, license inventory and runtime checks.
   Keep both the Stream CI target and the Rocky release in mind when their
   EPEL 10 repositories differ.

COPR submissions require `COPR_CONFIG` and a push to `master`, a `release/*`
branch or a release tag. The optional Coverity scan on `master` uses
`COVERITY_SCAN_EMAIL` and `COVERITY_SCAN_TOKEN`.

## System Dependencies

### Rust builds

The shared backend needs a C toolchain, pkg-config, libclang, D-Bus,
OpenSSL and the audit and auparse development libraries. These last two
are required even when the **Audit Log** menu is disabled. Add the GTK4
development files for `fapolicy-gui` and for workspace-wide checks.

On Fedora or EL10 with the development repositories enabled, install
the native prerequisites for the Rust GUI and tools.

```sh
sudo dnf install gcc gcc-c++ make pkgconf-pkg-config clang clang-libs \
  dbus-devel audit-libs-devel openssl-devel gtk4-devel pango-devel gettext-devel
```

On Ubuntu 24.04 the [CI setup](.github/actions/install-deps/action.yml)
uses the following packages for the Rust workspace, including the PyO3 crate.

```sh
sudo apt-get install build-essential python3-dev pkg-config libclang-dev \
  libdbus-1-dev libssl-dev libaudit-dev libauparse-dev libgtk-4-dev
```

### Python desktop and packaging
- uv
- maturin
- python3-devel
- python3-setuptools
- python3-setuptools-rust
- python3-pip
- python3-wheel
- python3-babel
- dbus-devel
- gettext
- itstool
- desktop-file-utils
- clang
- audit-libs-devel
- lmdb-devel
- openssl-devel

### Python desktop tests

- python3-gobject
- python3-configargparse
- python3-more-itertools
- python3-rx (provides `reactivex`)
- python3-tomli
- gtk3
- gtksourceview3
- gnome-icon-theme

### Build docs

- gettext
