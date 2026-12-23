%bcond_without cli
%bcond_without gui

Summary:       File Access Policy Analyzer
Name:          fapolicy-analyzer
Version:       1.5.1
Release:       1%{?dist}

SourceLicense: GPL-3.0-or-later
# (MIT OR Apache-2.0) AND Unicode-DFS-2016
# 0BSD OR MIT OR Apache-2.0
# Apache-2.0
# Apache-2.0 OR MIT
# Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT
# CC0-1.0
# GPL-3.0-or-later
# ISC
# MIT
# MIT OR Apache-2.0
# MIT OR X11 OR Apache-2.0
# MIT OR Zlib OR Apache-2.0
# MPL-2.0
# Unlicense OR MIT
License:       %{shrink:
    GPL-3.0-or-later AND
    Apache-2.0 AND
    CC0-1.0 AND
    ISC AND
    MIT AND
    MPL-2.0 AND
    Unicode-DFS-2016 AND
    (0BSD OR MIT OR Apache-2.0) AND
    (Apache-2.0 OR MIT) AND
    (Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT) AND
    (MIT OR X11 OR Apache-2.0) AND
    (MIT OR Zlib OR Apache-2.0) AND
    (Unlicense OR MIT)
    }

URL:           https://github.com/ctc-oss/fapolicy-analyzer
Source0:       %{url}/releases/download/v%{version}/%{name}-%{version}.tar.gz

# vendored documentation sources, used to generate help docs
Source1:       %{url}/releases/download/v%{version}/vendor-docs-%{version}.tar.gz

# Only reviewed gaps in the EPEL registry
Source2:       %{url}/releases/download/v%{version}/vendor-rs-%{version}.el10.tar.gz

BuildRequires: python3-devel
BuildRequires: python3dist(pip)
BuildRequires: maturin

BuildRequires: babel
BuildRequires: gettext
BuildRequires: itstool
BuildRequires: desktop-file-utils

BuildRequires: cargo-rpm-macros
BuildRequires: clang
BuildRequires: gcc
BuildRequires: pkgconfig
BuildRequires: audit-libs-devel
BuildRequires: dbus-devel
BuildRequires: lmdb-devel

