FROM rust:1.85-slim AS builder
WORKDIR /app
COPY Cargo.toml ./
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/*
COPY --from=builder /app/target/release/bitxu-mod-s3 /usr/local/bin/bitxu-mod-s3
ENV BITXU_DATA_DIR=/data
ENV PORT=9000
EXPOSE 9000 8081
VOLUME ["/data"]
ENTRYPOINT ["/usr/local/bin/bitxu-mod-s3"]
