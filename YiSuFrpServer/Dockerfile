FROM golang:1.27-alpine AS build
WORKDIR /src
COPY go.mod *.go ./
COPY web ./web
RUN CGO_ENABLED=0 go build -trimpath -o /out/yisufrp-server . && mkdir /out/data

FROM golang:1.27-alpine AS frp
ARG TARGETARCH
WORKDIR /frp
RUN case "$TARGETARCH" in \
    amd64) sha=2cd1ea94ad059d457d52a74a5346fa7807ed196187405e834f5547df20ee4394 ;; \
    arm64) sha=3e871c34999cc25a20078fe3ccd3e58c6bdd339abe7a07320c5431cb08f0ce2d ;; \
    *) exit 1 ;; esac && \
    wget -q -O /tmp/frp.tgz "https://github.com/fatedier/frp/releases/download/v0.72.1/frp_0.72.1_linux_${TARGETARCH}.tar.gz" && \
    echo "$sha  /tmp/frp.tgz" | sha256sum -c - && tar xzf /tmp/frp.tgz --strip-components=1

FROM scratch
LABEL org.opencontainers.image.version="0.0.3"
COPY --from=build --chown=10001:10001 /out/data /data
COPY --from=build /out/yisufrp-server /app/
COPY --from=frp /frp/frpc /frp/frps /frp/LICENSE /app/
USER 10001:10001
ENV YISU_DATA=/data YISU_BIND=0.0.0.0 YISU_ADMIN=0.0.0.0:7400
EXPOSE 7000
ENTRYPOINT ["/app/yisufrp-server"]
