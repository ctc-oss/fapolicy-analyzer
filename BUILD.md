Building
===

The build of fapolicy-analyzer and its command line utilities uses Maturin and uv.

## Minimal Build Environment
1. Install uv - `pip install uv`
2. Install maturin - `uv tool install maturin`
3. Build fapolicy-analyzer - `uv run maturin develop`
4. Launch fapolicy-analyzer - `uv run gui`

The project Makefile has a number of command combinations for common operations.

## Python Requirements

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

The minimum supported Rust version is 1.88. CI checks the locked workspace on
1.88 and runs formatting, Clippy and tests on stable Rust. Keep `Cargo.lock` and
`uv.lock` in version control when updating dependencies. Fedora RPM builds use
the distribution's packaged Rust crates. Only EPEL builds use a crate archive
generated from `Cargo.lock`.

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

The three specs share the application and help archives. Fedora uses
`%cargo_generate_buildrequires` to request Rust dependencies from the system
repositories and builds offline. Keep the updates repository enabled on
Fedora 43 and 44. A missing crate fails the build. Get explicit approval
before vendoring any Rust crates for Fedora. Fedora 46 currently uses the Rawhide
COPR chroot. Fedora 43 remains a compatibility target after end of life.

The EPEL jobs share a separate Rust archive. EPEL 9 builds the PyO3 extension
directly with Cargo. EPEL 10 and Fedora use Maturin. Each target rebuilds
its own SRPM and checks the resulting packages in a clean container.

COPR submissions require `COPR_CONFIG` and a push to `master`, a `release/*`
branch or a release tag. The optional Coverity scan on `master` uses
`COVERITY_SCAN_EMAIL` and `COVERITY_SCAN_TOKEN`.

## System Dependencies

### Build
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

### Run tests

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
