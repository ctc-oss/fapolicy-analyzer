#!/usr/bin/env bash

# Copyright Concurrent Technologies Corporation 2021
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
#
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
# GNU General Public License for more details.
#
# You should have received a copy of the GNU General Public License
# along with this program.  If not, see <https://www.gnu.org/licenses/>.

# Prepare separate archives for the two EPEL specs.
set -euo pipefail

version=${1:?usage: vendor-rs.sh <package-version> [output-directory]}
out=${2:-.}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

cargo vendor --quiet --locked --versioned-dirs "$stage/all"
mkdir -p "$out"
for target in el9 el10; do
    mkdir "$stage/$target"
    python3 scripts/srpm/epel_vendor.py "$target" --stage "$stage/all" "$stage/$target/vendor"
    archive="vendor-rs-$version.$target.tar.gz"
    tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
        -cf - -C "$stage/$target" vendor | gzip -n > "$stage/$archive"
done

# Publish only after both sets of checksums and versions pass.
for target in el9 el10; do
    archive="vendor-rs-$version.$target.tar.gz"
    mv "$stage/$archive" "$out/$archive"
    sha256sum "$out/$archive"
done