# Cargo resolves all workspace members, including optional and test dependencies.
# Include the RPM dependencies of the crates in Source2.
BuildRequires: (crate(arc-swap/default) >= 1.0.0 with crate(arc-swap/default) < 2.0.0~)
BuildRequires: (crate(ariadne/default) >= 0.4.0 with crate(ariadne/default) < 0.5.0~)
BuildRequires: (crate(assert_matches/default) >= 1.5.0 with crate(assert_matches/default) < 2.0.0~)
BuildRequires: (crate(bitflags/default) >= 1.0.0 with crate(bitflags/default) < 2.0.0~)
BuildRequires: (crate(cc/default) >= 1.0.0 with crate(cc/default) < 2.0.0~)
BuildRequires: (crate(chrono/default) >= 0.4.0 with crate(chrono/default) < 0.5.0~)
BuildRequires: (crate(clap/default) >= 4.5.0 with crate(clap/default) < 5.0.0~)
BuildRequires: (crate(clap/derive) >= 4.5.0 with crate(clap/derive) < 5.0.0~)
BuildRequires: (crate(confy/default) >= 0.4.0 with crate(confy/default) < 0.5.0~)
BuildRequires: (crate(digest/default) >= 0.10.0 with crate(digest/default) < 0.11.0~)
BuildRequires: (crate(directories/default) >= 6.0.0 with crate(directories/default) < 7.0.0~)
BuildRequires: (crate(env_logger/default) >= 0.11.0 with crate(env_logger/default) < 0.12.0~)
BuildRequires: (crate(human-panic/default) >= 2.0.0 with crate(human-panic/default) < 3.0.0~)
BuildRequires: (crate(indoc/default) >= 2.0.0 with crate(indoc/default) < 3.0.0~)
BuildRequires: (crate(is_executable/default) >= 1.0.0 with crate(is_executable/default) < 2.0.0~)
BuildRequires: (crate(libc/default) >= 0.2.66 with crate(libc/default) < 0.3.0~)
BuildRequires: (crate(log/default) >= 0.4.0 with crate(log/default) < 0.5.0~)
BuildRequires: (crate(log/std) >= 0.4.21 with crate(log/std) < 0.5.0~)
BuildRequires: (crate(nom/default) >= 7.1.0 with crate(nom/default) < 8.0.0~)
BuildRequires: (crate(notify/default) >= 8.1.0 with crate(notify/default) < 9.0.0~)
BuildRequires: (crate(pkg-config/default) >= 0.3.0 with crate(pkg-config/default) < 0.4.0~)
BuildRequires: (crate(pyo3/abi3-py39) >= 0.29.0 with crate(pyo3/abi3-py39) < 0.30.0~)
BuildRequires: (crate(pyo3/auto-initialize) >= 0.29.0 with crate(pyo3/auto-initialize) < 0.30.0~)
BuildRequires: (crate(pyo3/default) >= 0.29.0 with crate(pyo3/default) < 0.30.0~)
BuildRequires: (crate(pyo3/extension-module) >= 0.29.0 with crate(pyo3/extension-module) < 0.30.0~)
BuildRequires: (crate(pyo3/py-clone) >= 0.29.0 with crate(pyo3/py-clone) < 0.30.0~)
BuildRequires: (crate(rayon/default) >= 1.5.0 with crate(rayon/default) < 2.0.0~)
BuildRequires: (crate(serde/default) >= 1.0.0 with crate(serde/default) < 2.0.0~)
BuildRequires: (crate(serde/derive) >= 1.0.0 with crate(serde/derive) < 2.0.0~)
BuildRequires: (crate(sha2/default) >= 0.10.0 with crate(sha2/default) < 0.11.0~)
BuildRequires: (crate(similar/default) >= 2.1.0 with crate(similar/default) < 3.0.0~)
BuildRequires: (crate(strip-ansi-escapes/default) >= 0.2.0 with crate(strip-ansi-escapes/default) < 0.3.0~)
BuildRequires: (crate(tempfile/default) >= 3.3.0 with crate(tempfile/default) < 4.0.0~)
BuildRequires: (crate(thiserror/default) >= 2.0.0 with crate(thiserror/default) < 3.0.0~)
BuildRequires: crate(bindgen/default) >= 0.63.0

%global module          fapolicy_analyzer

# pep440 versions handle dev and rc differently, so we call them out explicitly here
%global module_version  %{lua: v = string.gsub(rpm.expand("%{?version}"), "~dev", ".dev"); \
                               v = string.gsub(v, "~rc",  "rc"); print(v) }

%if %{with cli}
Requires:      %{name}-cli
%endif
%if %{with gui}
Requires:      %{name}-gui
%endif

%description
Tools to assist with the configuration and management of fapolicyd.

%if %{with cli}
%package cli
Summary:       File Access Policy Analyzer CLI

%description cli
CLI Tools to assist with the configuration and management of fapolicyd.
%endif

%if %{with gui}
%package gui
Summary:       File Access Policy Analyzer GUI

Requires:      python3
Requires:      python3-gobject
Requires:      python3-configargparse
Requires:      python3-more-itertools
Requires:      python3-tomli
Requires:      python3-matplotlib-gtk3
Requires:      python3dist(reactivex)

Requires:      gtk3
Requires:      gtksourceview3
Requires:      gnome-icon-theme

# runtime required for rendering user guide
Requires:      webkit2gtk4.1
Requires:      mesa-dri-drivers

%description gui
GUI Tools to assist with the configuration and management of fapolicyd.
%endif

