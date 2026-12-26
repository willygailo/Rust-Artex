FROM rust:1-bookworm AS builder

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

RUN cargo build --release --locked -p artex-bin

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 artex \
    && useradd --system --uid 10001 --gid artex --home-dir /app --shell /bin/bash artex \
    && mkdir -p /app /data \
    && chown -R artex:artex /app /data

WORKDIR /app

COPY --from=builder /src/target/release/artex-rs /usr/local/bin/artex-rs
COPY --chown=artex:artex web-dist /app/web-dist
COPY --chown=artex:artex skills /app/skills
COPY --chown=artex:artex scopesentry-plugins /app/scopesentry-plugins
COPY --chown=artex:artex config.example.json LICENSE README.md SECURITY.md /app/

ENV ARTEX_DATA_DIR=/data \
    ARTEX_SKILL_DIR=/app/skills \
    ARTEX_PLUGINS_DIR=/app/scopesentry-plugins \
    ARTEX_WEB_DIST_DIR=/app/web-dist

VOLUME ["/data"]
EXPOSE 8787 8788

USER artex

HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8787/api/health || exit 1

ENTRYPOINT ["/usr/local/bin/artex-rs"]
CMD ["--allow-db", "--addr", "0.0.0.0:8787", "--proxy", "127.0.0.1:8788"]
