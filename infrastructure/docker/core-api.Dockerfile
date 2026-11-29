# syntax=docker/dockerfile:1
FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates crates
COPY services/core-api services/core-api
COPY agents agents
RUN cargo build --release -p nexora-core --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
 && useradd -r -u 10001 nexora
COPY --from=build /src/target/release/nexora-core /usr/local/bin/nexora-core
USER nexora
ENV BIND_ADDR=0.0.0.0:8080
EXPOSE 8080
# migrations run as a separate step (`nexora-core migrate`) before the new version boots
CMD ["nexora-core", "serve"]