%prep
%autosetup -n %{name}
tar xzf %{SOURCE1}
tar xzf %{SOURCE2}
# Refuse a duplicate instead of silently shadowing a packaged source.
ln -s %{cargo_registry}/* vendor/
%cargo_prep -v vendor
# Packaged manifests and checksums differ from the crates.io lock.
rm -f Cargo.lock

scripts/version.py --patch --toml pyproject.toml --version %{module_version}
scripts/build-info.py --os --time

%build
export RUSTFLAGS="%{build_rustflags}"
export CARGO_NET_OFFLINE=true
# lmdb-sys probes liblmdb.pc, while EL ships lmdb.pc.
ln -s "$(pkg-config --variable=pcfiledir lmdb)/lmdb.pc" .cargo/liblmdb.pc
export PKG_CONFIG_PATH="$PWD/.cargo${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
pkg-config --exists liblmdb
cargo generate-lockfile --offline
%{python3} scripts/srpm/epel_vendor.py el10 --verify %{cargo_registry}

%if %{with cli}
cargo build --frozen --release -p fapolicy-tools --bins --features pretty
%endif

%if %{with gui}
pybabel compile -f -d locale -D fapolicy-analyzer
%{python3} help build
maturin build --frozen --release --skip-auditwheel -o dist
%endif

%if %{with cli}
%{cargo_license_summary -f fapolicy-tools/pretty}
%{cargo_license -f fapolicy-tools/pretty} > LICENSE.dependencies
%else
%{cargo_license_summary}
%{cargo_license} > LICENSE.dependencies
%endif

%install

%if %{with cli}
install -D target/release/tdb %{buildroot}/%{_sbindir}/%{name}-cli-trust
install -D target/release/faprofiler %{buildroot}/%{_sbindir}/%{name}-cli-profiler
install -D target/release/rulec %{buildroot}/%{_sbindir}/%{name}-cli-rules
%endif

%if %{with gui}
wheel=$(basename dist/*.whl)
%{py3_install_wheel $wheel}
# Maturin omits generated files listed in .gitignore.
install -m 644 %{module}/resources/build-info.json %{buildroot}%{python3_sitearch}/%{module}/resources/
%{python3} help install --dest %{buildroot}/%{_datadir}/help
install -D bin/%{name} %{buildroot}/%{_sbindir}/%{name}
install -D data/%{name}.8 -t %{buildroot}/%{_mandir}/man8/
install -D data/%{name}-cli-*.8 -t %{buildroot}/%{_mandir}/man8/
install -D data/config.toml -t %{buildroot}%{_sysconfdir}/%{name}/
desktop-file-install data/%{name}.desktop
find locale -name %{name}.mo -exec cp --parents -rv {} %{buildroot}/%{_datadir} \;
%find_lang %{name} --with-gnome

# remove gui entrypoint
rm %{buildroot}/%{_bindir}/gui
%endif

%check
%if %{with gui}
desktop-file-validate %{buildroot}/%{_datadir}/applications/%{name}.desktop
%endif

%if %{with cli}
%files cli
%attr(755,root,root) %{_sbindir}/%{name}-cli-trust
%attr(755,root,root) %{_sbindir}/%{name}-cli-profiler
%attr(755,root,root) %{_sbindir}/%{name}-cli-rules
%endif

%if %{with gui}
%files gui
%{python3_sitearch}/%{module}
%{python3_sitearch}/%{module}-%{module_version}*
%attr(755,root,root) %{_sbindir}/%{name}
%attr(644,root,root) %{_mandir}/man8/%{name}.8*
%attr(644,root,root) %{_mandir}/man8/%{name}-cli-*.8*
%attr(755,root,root) %{_datadir}/applications/%{name}.desktop
%config(noreplace) %attr(644,root,root) %{_sysconfdir}/%{name}/config.toml
%ghost %attr(640,root,root) %verify(not md5 size mtime) %{_localstatedir}/log/%{name}/%{name}.log

%files -f %{name}.lang
%else
%files
%endif
%doc scripts/srpm/README
%license LICENSE
%license LICENSE.dependencies

%changelog
* Sat Jan 31 2026 John Wass <jwass3@gmail.com> 1.5.1-1
- New release
