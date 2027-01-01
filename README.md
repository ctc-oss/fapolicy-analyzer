<h1 align="center">
  <img src="doc/readme/banner.jpg" alt="File Access Policy Analyzer">
</h1>

<p align="center">
  <a href="https://packages.fedoraproject.org/pkgs/fapolicy-analyzer/fapolicy-analyzer/"><img alt="Fedora package" src="https://img.shields.io/fedora/v/fapolicy-analyzer?logo=fedora&label=Fedora&color=3c6eb4"></a>
  <a href="https://github.com/ctc-oss/fapolicy-analyzer/releases"><img alt="Latest GitHub release including prereleases" src="https://img.shields.io/github/v/release/ctc-oss/fapolicy-analyzer?color=4078c0&include_prereleases&label=GitHub&logo=github"></a>
  <a href="https://copr.fedorainfracloud.org/coprs/ctc-oss/fapolicy-analyzer/"><img alt="Copr build status" src="https://img.shields.io/badge/dynamic/json?color=B87333&logo=fedora&label=Copr&query=builds.latest.state&url=https%3A%2F%2Fcopr.fedorainfracloud.org%2Fapi_3%2Fpackage%3Fownername%3Dctc-oss%26projectname%3Dfapolicy-analyzer%26packagename%3Dfapolicy-analyzer%26with_latest_build%3DTrue"></a>
  <a href="https://github.com/ctc-oss/fapolicy-analyzer/actions"><img alt="CI status" src="https://badgen.net/github/checks/ctc-oss/fapolicy-analyzer?label=CI&icon=github"></a>
  <a href="https://scan.coverity.com/projects/ctc-oss-fapolicy-analyzer"><img alt="Coverity Scan" src="https://img.shields.io/coverity/scan/26261?label=Coverity"></a>
  <a href="LICENSE"><img alt="Repository license" src="https://img.shields.io/github/license/ctc-oss/fapolicy-analyzer?color=3c6eb4&label=License"></a>
</p>

<p align="center">
  <a href="#installation">Install</a> ·
  <a href="crates/gui/README.md">GTK4 prototype</a> ·
  <a href="https://github.com/ctc-oss/fapolicy-analyzer/wiki/User-Guide">Guide</a> ·
  <a href="https://ctc-oss.github.io/fapolicy-analyzer/">Website</a> ·
  <a href="BUILD.md">Build</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

**File Access Policy Analyzer** is a Linux desktop application for [fapolicyd].
Investigate denied requests, check which files are trusted, and review policy
changes before deploying them.

**The desktop is moving to Rust and GTK4 for fapolicy-analyzer 2.0.**
Version 1.6 will be the final release of the Python and GTK3 interface
shown below. [Build the GTK4 prototype](crates/gui/README.md) to compare
the same investigation in both interfaces.

<p align="center">
  <a href="doc/readme/events.png"><img width="365" src="doc/readme/events.png" alt="Event viewer showing the files requested by cat, including a denial for sample.txt"></a>
  <a href="doc/readme/rules.png"><img width="353" src="doc/readme/rules.png" alt="Rules Editor identifying an invalid permission on line 4 of 90-default.rules"></a>
</p>

In **By Identity**, **D** shows that `cat` was denied access to `sample.txt`.
The green **U** marks an unlisted file. The **Rules Editor** catches a typo
in the permission field, `opne` instead of `open`.

## Installation

<a href="https://packages.fedoraproject.org/pkgs/fapolicy-analyzer/fapolicy-analyzer/"><img alt="Fedora package" src="https://img.shields.io/fedora/v/fapolicy-analyzer?logo=fedora&label=Fedora&color=3c6eb4"></a>

On Fedora, install the Python desktop, command-line tools and user guide
with one command. On Enterprise Linux, enable the matching EPEL repository
first.

```sh
sudo dnf install fapolicy-analyzer
```

Before first launch, make sure `fapolicyd` is configured and has run at least
once to initialize its trust database. Open **File Access Policy Analyzer**
from the applications menu or run `fapolicy-analyzer` in a graphical session.
Follow the polkit authentication prompt.

For the command-line tools alone, install `fapolicy-analyzer-cli`.

<details>
<summary>GitHub releases</summary>

