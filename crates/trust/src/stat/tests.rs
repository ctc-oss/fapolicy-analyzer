/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use super::*;
use crate::{db::Rec, source::TrustSource};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use tempfile::tempdir;

const MD5: &str = "900150983cd24fb0d6963f7d28e17f72";
const SHA1: &str = "a9993e364706816aba3e25717850c26c9cd0d89d";
const SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const SHA512: &str = concat!(
    "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a",
    "2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
);

fn package(path: &Path, hash: &str) -> Rec {
    Rec::from_source(
        Trust::new(path.to_str().unwrap(), 3, hash),
        TrustSource::System,
    )
}

#[test]
fn package_checks_compare_the_recorded_digest_and_size() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("file with a 'quote'");
    for (name, expected) in [
        ("MD5", MD5),
        ("SHA-1", SHA1),
        ("SHA-256", SHA256),
        ("SHA-512", SHA512),
    ] {
        fs::write(&path, b"abc").unwrap();
        let row = package(&path, &expected.to_ascii_uppercase()).checked();
        assert_eq!(row.algorithm(), Some(name));
        // A restricted OpenSSL policy can disable historical algorithms.
        if !row.is_verifiable() {
            assert!(matches!(name, "MD5" | "SHA-1"));
            assert!(row.msg.unwrap().contains("unavailable"));
            assert!(row.status.is_none());
            continue;
        }
        assert!(matches!(&row.status, Some(Status::Trusted(_, a)) if a.hash == expected));
        let mut wrong_size = row.clone();
        wrong_size.trusted.size = 0;
        assert!(
            matches!(wrong_size.checked().status, Some(Status::Discrepancy(_, a)) if a.size == 3 && a.hash == expected)
        );
        fs::write(&path, b"xyz").unwrap();
        assert!(matches!(row.checked().status,
            Some(Status::Discrepancy(_, a)) if a.size == 3 && a.hash.len() == expected.len() && a.hash != expected));
    }
}

#[test]
fn empty_file_has_a_digest_and_is_not_missing() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("empty");
    fs::write(&file, []).unwrap();
    let empty_sha256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    let trusted = Trust::new(file.to_str().unwrap(), 0, empty_sha256);
    assert!(
        matches!(check(&trusted).unwrap(), Status::Trusted(_, a) if a.size == 0 && a.hash == empty_sha256)
    );
}

#[test]
fn bad_digests_are_reported_before_testing_file_existence() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("absent");
    for (hash, reason) in [
        ("a".repeat(96), "Unsupported digest length"),
        ("z".repeat(64), "Invalid hexadecimal"),
    ] {
        let row = package(&path, &hash).checked();
        assert!(row.status.is_none());
        assert!(!row.is_verifiable());
        assert_eq!(row.algorithm(), None);
        assert!(row.msg.unwrap().contains(reason));
    }
    for source in [
        TrustSource::Ancillary,
        TrustSource::DFile("example.trust".to_owned()),
    ] {
        let row = Rec::from_source(package(&path, SHA512).trusted, source).checked();
        assert!(!row.is_verifiable());
        assert!(row.status.is_none());
        assert!(row.msg.unwrap().contains("requires a 64-character SHA-256"));
    }
}

#[test]
fn only_absent_entries_are_missing() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("missing");
    let link = dir.path().join("dangling");
    symlink(&file, &link).unwrap();
    assert!(matches!(
        package(&file, SHA256).checked().status,
        Some(Status::Missing(_))
    ));
    for path in [link.as_path(), dir.path()] {
        let row = package(path, SHA256).checked();
        assert!(row.is_verifiable());
        assert!(row.status.is_none());
        assert!(row.msg.is_some());
    }
    fs::write(&file, b"abc").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    // A privileged test runner may bypass file permissions.
    if let Err(e) = File::open(&file) {
        assert_eq!(e.kind(), ErrorKind::PermissionDenied);
        let row = package(&file, SHA256).checked();
        assert!(row.status.is_none());
        assert!(row.msg.unwrap().contains(&e.to_string()));
    }
}

#[test]
fn truncation_and_replacement_during_hashing_invalidate_the_result() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("test");
    let trusted = package(&file, SHA256).trusted;
    for replace in [false, true] {
        fs::write(&file, b"abc").unwrap();
        let error = check_with(&trusted, |src| {
            let digest = sha::sha256_digest(src)?;
            if replace {
                fs::rename(&file, dir.path().join("old"))?;
                fs::write(&file, b"abc")?;
            } else {
                fs::write(&file, b"")?;
            }
            Ok(digest)
        })
        .unwrap_err();
        assert!(error.to_string().contains("changed"));
    }
}
