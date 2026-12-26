# One Bot Core that stays on, for Railway or any host that runs containers.
# It copies the ready-made Linux program and checks it against SHA256SUMS, then
# builds two small programs beside it: the host, and read-page, which reads a web
# page for your bot. See docs/RAILWAY.md.
FROM rust:1.91.1-slim-bookworm AS host
COPY host /host
RUN cargo build --release --locked --manifest-path /host/Cargo.toml --target-dir /out

FROM ubuntu:24.04
# read-page opens pages with curl. Python is for a program you may add. Bot Core
# uses neither.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl python3 tini tzdata \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY botcore bot-core.html SHA256SUMS LIMITS.md ./
RUN sha256sum --check --strict --ignore-missing SHA256SUMS \
 && chmod 0755 botcore \
 && ln -s /app/botcore /usr/local/bin/botcore
COPY --from=host /out/release/botcore-host ./
COPY --from=host /out/release/read-page /usr/local/bin/
# Bots are saved in the home folder. Attach the volume there, at /root.
ENV HOME=/root
WORKDIR /root
ENTRYPOINT ["/usr/bin/tini", "--", "/app/botcore-host"]
