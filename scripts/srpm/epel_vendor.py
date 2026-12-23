#!/usr/bin/env python3
# Copyright Concurrent Technologies Corporation 2026
# SPDX-License-Identifier: GPL-3.0-or-later

"""Stage reviewed EPEL gaps and flag newly packaged alternatives in CI."""

import argparse
import hashlib
import json
import shutil
import subprocess
from pathlib import Path

CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"

# (crate, locked version, minimum, exclusive upper bound) for the default feature.
# Keep the two native bindings with their parent until EPEL supplies them.
COMMON = (
    ("dbus", "0.9.12", "0.9.0", "0.10.0"),
    ("libdbus-sys", "0.2.7", "0.2.7", "0.3.0"),
    ("lmdb", "0.8.0", "0.8.0", "0.9.0"),
    ("lmdb-sys", "0.8.0", "0.8.0", "0.9.0"),
)
GAPS = {
    "el9": COMMON,
    "el10": COMMON + (("pyo3-log", "0.13.5", "0.13.0", "0.14.0"),),
}


def check_repos(target):
    # Use the same enabled repositories as dnf builddep, including compat RPMs.
    import dnf
    import rpm

    with dnf.Base() as base:
        # Load distribution variables such as Rocky rltype and CentOS stream.
        base.conf.substitutions.update_from_etc(base.conf.installroot)
        base.read_all_repos()
        for repo in base.repos.iter_enabled():
            repo.skip_if_unavailable = False
        base.fill_sack(load_system_repo=False)
        packages = base.sack.query().available()
        if not packages.filter(reponame="epel", provides="crate(pyo3/abi3-py39)"):
            raise SystemExit("Missing EPEL metadata or required PyO3 capability")
        found = []
        for name, version, lower, upper in GAPS[target]:
            capability = f"crate({name}/default)"
            for pkg in packages.filter(provides=capability):
                for item in pkg.provides:
                    key, op, value = str(item).partition(" = ")
                    if key == capability and op:
                        offered = ("0", value, "")
                        if (
                            rpm.labelCompare(offered, ("0", lower, "")) >= 0
                            and rpm.labelCompare(offered, ("0", upper + "~", "")) < 0
                        ):
                            found.append(f"{item} from {pkg}")
            print(f"{target} fallback {name} {version}, requires {capability} >= {lower}, < {upper}")
        if found:
            raise SystemExit("Review EPEL BuildRequires and remove redundant fallbacks:\n" + "\n".join(sorted(found)))


def stage(target, sources, destination, lock_path):
    # Archive preparation runs on Ubuntu. The EL9 repository check needs no TOML parser.
    try:
        import tomllib
    except ImportError:
        import tomli as tomllib

    with lock_path.open("rb") as stream:
        packages = tomllib.load(stream)["package"]
    locked = {(p["name"], p["version"], p["source"]): p["checksum"] for p in packages if p.get("source") == CRATES_IO}
    destination.mkdir()
    for name, version, _, _ in GAPS[target]:
        key = (name, version, CRATES_IO)
        if key not in locked:
            raise ValueError(f"Review {target} fallback {name} {version} against Cargo.lock")
        directory = f"{name}-{version}"
        crate = destination / directory
        shutil.copytree(sources / directory, crate)
        checksums = crate / ".cargo-checksum.json"
        hashes = json.loads(checksums.read_text())
        if hashes["package"] != locked[key]:
            raise ValueError(f"Unexpected package checksum for {directory}")
        if name == "dbus":
            # Cargo resolves target dependencies even on Linux. Keep only the
            # Linux graph in the staged copy and leave all Rust sources intact.
            manifest = crate / "Cargo.toml"
            original = manifest.read_bytes()
            if hashlib.sha256(original).hexdigest() != hashes["files"]["Cargo.toml"]:
                raise ValueError("Unexpected dbus manifest checksum")
            section = b'[target."cfg(windows)".dependencies.windows-sys]\n'
            before, marker, after = original.partition(section)
            if not marker or tomllib.loads(after.decode()) != {
                "version": "0.61.0",
                "features": ["Win32_Networking_WinSock"],
            }:
                raise ValueError("Review the dbus Windows dependency")
            manifest.write_bytes(before.rstrip() + b"\n")
            hashes["files"]["Cargo.toml"] = hashlib.sha256(manifest.read_bytes()).hexdigest()
        # The specs require system libdbus and LMDB. Exclude the upstream
        # fallback C source trees so accidental static builds fail.
        bundled = {"libdbus-sys": "vendor", "lmdb-sys": "lmdb"}.get(name)
        if bundled:
            shutil.rmtree(crate / bundled)
            hashes["files"] = {k: v for k, v in hashes["files"].items() if not k.startswith(bundled + "/")}
        checksums.write_text(json.dumps(hashes, sort_keys=True))
        print(f"{target} vendor {directory} {locked[key]}")


def verify(target, registry):
    """Account for every external crate in the resolved, target-local lock."""
    graph = json.loads(
        subprocess.check_output(["cargo", "metadata", "--all-features", "--frozen", "--format-version", "1"])
    )
    vendor = Path("vendor").resolve()
    expected = {f"{name}-{version}" for name, version, _, _ in GAPS[target]}
    contents = {p.name for p in vendor.iterdir() if not p.is_symlink()}
    if contents != expected:
        raise SystemExit(f"Unexpected {target} vendor contents: {sorted(contents ^ expected)}")
    used = set()
    packaged = []
    for package in graph["packages"]:
        if package["id"] in graph["workspace_members"]:
            continue
        directory = Path(package["manifest_path"]).resolve().parent
        crate = f"{package['name']}-{package['version']}"
        if directory.parent == registry.resolve():
            packaged.append(crate)
        elif directory.parent == vendor and crate == directory.name:
            used.add(crate)
        else:
            raise SystemExit(f"Unrecognized source for {crate}: {directory}")
    if used != expected or not packaged:
        raise SystemExit(f"Review {target} RPM sources and unused fallbacks: {sorted(expected - used)}")
    print(f"{target} RPM crates ({len(packaged)}):", *sorted(packaged))
    print(f"{target} vendored crates ({len(used)}):", *sorted(used))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=GAPS)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--check-repos", action="store_true")
    action.add_argument("--verify", type=Path, metavar="RPM_REGISTRY")
    action.add_argument("--stage", nargs=2, type=Path, metavar=("SOURCES", "DESTINATION"))
    args = parser.parse_args()
    if args.check_repos:
        check_repos(args.target)
    elif args.verify:
        verify(args.target, args.verify)
    else:
        stage(args.target, *args.stage, Path("Cargo.lock"))


if __name__ == "__main__":
    main()
