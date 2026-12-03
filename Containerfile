FROM registry.fedoraproject.org/fedora:45 AS builder
RUN dnf install -y rust cargo && dnf clean all
WORKDIR /app
COPY Cargo.toml ./
COPY src ./src
RUN cargo build --release

FROM scratch AS export
COPY --from=builder /app/target/release/spore-swarm /spore-swarm
