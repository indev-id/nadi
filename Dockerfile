# nadi: a single static binary on an empty image (~17 MB).

FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
# Cache dependencies separately from the app source.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main(){}' > src/main.rs && cargo build --release && rm -rf src target/release/deps/nadi*
COPY src ./src
COPY web ./web
RUN touch src/main.rs && cargo build --release && mkdir -p /out/data && cp target/release/nadi /out/nadi

FROM scratch
COPY --from=build /out/nadi /nadi
COPY --from=build --chown=65532:65532 /out/data /data
USER 65532:65532
ENV NADI_DATA=/data \
    NADI_LISTEN=0.0.0.0:3001
VOLUME /data
# 3001: admin (dashboard, API, MCP). 3002: public status pages when NADI_PUBLIC_LISTEN is set.
EXPOSE 3001 3002
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s CMD ["/nadi", "healthcheck"]
ENTRYPOINT ["/nadi"]
