#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Runs as root on the temporary builder instance, from its cloud-init
# user data (see .github/workflows/snapshot.yml), with these variables set:
#   REPRISE_REF     the commit of Reprise to build
#   REPRISE_DUMP    the dump id, like 20261210-162346
#   REPRISE_BUCKET  the bucket snapshots are published to
#   AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY, AWS_REGION, AWS_ENDPOINT
# Builds reprise-build, fetches and checks the dump, builds the snapshot and
# publishes it to s3://$REPRISE_BUCKET/snapshots/. Whatever happens, it then
# writes its log to status/$REPRISE_DUMP.log and `ok` or `failed` to
# status/$REPRISE_DUMP in the bucket, which the workflow waits for.
set -uo pipefail
log=/root/build.log
exec > >(tee -a "$log") 2>&1
status=failed
put() {
  curl -sS --fail --aws-sigv4 "aws:amz:$AWS_REGION:s3" \
    --user "$AWS_ACCESS_KEY_ID:$AWS_SECRET_ACCESS_KEY" \
    -T "$1" "$AWS_ENDPOINT/$REPRISE_BUCKET/$2"
}
finish() {
  echo "=== $(date -u +%H:%M:%S) $status"
  put "$log" "status/$REPRISE_DUMP.log"
  echo "$status" > /root/status
  put /root/status "status/$REPRISE_DUMP"
}
trap finish EXIT
set -e
step() { echo "=== $(date -u +%H:%M:%S) $*"; }

step "tools"
export DEBIAN_FRONTEND=noninteractive HOME=/root
apt-get update -q
apt-get install -yq --no-install-recommends build-essential pkg-config lbzip2 gpgv curl ca-certificates
curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
. /root/.cargo/env

step "compile $REPRISE_REF"
mkdir -p /srv/src
curl -sSfL "https://github.com/dehy/reprise/archive/$REPRISE_REF.tar.gz" | tar -xz --strip-components=1 -C /srv/src
cd /srv/src
# The toolchain pinned in rust-toolchain.toml.
rustup toolchain install
cargo build --release --locked -q -p reprise-build
build=/srv/src/target/release/reprise-build

step "fetch $REPRISE_DUMP"
"$build" fetch --dump "$REPRISE_DUMP" --dir /srv/dumps
step "build"
"$build" build --dump "/srv/dumps/$REPRISE_DUMP" --work /srv/work --out /srv/snapshot --memory 24GB
step "upload"
"$build" upload --dir /srv/snapshot --to "s3://$REPRISE_BUCKET/snapshots"
status=ok
