# syntax=docker/dockerfile:1.7
#
# tenkts-server, with tinker-cli and tinker-tui for administration, in one image.
# Build from the repository root:
#
#   docker build -f deploy/containers/tenkts-server.Dockerfile -t tenkts-server .
#
# What is sent to the build is listed in tenkts-server.Dockerfile.dockerignore.

FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
# The registry and target folder are cached between builds; the binaries are copied out
# of the cache, which the next stage cannot see.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p tenkts-server -p tinker-tui \
 && mkdir /out \
 && cp target/release/tenkts-server target/release/tinker-cli target/release/tinker-tui /out/

FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl sqlite3 \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /var/lib/tenkts --shell /usr/sbin/nologin tenkts \
 && mkdir -p /var/lib/tenkts \
 && chown tenkts:tenkts /var/lib/tenkts
COPY --from=build /out/ /usr/local/bin/
# The desktop's host page, for Tinker for the web (TENKTS_WEB=1). Unused otherwise.
COPY ui /usr/share/tinker/ui
ENV TENKTS_SERVER_BIND=0.0.0.0:8787 \
    TENKTS_SERVER_DATA=/var/lib/tenkts \
    TENKTS_WEB_UI=/usr/share/tinker/ui
USER tenkts
WORKDIR /var/lib/tenkts
VOLUME /var/lib/tenkts
EXPOSE 8787
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8787/v1/health >/dev/null || exit 1
ENTRYPOINT ["tenkts-server"]
