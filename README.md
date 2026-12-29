<div align="center">
  <h1><samp>File Access Policy Analyzer</samp></h1>


<p>
<a href="https://packages.fedoraproject.org/pkgs/fapolicy-analyzer/fapolicy-analyzer/"><img src="https://img.shields.io/fedora/v/fapolicy-analyzer?logo=fedora&label=Fedora&color=3c6eb4"></a>
<a href="https://github.com/ctc-oss/fapolicy-analyzer/releases"><img src="https://img.shields.io/github/v/release/ctc-oss/fapolicy-analyzer?color=4078c0&include_prereleases&label=GitHub&logo=github"></a>
<a href="https://copr.fedorainfracloud.org/coprs/ctc-oss/fapolicy-analyzer/"><img src="https://img.shields.io/badge/dynamic/json?color=B87333&logo=fedora&label=Copr&query=builds.latest.state&url=https%3A%2F%2Fcopr.fedorainfracloud.org%2Fapi_3%2Fpackage%3Fownername%3Dctc-oss%26projectname%3Dfapolicy-analyzer%26packagename%3Dfapolicy-analyzer%26with_latest_build%3DTrue"></a>
<img src="https://badgen.net/github/checks/ctc-oss/fapolicy-analyzer?label=CI&icon=github">
<a href="https://scan.coverity.com/projects/ctc-oss-fapolicy-analyzer"><img src="https://img.shields.io/coverity/scan/26261?label=Coverity"></a>
<img src="https://img.shields.io/github/license/ctc-oss/fapolicy-analyzer?color=3c6eb4&label=License">
</p>

<p>
<strong>Tools to assist with the configuration and management of <a href="https://github.com/linux-application-whitelisting/fapolicyd">fapolicyd</a></strong>
</p>

</div>

## Features

1. Rule editor with syntax highlighting, syntax validation, and policy linting
2. Trust database manager to synchronize what fapolicyd believes and what exists on disk
3. Log analyzer provides insight to help understand and tune fapolicyd runtime behavior
4. Disk access profiler to capture file access requests for an executing application
5. Configuration file editor for fapolicyd, with syntax validation and linting
6. DBUS based control of the fapolicyd daemon which is immune to bad policy lockout

See the [**User Guide**][1] for details.

## Building

The Policy Analyzer builds and runs with [**`uv`**](https://github.com/astral-sh/uv?tab=readme-ov-file#installation).

See [BUILD.md](BUILD.md) for environment setup and build instructions. 

## Installation

You can install the Policy Analyzer in one of the following ways

<details>

  <summary>From Fedora Packages</summary>

<a href="https://packages.fedoraproject.org/pkgs/fapolicy-analyzer/fapolicy-analyzer/"><img src="https://img.shields.io/fedora/v/fapolicy-analyzer?logo=fedora&label=Fedora&color=3c6eb4"></a>

This installation method is currently available for Fedora EPEL 8, EPEL 9, and Fedora 37 or later, including Rawhide.

```sh
dnf install fapolicy-analyzer
```

</details>

<details>

  <summary>From GitHub releases</summary>

[![GitHub latest release](https://shields.io/github/v/release/ctc-oss/fapolicy-analyzer?color=3c6eb4&display_name=tag&sort=semver&label=Stable&logo=github)](https://github.com/ctc-oss/fapolicy-analyzer/releases/latest)
[![GitHub Latest pre-release)](https://img.shields.io/github/v/release/ctc-oss/fapolicy-analyzer?color=3c6eb4&include_prereleases&label=Beta&logo=github)](https://github.com/ctc-oss/fapolicy-analyzer/releases)
![GitHub downloads](https://img.shields.io/github/downloads/ctc-oss/fapolicy-analyzer/total?color=3c6eb4&logo=github)

You can install the Policy Analyzer through the installers available in
the [latest release](https://github.com/ctc-oss/fapolicy-analyzer/releases). <br>
Choose an RPM from the latest Fedora stable, Rawhide, and EPEL builds. <br>

</details>

<details>

  <summary>From Fedora Copr</summary>

<a href="https://copr.fedorainfracloud.org/coprs/ctc-oss/fapolicy-analyzer/"><img src="https://img.shields.io/badge/dynamic/json?color=B87333&logo=fedora&label=Copr&query=builds.latest.state&url=https%3A%2F%2Fcopr.fedorainfracloud.org%2Fapi_3%2Fpackage%3Fownername%3Dctc-oss%26projectname%3Dfapolicy-analyzer%26packagename%3Dfapolicy-analyzer%26with_latest_build%3DTrue"></a>

The Copr repository contains the latest development builds and release builds prior to publishing to the Fedora
repositories.

Follow this method to install a prerelease package.

### Add Copr repository

Install the ctc-oss repo with

```sh
dnf install dnf-plugins-core
dnf copr enable ctc-oss/fapolicy-analyzer
```

### Copr Release builds

Releases packages of the Policy Analyzer are generally available from Copr a week before being available from Fedora.

The Policy Analyzer can be installed from the ctc-oss repository with the normal process

`dnf install fapolicy-analyzer`

### Copr pre-release builds

Pre-release packages of the Policy Analyzer for all targets are created using the latest commit to master.

Use the `dev` tag + the commit number from the `master` branch, for example

`dnf install fapolicy-analyzer-1.0.0~dev308`

will install the prerelease 1.0.0 version at the 308th commit on the master branch.

</details>

<details>

  <summary>From a containerized build environment</summary>

Follow this method only if you have cloned the GitHub repository and have Podman installed

- `make fc-rpm` to build a Rawhide RPM
- `make el-rpm` to build a RHEL 8 RPM

After a successful build the container will copy the RPMs into the host `/tmp` directory.

</details>


<details>

  <summary>From a local development environment</summary>

Follow this method only if you have installed all required build tools

`make run`

See [BUILD.md](BUILD.md) for required dependencies.

</details>

## fapolicyd

Compatible with v1.0+

The [![fapolicyd-badge](https://img.shields.io/github/labels/ctc-oss/fapolicy-analyzer/fapolicyd-feature?style=flat)][2]
label tracks support for specific [capability][3].

### Analyzing events

The default fapolicyd syslog format works without changing `fapolicyd.conf`.
Custom layouts can include `auid`, multiple `uid` and `gid` values, and separate
subject and object trust fields. The **All Events** view counts each record
once and includes decisions with missing identity or path fields. A partial
record is included in the imported total. Diagnostics give a sample of
reasons for rejected records. Audit counts cover events returned by libauparse.

RFC 3339 timestamps include an offset and support absolute time filters.
Traditional syslog dates lack a year and time zone. Their original text is
shown when browsing the entire log. Clear **Limit to the last** to include
records whose absolute time is unknown.

A recorded rule number is only a position within one policy. **Go To Rule**
requires a matching ruleset identity and a mapped rule. A request to reload
a policy alone cannot establish that the daemon used it.

## Getting Help

- See the [Known Issues](https://github.com/ctc-oss/fapolicy-analyzer/wiki/Known-Issues)
- Start a [Discussion](https://github.com/ctc-oss/fapolicy-analyzer/discussions)
- Create a new [Issue](https://github.com/ctc-oss/fapolicy-analyzer/issues)

## License

GPL v3

[1]: https://github.com/ctc-oss/fapolicy-analyzer/wiki/User-Guide

[2]: https://github.com/ctc-oss/fapolicy-analyzer/labels/fapolicyd-feature

[3]: https://github.com/linux-application-whitelisting/fapolicyd/blob/main/ChangeLog
