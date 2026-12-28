# syntax=docker/dockerfile:1
# Build context is the repository root: docker build -f apps/api/Dockerfile .
FROM rust:1-trixie AS builder
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY apps/api apps/api
RUN cargo build --release --locked --bin api

# Runs as root: Home Assistant mounts /data owned by root.
FROM gcr.io/distroless/cc-debian13
ARG VERSION=dev
ARG HASS_ARCH=amd64
LABEL io.hass.version="$VERSION" io.hass.type="app" io.hass.arch="$HASS_ARCH"
ENV DATABASE_PATH=/data/atable.db LISTEN_ADDR=0.0.0.0:8080
COPY --from=builder /app/target/release/api /api
EXPOSE 8080
ENTRYPOINT ["/api"]
