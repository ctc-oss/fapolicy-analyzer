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
Source2:       %{url}/releases/download/v%{version}/vendor-rs-%{version}.el9.tar.gz

BuildRequires: python3-devel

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
BuildRequires: openssl-devel

# Cargo resolves all workspace members, including optional and test dependencies.
# Include the RPM dependencies of the crates in Source2.
BuildRequires: rust-ariadne+default-devel
BuildRequires: rust-assert_matches+default-devel
BuildRequires: rust-bindgen+default-devel
BuildRequires: rust-bitflags1+default-devel
BuildRequires: rust-cc+default-devel
BuildRequires: rust-chrono+default-devel
BuildRequires: rust-clap+default-devel
BuildRequires: rust-clap+derive-devel
BuildRequires: rust-confy0.4+default-devel
BuildRequires: rust-digest0.10+default-devel
BuildRequires: rust-directories+default-devel
BuildRequires: rust-env_logger+default-devel
BuildRequires: rust-human-panic+default-devel
BuildRequires: rust-indoc+default-devel
BuildRequires: rust-is_executable+default-devel
BuildRequires: rust-libc+default-devel
BuildRequires: rust-log+default-devel
BuildRequires: rust-nom7+default-devel
BuildRequires: rust-notify+default-devel
BuildRequires: rust-pkg-config+default-devel
BuildRequires: rust-pyo3-log+default-devel
BuildRequires: rust-pyo3_0.29+abi3-py39-devel
BuildRequires: rust-pyo3_0.29+auto-initialize-devel
BuildRequires: rust-pyo3_0.29+default-devel
BuildRequires: rust-pyo3_0.29+extension-module-devel
BuildRequires: rust-pyo3_0.29+py-clone-devel
BuildRequires: rust-rayon+default-devel
BuildRequires: rust-serde+default-devel
BuildRequires: rust-serde+derive-devel
BuildRequires: rust-sha2_0.10+default-devel
BuildRequires: rust-similar2+default-devel
BuildRequires: rust-strip-ansi-escapes+default-devel
BuildRequires: rust-tempfile+default-devel
BuildRequires: rust-thiserror+default-devel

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
Requires:      webkit2gtk3
Requires:      mesa-dri-drivers

%description gui
GUI Tools to assist with the configuration and management of fapolicyd.
%endif

%prep
%autosetup -n %{name}
# Keep the Rust GTK4 preview out of Cargo resolution. The gui option controls the Python UI.
sed -i '/^[[:space:]]*"crates\/gui"/d' Cargo.toml
tar xzf %{SOURCE1}
tar xzf %{SOURCE2}
# Refuse a duplicate instead of silently shadowing a packaged source.
ln -s %{cargo_registry}/* vendor/
%cargo_prep -v vendor
# Packaged manifests and checksums differ from the crates.io lock.
rm -f Cargo.lock

scripts/build-info.py --os --time

%build
export RUSTFLAGS="%{build_rustflags}"
export CARGO_NET_OFFLINE=true
# lmdb-sys probes liblmdb.pc, while EL ships lmdb.pc.
ln -s "$(pkg-config --variable=pcfiledir lmdb)/lmdb.pc" .cargo/liblmdb.pc
export PKG_CONFIG_PATH="$PWD/.cargo${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
pkg-config --exists liblmdb
cargo generate-lockfile --offline
%{python3} scripts/srpm/epel_vendor.py el9 --verify %{cargo_registry}

%if %{with cli}
cargo build --frozen --release -p fapolicy-tools --bins
%endif

%if %{with gui}
pybabel compile -f -d locale -D fapolicy-analyzer
%{python3} help build
# EPEL 9 lacks maturin, so build the PyO3 extension directly.
cargo build --frozen --release -p fapolicy-pyo3 --features pyo3/extension-module,audit
%endif

%{cargo_license_summary}
%{cargo_license} > LICENSE.dependencies

%install

%if %{with cli}
install -D target/release/tdb %{buildroot}/%{_sbindir}/%{name}-cli-trust
install -D target/release/faprofiler %{buildroot}/%{_sbindir}/%{name}-cli-profiler
install -D target/release/rulec %{buildroot}/%{_sbindir}/%{name}-cli-rules
%endif

%if %{with gui}
site=%{buildroot}%{python3_sitearch}
info=$site/%{module}-%{module_version}.dist-info
mkdir -p "$info"
cp -a %{module} "$site/"
install -m 755 target/release/libfapolicy_pyo3.so "$site/%{module}/rust.abi3.so"
# importlib.metadata reads the installed version from this file.
printf '%%s: %%s\n' Metadata-Version 2.1 Name %{name} Version %{module_version} > "$info/METADATA"
%{python3} help install --dest %{buildroot}/%{_datadir}/help
install -D bin/%{name} %{buildroot}/%{_sbindir}/%{name}
install -D data/%{name}.8 -t %{buildroot}/%{_mandir}/man8/
install -D data/%{name}-cli-*.8 -t %{buildroot}/%{_mandir}/man8/
install -D data/config.toml -t %{buildroot}%{_sysconfdir}/%{name}/
desktop-file-install data/%{name}.desktop
find locale -name %{name}.mo -exec cp --parents -rv {} %{buildroot}/%{_datadir} \;
%find_lang %{name} --with-gnome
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
