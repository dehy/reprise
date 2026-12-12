# SPDX-License-Identifier: AGPL-3.0-or-later
#
# reprise-server and reprise-build in one image. See docs/self-hosting.md.

FROM rust:1.100.1-trixie@sha256:df62ac7989cb1de3fe91497ed50fdb5148534baafcb75bdabef0a5f7b965f7a2 AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p reprise-server -p reprise-build

FROM debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0
# TLS roots for the dump server and the bucket; gpgv checks the dump's
# signature; lbzip2 unpacks it on every core.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates gpgv lbzip2 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /data --no-create-home reprise \
    && mkdir /data && chown reprise:reprise /data
COPY --from=build /src/target/release/reprise-server /src/target/release/reprise-build /usr/local/bin/
# glibc's per-thread malloc arenas otherwise keep the memory of large answers.
ENV MALLOC_ARENA_MAX=2
USER reprise
WORKDIR /data
EXPOSE 8080
ENTRYPOINT ["reprise-server"]
CMD ["--help"]
