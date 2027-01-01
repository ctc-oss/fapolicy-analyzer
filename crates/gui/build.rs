// Copyright Concurrent Technologies Corporation 2026
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Embeds build-info.json (written by scripts/build-info.py) for the About dialog.
//!
//! Lookup order: $FAPOLICY_BUILD_INFO, then the path the Python build already uses.
//! When neither exists an empty object is embedded and the dialog shows "?".

use std::env;
use std::fs;
use std::path::PathBuf;

const DEFAULT_BUILD_INFO: &str = "../../fapolicy_analyzer/resources/build-info.json";

fn main() {
    println!("cargo:rerun-if-env-changed=FAPOLICY_BUILD_INFO");
    println!("cargo:rerun-if-changed=resources");

    let source = env::var("FAPOLICY_BUILD_INFO")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_BUILD_INFO));

    println!("cargo:rerun-if-changed={}", source.display());
    let contents = fs::read_to_string(&source).unwrap_or_else(|_| String::from("{}"));

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    fs::write(out_dir.join("build-info.json"), contents).expect("write build-info.json");
}
