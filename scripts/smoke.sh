#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Builds the fixture snapshot with reprise-build, starts reprise-server on it,
# sends tests/smoke/requests.txt and compares the answers (status and body)
# with tests/smoke/expected.txt. UPDATE=1 rewrites the expected answers.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'kill "${server:-}" 2>/dev/null || true; rm -rf "$tmp"' EXIT
cargo build --release --locked -q -p reprise-build -p reprise-server
bin="$root/target/release"

# extract() takes only the tables it needs from each archive, so one archive
# with every fixture can stand in for all three.
dump="$tmp/20261205-002220"
mkdir -p "$dump"
tar -cjf "$dump/mbdump.tar.bz2" -C "$root/crates/build/tests/fixtures" mbdump SCHEMA_SEQUENCE
cp "$dump/mbdump.tar.bz2" "$dump/mbdump-derived.tar.bz2"
cp "$dump/mbdump.tar.bz2" "$dump/mbdump-cover-art-archive.tar.bz2"
"$bin/reprise-build" build --dump "$dump" --work "$tmp/work" --out "$tmp/snapshot" --memory 1GB > /dev/null 2>&1

port=18080
"$bin/reprise-server" --snapshot "$tmp/snapshot" --listen "127.0.0.1:$port" 2> "$tmp/server.log" &
server=$!
disown
for _ in $(seq 50); do curl -s -o /dev/null "http://127.0.0.1:$port/" && break; sleep 0.1; done

while read -r path; do
  case "$path" in '' | '#'*) continue ;; esac
  echo "GET $path"
  # A search answer's time changes on every run.
  curl -s -w '\n%{http_code}\n\n' "http://127.0.0.1:$port$path" |
    sed -E 's/"created":"[^"]*"/"created":"(time)"/'
done < "$root/tests/smoke/requests.txt" > "$tmp/answers.txt"

if [ "${UPDATE:-}" = 1 ]; then
  cp "$tmp/answers.txt" "$root/tests/smoke/expected.txt"
  echo "tests/smoke/expected.txt updated"
else
  diff -u "$root/tests/smoke/expected.txt" "$tmp/answers.txt"
  echo "smoke: $(grep -c '^GET ' "$tmp/answers.txt") answers as expected"
fi
