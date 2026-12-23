#!/usr/bin/env bash
# Copyright Concurrent Technologies Corporation 2026
# SPDX-License-Identifier: GPL-3.0-or-later

# Keep the matrix's spec paths intact when staging the shared source archives.
set -euo pipefail

out=$PWD/dist
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

specs=$(jq -er '[.include[].spec] | unique[]' .github/rpm-matrix.json)
version=
wiki=()
while IFS= read -r spec; do
    spec_version=$(awk '$1 == "Version:" {print $2; exit}' "$spec")
    if [[ -z $spec_version ]]; then
        echo "Missing Version in $spec" >&2
        exit 1
    fi

    if [[ ${GITHUB_REF:-} == refs/tags/* ]]; then
        if [[ $GITHUB_REF_NAME != "v${spec_version/\~/-}" ]]; then
            echo "Tag $GITHUB_REF_NAME does not match $spec version $spec_version" >&2
            exit 1
        fi
        wiki=(--commit "$GITHUB_REF_NAME")
    elif [[ -n ${PR_NUMBER:-} ]]; then
        spec_version="0.$PR_NUMBER.$PR_COMMITS"
    elif [[ ${GITHUB_REF:-} == refs/heads/master ]]; then
        spec_version="$spec_version~dev$(git rev-list --count HEAD)"
    fi

    if [[ -n $version && $spec_version != "$version" ]]; then
        echo "$spec expects $spec_version but the shared sources use $version" >&2
        exit 1
    fi
    version=$spec_version

    mkdir -p "$out/$(dirname "$spec")"
    sed -e "s/^Version:.*/Version:       $version/" \
        -e "s|/download/v%{version}/|/download/v${version/\~/-}/|" \
        "$spec" > "$out/$spec"
done <<< "$specs"

git archive --prefix=fapolicy-analyzer/ HEAD | tar xf - -C "$stage"
python3 scripts/build-info.py --git -o "$stage/fapolicy-analyzer/fapolicy_analyzer/resources/build-info.json"
tar czf "$out/fapolicy-analyzer-$version.tar.gz" -C "$stage" fapolicy-analyzer

uv run --locked --only-group vendor --python 3.12 python help update "${wiki[@]}" -o "$stage/help"
tar czf "$out/vendor-docs-$version.tar.gz" -C "$stage" help/C help/help.pot
sha256sum "$out"/*.tar.gz
if [[ -n ${GITHUB_OUTPUT:-} ]]; then
    echo "version=$version" >> "$GITHUB_OUTPUT"
fi