[![GitHub latest release](https://shields.io/github/v/release/ctc-oss/fapolicy-analyzer?color=3c6eb4&display_name=tag&sort=semver&label=Stable&logo=github)](https://github.com/ctc-oss/fapolicy-analyzer/releases/latest)
[![Latest release including prereleases](https://img.shields.io/github/v/release/ctc-oss/fapolicy-analyzer?color=3c6eb4&include_prereleases&label=Beta&logo=github)](https://github.com/ctc-oss/fapolicy-analyzer/releases)
![GitHub downloads](https://img.shields.io/github/downloads/ctc-oss/fapolicy-analyzer/total?color=3c6eb4&logo=github)

Choose the [latest stable release] or browse [all releases] for prereleases.
The Beta badge includes stable releases, so the two versions can match.

Download the binary RPMs for `fapolicy-analyzer`, `fapolicy-analyzer-gui` and
`fapolicy-analyzer-cli` into an empty directory. Choose the same version,
distribution and architecture for all three. Install them together from that
directory.

```sh
sudo dnf install ./*.rpm
```

</details>

<details>
<summary>Development builds from Fedora Copr</summary>

<a href="https://copr.fedorainfracloud.org/coprs/ctc-oss/fapolicy-analyzer/"><img alt="Copr build status" src="https://img.shields.io/badge/dynamic/json?color=B87333&logo=fedora&label=Copr&query=builds.latest.state&url=https%3A%2F%2Fcopr.fedorainfracloud.org%2Fapi_3%2Fpackage%3Fownername%3Dctc-oss%26projectname%3Dfapolicy-analyzer%26packagename%3Dfapolicy-analyzer%26with_latest_build%3DTrue"></a>

Check the [Copr builds] for your distribution before enabling the repository.
Use a test host to evaluate development packages.

```sh
sudo dnf install dnf-plugins-core
sudo dnf copr enable ctc-oss/fapolicy-analyzer
sudo dnf install fapolicy-analyzer
```

</details>

## Features

- **Investigate events.** Open a debug log, syslog or Linux Audit records.
  Search individual decisions in **All Events** or follow users, programs and
  files in **By Identity**.
- **Inspect trust.** Compare recorded sizes and digests with files on disk.
  Review missing or changed files and choose where to store local trust entries.
- **Edit policy.** Review rules in evaluation order with syntax highlighting
  and lint checks. Validate rule files, the daemon configuration and the
  trust filter before staging edits.
- **Review and deploy.** Save a draft as a session, reopen it later and compare
  pending changes with the files on disk. **Deploy** applies changes from
  all tools. Confirm within 30 seconds or the Analyzer requests a rollback.
- **Manage the daemon.** Check service status and start or stop `fapolicyd`
  over D-Bus when authorized.
- **Profile a program.** Capture its file access requests and open the results
  in the event viewer.

> [!WARNING]
> Run the profiler on an isolated test system. It temporarily runs `fapolicyd`
> in permissive mode across the host. Other programs can access files that the
> policy would normally block.

## fapolicyd

The installed daemon version determines which rules and log fields you can
use. See the [upstream changelog] for daemon changes. The
[![fapolicyd-feature](https://img.shields.io/github/labels/ctc-oss/fapolicy-analyzer/fapolicyd-feature?style=flat)][features]
label tracks support in the Analyzer.

### Analyzing events

The default `fapolicyd` syslog format works without changes. The Analyzer also
reads custom layouts with `auid`, multiple `uid` and `gid` values, and separate
subject and object trust fields.

- **Missing filename in Audit Log?** Linux Audit needs at least one loaded
  audit rule for complete `fapolicyd` events. A `deny_audit` policy rule alone
  does not supply it. See [upstream troubleshooting].
- **Missing older events?** Clear **Limit to the last** to include records
  without an absolute time. Traditional syslog timestamps omit the year and
  time zone. RFC 3339 timestamps with an offset support time filtering.
- **Unexpected counts?** **All Events** counts each imported record once,
  including records missing an identity or path. **Import details** shows
  sample diagnostics. Audit counts cover events returned by `libauparse`.
- **Go To Rule disabled?** Rule numbers belong to a specific policy.
  Navigation requires a verified policy match and a mapped rule. Requesting
  a reload alone cannot establish which policy the daemon used.

## Building

Install the [build dependencies](BUILD.md) for the interface you want to
try. Run these commands from the repository root on a test system.

| Desktop | Launch command | Rust integration |
| --- | --- | --- |
| Python and GTK3 | `make run` | PyO3 bindings built with Maturin |
| Rust and GTK4 prototype | `cargo run --locked -p fapolicy-gui` | Calls the shared Rust libraries directly |

The [prototype guide](crates/gui/README.md) explains how to enable Audit Log,
try a sample log and keep recovery files separate. Both applications can
change the host's policy.

The [RPM build matrix](.github/rpm-matrix.json) covers Fedora 43 through 46
and EPEL 9 and 10. The `fapolicy-analyzer-gui` RPM still ships the Python
desktop with **Audit Log** enabled and **Cache Stats** disabled. Cargo uses
the same name for the GTK4 executable. Check [Fedora Packages] for published
versions.

## Getting Help

- Open **Help > User Guide** or read the [online guide].
- Check [open issues] or [start a discussion] for help with a configuration.
- [Report a problem] with the interface, version, distribution and steps to
  reproduce it. For GTK4 include the Git revision and Cargo features. Remove
  sensitive paths and account details from logs and screenshots before sharing.

## License

Both desktop interfaces and the command-line tools use [GPL-3.0-or-later](LICENSE).
The shared Rust libraries, including the PyO3 bindings, use
[MPL-2.0](https://www.mozilla.org/MPL/2.0/). See the [crate manifests](crates)
for individual declarations.

[fapolicyd]: https://github.com/linux-application-whitelisting/fapolicyd
[latest stable release]: https://github.com/ctc-oss/fapolicy-analyzer/releases/latest
[all releases]: https://github.com/ctc-oss/fapolicy-analyzer/releases
[Copr builds]: https://copr.fedorainfracloud.org/coprs/ctc-oss/fapolicy-analyzer/builds/
[upstream changelog]: https://github.com/linux-application-whitelisting/fapolicyd/blob/main/ChangeLog
[features]: https://github.com/ctc-oss/fapolicy-analyzer/labels/fapolicyd-feature
[upstream troubleshooting]: https://github.com/linux-application-whitelisting/fapolicyd#troubleshooting
[Fedora Packages]: https://packages.fedoraproject.org/pkgs/fapolicy-analyzer/fapolicy-analyzer/
[online guide]: https://github.com/ctc-oss/fapolicy-analyzer/wiki/User-Guide
[open issues]: https://github.com/ctc-oss/fapolicy-analyzer/issues
[start a discussion]: https://github.com/ctc-oss/fapolicy-analyzer/discussions
[report a problem]: https://github.com/ctc-oss/fapolicy-analyzer/issues/new/choose
