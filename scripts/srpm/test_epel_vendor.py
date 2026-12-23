# Copyright Concurrent Technologies Corporation 2026
# SPDX-License-Identifier: GPL-3.0-or-later

"""Offline regression tests for the EPEL source preparation job."""

import hashlib
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import epel_vendor as vendor


class ArchiveTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.output = self.root / "vendor"
        self.lock = self.root / "Cargo.lock"
        self.lock.write_text('[[package]]\nname = "local"\nversion = "0.1.0"\n')

    def crate(self, name, version, manifest=b"", source=vendor.CRATES_IO):
        folder = self.root / f"{name}-{version}"
        folder.mkdir()
        (folder / "Cargo.toml").write_bytes(manifest)
        hashes = {"files": {"Cargo.toml": hashlib.sha256(manifest).hexdigest()}, "package": "upstream"}
        (folder / ".cargo-checksum.json").write_text(json.dumps(hashes))
        with self.lock.open("a") as stream:
            stream.write(
                f'[[package]]\nname = "{name}"\nversion = "{version}"\nsource = "{source}"\nchecksum = "upstream"\n'
            )
        return folder

    def stage(self, *pairs):
        gaps = tuple((name, version, "", "") for name, version in pairs)
        with patch.dict(vendor.GAPS, {"test": gaps}):
            vendor.stage("test", self.root, self.output, self.lock)

    def test_parallel_versions_and_workspace_like_names(self):
        pairs = [("serde", "1.0.0"), ("serde", "2.0.0"), ("fapolicy-external", "0.1.0")]
        for pair in pairs:
            self.crate(*pair)
        self.crate("unused", "0.1.0")
        self.stage(*pairs)
        self.assertEqual(sorted(p.name for p in self.output.iterdir()), sorted(f"{n}-{v}" for n, v in pairs))

    def test_wrong_source_or_changed_lock_fails(self):
        self.crate("lmdb", "0.8.0", source="git+file:///other")
        self.crate("lmdb", "0.8.1")
        with self.assertRaisesRegex(ValueError, "Cargo.lock"):
            self.stage(("lmdb", "0.8.0"))

    def test_checksum_mismatch_fails(self):
        self.crate("lmdb", "0.8.0")
        self.lock.write_text(self.lock.read_text().replace("upstream", "wrong"))
        with self.assertRaisesRegex(ValueError, "checksum"):
            self.stage(("lmdb", "0.8.0"))

    def test_linux_manifest_only_in_staged_copy(self):
        original = b'[package]\nname = "dbus"\n'
        windows = b'[target."cfg(windows)".dependencies.windows-sys]\nversion = "0.61.0"\nfeatures = ["Win32_Networking_WinSock"]\n'
        src = self.crate("dbus", "0.9.12", original + windows)
        self.stage(("dbus", "0.9.12"))
        result = self.output / src.name
        self.assertEqual((src / "Cargo.toml").read_bytes(), original + windows)
        self.assertEqual((result / "Cargo.toml").read_bytes(), original)
        checksum = json.loads((result / ".cargo-checksum.json").read_text())
        self.assertEqual(checksum["files"]["Cargo.toml"], hashlib.sha256(original).hexdigest())

    def test_unrecognized_windows_section_fails(self):
        self.crate("dbus", "0.9.12", b'[target."cfg(windows)".dependencies.windows-sys]\nversion = "1"\n')
        with self.assertRaisesRegex(ValueError, "Windows"):
            self.stage(("dbus", "0.9.12"))

    def test_omit_bundled_native_sources(self):
        for name, subdir in (("lmdb-sys", "lmdb"), ("libdbus-sys", "vendor")):
            src = self.crate(name, "1")
            (src / subdir).mkdir()
            (src / subdir / "lib.c").touch()
            checksums = src / ".cargo-checksum.json"
            hashes = json.loads(checksums.read_text())
            hashes["files"][subdir + "/lib.c"] = "unused"
            checksums.write_text(json.dumps(hashes))
        self.stage(("lmdb-sys", "1"), ("libdbus-sys", "1"))
        for src in self.output.iterdir():
            self.assertFalse(list(src.rglob("*.c")))
            self.assertEqual(list(json.loads((src / ".cargo-checksum.json").read_text())["files"]), ["Cargo.toml"])

    def test_verify_reports_unused_or_unreviewed_sources(self):
        registry = self.root / "registry"
        self.output.mkdir()
        (self.output / "dbus-1").mkdir()
        graph = {
            "workspace_members": [],
            "packages": [
                {"id": "a", "name": "serde", "version": "2", "manifest_path": str(registry / "serde-2/Cargo.toml")}
            ],
        }
        previous = Path.cwd()
        self.addCleanup(os.chdir, previous)
        os.chdir(self.root)
        with (
            patch.dict(vendor.GAPS, {"test": (("dbus", "1", "", ""),)}),
            patch.object(subprocess, "check_output", return_value=json.dumps(graph)),
        ):
            with self.assertRaisesRegex(SystemExit, "unused fallbacks"):
                vendor.verify("test", registry)
            (self.output / "serde-2").mkdir()
            with self.assertRaisesRegex(SystemExit, "vendor contents"):
                vendor.verify("test", registry)

    def test_epel10_extra_and_spec_requirements(self):
        self.assertEqual(
            set(vendor.GAPS["el10"]) - set(vendor.GAPS["el9"]), {("pyo3-log", "0.13.5", "0.13.0", "0.14.0")}
        )
        for target, gaps in vendor.GAPS.items():
            spec = Path(__file__).with_name(f"fapolicy-analyzer.{target}.spec").read_text()
            self.assertIn("vendor-rs-%{version}." + target + ".tar.gz", spec)
            self.assertIn("BuildRequires: rust-clap+derive-devel", spec)
            self.assertEqual("BuildRequires: rust-pyo3-log+default-devel" in spec, target == "el9")
            for feature in ("abi3-py39", "auto-initialize", "default", "extension-module", "py-clone"):
                self.assertTrue(
                    f"rust-pyo3_0.29+{feature}-devel" in spec or f"crate(pyo3/{feature})" in spec,
                    f"Missing PyO3 feature {feature} for {target}",
                )
            for name, *_ in gaps:
                self.assertNotIn(f"crate({name}/", spec)
                self.assertNotIn(f"BuildRequires: rust-{name}+", spec)

    def test_failed_or_empty_buildrequires_stops_before_dnf(self):
        script = Path(__file__).resolve().parents[1] / "lock2dnf.sh"
        env = dict(os.environ, PATH=f"{self.root}:/usr/bin:/bin")
        for code in (7, 0):
            for name, command in (("cargo2rpm", f"exit {code}"), ("dnf", "touch dnf-called")):
                command_file = self.root / name
                command_file.write_text(f"#!/bin/sh\n{command}\n")
                command_file.chmod(0o755)
            result = subprocess.run(["bash", script, "Cargo.toml"], env=env, cwd=self.root, capture_output=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse((self.root / "dnf-called").exists())

    def test_buildrequires_preserves_all_dnf_arguments(self):
        script = Path(__file__).resolve().parents[1] / "lock2dnf.sh"
        env = dict(os.environ, PATH=f"{self.root}:/usr/bin:/bin")
        for name, command in (("cargo2rpm", "echo 'crate(serde/default) >= 1'"), ("dnf", 'printf "%s\\n" "$@" >args')):
            command_file = self.root / name
            command_file.write_text(f"#!/bin/sh\n{command}\n")
            command_file.chmod(0o755)
        args = ["--enablerepo", "repo-name", "--setopt=option=two words"]
        subprocess.run(["bash", script, "Cargo.toml", *args], env=env, cwd=self.root, capture_output=True, check=True)
        self.assertEqual((self.root / "args").read_text().splitlines()[2:-2], args)
