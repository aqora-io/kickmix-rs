#!/usr/bin/env bash
# Refreshes sys/vendor from a Qualtran tag: scripts/vendor.sh v1.0.0-kickmix
set -euo pipefail

tag=${1:?usage: scripts/vendor.sh <tag>}
vendor=$(cd "$(dirname "$0")/.." && pwd)/sys/vendor
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

curl -fsSL "https://github.com/quantumlib/Qualtran/archive/refs/tags/$tag.tar.gz" -o "$tmp/src.tar.gz"
commit=$(git get-tar-commit-id < <(gzip -dc "$tmp/src.tar.gz"))
mkdir "$tmp/src"
tar -xzf "$tmp/src.tar.gz" -C "$tmp/src" --strip-components=1

rm -rf "$vendor"
mkdir -p "$vendor/kickmix"
# The library only: no tests, benchmarks, Python bindings or command line.
(cd "$tmp/src/kickmix/src/kickmix" &&
    find . -type f \( -name '*.h' -o -name '*.cc' \) \
        ! -name '*.test.*' ! -name '*.perf.*' ! -name '*.pybind.*' \
        ! -name main.cc ! -path './cmd/*' -print0 |
    tar -cf - --null -T -) | tar -xf - -C "$vendor/kickmix"
cp "$tmp/src/LICENSE" "$vendor/LICENSE"
printf '%s\n%s\n' "$tag" "$commit" > "$vendor/UPSTREAM"
