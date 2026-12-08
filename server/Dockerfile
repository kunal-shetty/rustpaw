# Build from the repository root:  docker build -f server/Dockerfile -t rustpaw-server .
FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release -p rustpaw-server

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/rustpaw-server /usr/local/bin/rustpaw-server
ENV BIND=0.0.0.0:8080
EXPOSE 8080
USER nobody
CMD ["rustpaw-server"]
