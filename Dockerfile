# Builds and packages HA PC Bridge (Linux, Windows x86_64, and HA component zip) via Docker BuildKit.
#
#   Checks only (clippy + unit tests):   docker build --target check .
#   Linux executable:                    docker build --target export --output type=local,dest=out .
#   Linux .deb package:                  docker build --target export-deb --output type=local,dest=out .
#   Linux (binary + .deb):               docker build --target export-linux --output type=local,dest=out .
#   Windows (NSIS + portable zip):       docker build --target export-windows --output type=local,dest=out .
#   Home Assistant custom_component zip: docker build --target export-ha --output type=local,dest=out .
#   All packages (Linux + Windows + HA): docker build --target export-all --output type=local,dest=out .

FROM rust:1-bookworm AS base

# System libraries required by Tauri 2, rodio/cpal (ALSA), and souvlaki (D-Bus) on Debian/Ubuntu.
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential curl wget file pkg-config libssl-dev libxdo-dev \
      libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev \
      libasound2-dev libdbus-1-dev \
 && rm -rf /var/lib/apt/lists/*

# Node.js (LTS) for frontend build.
RUN curl -fsSL https://deb.nodesource.com/setup_22.x | bash - \
 && apt-get install -y --no-install-recommends nodejs \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY client/package.json client/package-lock.json ./
RUN npm ci
COPY client/ .
RUN npm run build

# ---------------------------------------------------------------- checks
FROM base AS check
RUN rustup component add clippy
WORKDIR /app/src-tauri
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/cache/target \
    CARGO_TARGET_DIR=/cache/target cargo clippy --all-targets \
 && CARGO_TARGET_DIR=/cache/target cargo test

# ---------------------------------------------------------------- Linux binary + .deb
FROM base AS deb
WORKDIR /app
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/cache/target \
    rm -rf /cache/target/release/bundle \
 && CARGO_TARGET_DIR=/cache/target npx tauri build --bundles deb \
 && mkdir -p /packages /program \
 && cp /cache/target/release/bundle/deb/*.deb /packages/ \
 && cp /cache/target/release/ha-pc-bridge /program/

FROM scratch AS export
COPY --from=deb /program /

FROM scratch AS export-deb
COPY --from=deb /packages /

FROM scratch AS export-linux
COPY --from=deb /program /
COPY --from=deb /packages /

# ---------------------------------------------------------------- Windows (cross-compiled with cargo-xwin)
# Debian trixie provides NSIS 3.11 required by Tauri's NSIS installer script (Win\RestartManager.nsh).
FROM rust:1-trixie AS windows
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential curl ca-certificates pkg-config nsis lld llvm clang zip \
      libayatana-appindicator3-dev \
 && rm -rf /var/lib/apt/lists/*
RUN curl -fsSL https://deb.nodesource.com/setup_22.x | bash - \
 && apt-get install -y --no-install-recommends nodejs \
 && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-pc-windows-msvc \
 && cargo install --locked cargo-xwin

WORKDIR /app
COPY client/package.json client/package-lock.json ./
RUN npm ci
COPY client/ .
ENV XWIN_ACCEPT_LICENSE=1

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/cache/target-windows \
    --mount=type=cache,target=/root/.cache/cargo-xwin \
    rm -rf /cache/target-windows/x86_64-pc-windows-msvc/release/bundle \
 && CARGO_TARGET_DIR=/cache/target-windows npx tauri build --runner cargo-xwin --target x86_64-pc-windows-msvc --bundles nsis \
 && out=/cache/target-windows/x86_64-pc-windows-msvc/release \
 && version=$(cargo metadata --no-deps --format-version 1 --manifest-path src-tauri/Cargo.toml | node -p "JSON.parse(require('fs').readFileSync(0, 'utf8')).packages[0].version") \
 && mkdir -p /packages /portable \
 && cp "$out"/bundle/nsis/*-setup.exe /packages/ \
 && cp "$out/ha-pc-bridge.exe" /portable/ \
 && (cd /portable && zip -q "/packages/ha-pc-bridge_${version}_x64_portable.zip" ha-pc-bridge.exe)

FROM scratch AS export-windows
COPY --from=windows /packages /

# ---------------------------------------------------------------- Home Assistant component zip
FROM alpine:3.20 AS ha-component
RUN apk add --no-cache zip jq
WORKDIR /ha
COPY custom_components/pc_bridge ./custom_components/pc_bridge
RUN find custom_components -name '__pycache__' -o -name '*.pyc' | xargs -r rm -rf \
 && version=$(jq -r '.version // "0.1.0"' custom_components/pc_bridge/manifest.json) \
 && mkdir -p /packages \
 && zip -rq "/packages/pc_bridge_${version}_ha_component.zip" custom_components/pc_bridge

FROM scratch AS export-ha
COPY --from=ha-component /packages /

# ---------------------------------------------------------------- All targets
FROM scratch AS export-all
COPY --from=deb /program /
COPY --from=deb /packages /
COPY --from=windows /packages /
COPY --from=ha-component /packages /
