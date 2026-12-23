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

# Only the EPEL 9 and 10 specs use this archive.
set -euo pipefail

version=${1:?usage: vendor-rs.sh <package-version> [output-directory]}
out=${2:-.}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

cargo vendor --quiet --locked --versioned-dirs "$stage/vendor"
tar czf "$out/vendor-rs-$version.tar.gz" -C "$stage" vendor
