FROM rust:1.96-slim-trixie AS build
WORKDIR /app
COPY . .
# Les caches gardent les dépendances déjà compilées d'une construction à l'autre.
# Ils ne font pas partie de l'image, d'où la copie du binaire ailleurs.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    cargo build --release --locked && cp target/release/rurter /rurter

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home rurter \
    && install -d -o rurter -g rurter -m 700 /data
COPY --from=build /rurter /usr/local/bin/rurter

# Dans un conteneur, il faut écouter sur toutes les interfaces pour que le port publié réponde.
ENV RURTER_DATA_DIR=/data \
    RURTER_LOGIN_BIND=0.0.0.0 \
    RURTER_LOGIN_PORT=8765

USER rurter
WORKDIR /config
ENTRYPOINT ["rurter"]
CMD ["watch"]
