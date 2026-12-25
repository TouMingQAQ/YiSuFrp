FROM rust:slim-trixie AS build
RUN apt-get update && apt-get install -y --no-install-recommends curl && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY YiSuFrp/Cargo.toml YiSuFrp/Cargo.lock YiSuFrp/build.rs YiSuFrp/
COPY YiSuFrp/src/ YiSuFrp/src/
COPY build-linux.sh ./
COPY packaging/yisufrp-tui.service packaging/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/YiSuFrp/target,sharing=locked \
    --mount=type=cache,target=/src/.build \
    bash build-linux.sh --tui-only && mkdir /out && \
    tar -xzf dist/YiSuFrp-TUI-linux-*.tar.gz --strip-components=1 -C /out && \
    /out/yisufrp-tui --version

FROM debian:trixie-slim
ENV XDG_CONFIG_HOME=/data
RUN install -d -m 0700 -o 10001 -g 10001 /data
COPY --from=build /out/yisufrp-tui /out/frpc /out/frp-LICENSE /app/
USER 10001:10001
ENTRYPOINT ["/app/yisufrp-tui"]
CMD ["run"]
