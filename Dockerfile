# OiGitToolBox — OpenIDEA plugin build/test environment.
#
# The SDK's workspace declares rust-version = 1.96 and edition 2024.
#
#   docker build -t oi-gittoolbox .                  # test stage (default)
#   docker build --target tools -t oi-tools .        # stage with the openidea-plugin CLI deps
#
#   docker run --rm -v "$PWD":/build -w /build oi-gittoolbox cargo test
#   docker run --rm -v "$PWD":/build -w /build oi-gittoolbox \
#     cargo build --release --target wasm32-wasip2

FROM rust:1.96-slim AS base
RUN rustup target add wasm32-wasip2

FROM base AS tools
RUN apt-get update \
 && apt-get install -y --no-install-recommends build-essential pkg-config libssl-dev ca-certificates git \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /work

FROM base AS test
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates git \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /build
CMD ["bash"]
