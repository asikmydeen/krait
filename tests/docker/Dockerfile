# Linux toolchain used by tests/linux_check.sh to verify that the C the
# backend emits builds and runs on Linux, not just on the development host.
FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends gcc libc6-dev libsqlite3-dev procps python3 nodejs \
    && rm -rf /var/lib/apt/lists/*
