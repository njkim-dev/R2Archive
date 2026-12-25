FROM rust:1-slim-trixie@sha256:ad7ede69a91f2774ba938f9beeb7971568f056854f269b7be7b27cfb4d72062e AS api-builder
WORKDIR /build
RUN apt-get update && apt-get install -y --no-install-recommends build-essential cmake pkg-config libssl-dev perl
COPY rust-api/Cargo.toml rust-api/Cargo.lock ./
COPY rust-api/src ./src
COPY rust-api/sql ./sql
RUN cargo build --locked --release --features deploy && strip target/release/r2archive-api

FROM node:22-slim@sha256:c88745c2d38bc82ba20d2bdfdb18423b1d2b8968dbcfc6dbae140044ed14b31e AS frontend-builder

WORKDIR /app/frontend

COPY frontend/package*.json ./
RUN npm ci

COPY frontend/ ./

# 프로덕션에서는 Caddy가 /api, /static 경로를 프록시하므로 origin은 비움
ARG VITE_API_URL=""
ENV VITE_API_URL=${VITE_API_URL}

RUN npm run build

FROM ghcr.io/njkim-dev/r2archive@sha256:f165a0aeed7d5145eb4f07b91fae6165a17a49c249ac6ca25137657046b0c35e AS verified-x64

FROM golang:1.27.5-trixie@sha256:9e90ede802d84ae4c908cea5ebd9751386bd5c925d94e51c45b38844341e4e50 AS web-builder
WORKDIR /build
ENV GOTOOLCHAIN=local CGO_ENABLED=0
RUN go mod init r2archive.local/web && \
    go get github.com/caddyserver/caddy/v2/cmd/caddy@v2.11.9 \
      golang.org/x/net@v0.65.0 github.com/klauspost/compress@v1.20.2 go.step.sm/crypto@v0.96.1 \
      github.com/smallstep/certificates@v0.31.0 && \
    go list -mod=mod -deps github.com/caddyserver/caddy/v2/cmd/caddy > /dev/null && \
    go mod verify && \
    printf '%s\n' 'package main' 'import caddycmd "github.com/caddyserver/caddy/v2/cmd"' 'import _ "github.com/caddyserver/caddy/v2/modules/standard"' 'func main() { caddycmd.Main() }' > main.go && \
    go build -mod=readonly -trimpath -ldflags="-s -w" -o /usr/bin/caddy . && \
    go version -m /usr/bin/caddy | grep -E 'dep[[:space:]]+github.com/caddyserver/caddy/v2[[:space:]]+v2\.11\.9[[:space:]]' && \
    go version -m /usr/bin/caddy > modules.txt && \
    grep -F 'go.step.sm/crypto' modules.txt && \
    grep -E 'github.com/go-jose/go-jose/v4[[:space:]]+v4\.1\.9[[:space:]]' modules.txt && \
    ! grep -F 'github.com/go-jose/go-jose/v3' modules.txt && \
    /usr/bin/caddy version | grep -F v2.11.9

FROM ubuntu:26.04@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd AS ocr-builder
WORKDIR /build
RUN export DEBIAN_FRONTEND=noninteractive && apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates git cmake ninja-build g++ pkg-config libleptonica-dev libtiff-dev
RUN git init -q && git fetch --depth=1 https://github.com/tesseract-ocr/tesseract.git refs/tags/5.5.6 && \
    test "$(git rev-parse 'FETCH_HEAD^{commit}')" = "fd17c671c51d6f752f5497345b8cd789297042a6" && \
    git archive --format=tar --output=/tmp/source.tar FETCH_HEAD && mkdir src && tar xf /tmp/source.tar -C src && \
    grep -Fx 5.5.6 src/VERSION
RUN cmake -S src -B out -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr \
      -DCMAKE_INSTALL_DATAROOTDIR=share/tesseract-ocr/5 -DBUILD_SHARED_LIBS=OFF \
      -DOPENMP_BUILD=ON -DENABLE_NATIVE=OFF -DENABLE_CCACHE=OFF -DBUILD_TRAINING_TOOLS=OFF \
      -DDISABLE_ARCHIVE=ON -DDISABLE_CURL=ON -DGRAPHICS_DISABLED=ON && \
    cmake --build out --parallel 2 && DESTDIR=/stage cmake --install out --strip && \
    /stage/usr/bin/tesseract --version | grep -Fx 'tesseract 5.5.6' && \
    install -D -m 0644 src/LICENSE /stage/usr/share/doc/tesseract/LICENSE && \
    printf '%s\n' 'https://github.com/tesseract-ocr/tesseract' '5.5.6' 'fd17c671c51d6f752f5497345b8cd789297042a6' > /stage/usr/share/doc/tesseract/SOURCE

FROM ubuntu:26.04@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd AS runtime-slim
WORKDIR /app
ENV OMP_THREAD_LIMIT=1 API_UPSTREAM=localhost:8000
ARG SECURITY_REFRESH=0
RUN test "$(dpkg --print-architecture)" = amd64 && \
    export DEBIAN_FRONTEND=noninteractive && apt-get update && apt-get upgrade -y && \
    apt-get install -y --no-install-recommends ca-certificates openssl libgcc-s1 libstdc++6 libgomp1 \
        libleptonica6 tesseract-ocr-eng tesseract-ocr-osd procps && \
    dpkg-query -W -f='${binary:Package}=${Version}\n' | LC_ALL=C sort > /tmp/runtime.lock && \
    echo 'e7821ef6bb3ff5b7ba0a514ea26180946a7dc8fb53627a1f6805f2049aed4428  /tmp/runtime.lock' | sha256sum -c - && \
    rm -f /tmp/runtime.lock /usr/bin/pebble && \
    rm -f /usr/share/gdb/auto-load/usr/lib/x86_64-linux-gnu/libstdc++.so.*-gdb.py && \
    rm -rf /usr/share/gcc/python/libstdcxx && rmdir /usr/share/gcc/python && \
    rm -f /usr/share/apport/package-hooks/source_shadow.py /usr/share/apport/package-hooks/source_fontconfig.py && \
    test -z "$(find /usr /opt /app -name '*.py' -o -name '*.pyc' -o -name 'libpython*' -o -name site-packages)" && \
    apt-get clean && rm -rf /var/lib/apt/lists/* && \
    useradd --uid 1026 --gid 100 --home-dir /app --no-create-home app && \
    install -d -m 0755 /etc/caddy && \
    rm -f /var/log/apt/*.log /var/log/apt/eipp.log.xz /var/log/dpkg.log /var/log/alternatives.log /var/log/fontconfig.log /var/log/bootstrap.log && \
    rm -f /var/cache/ldconfig/aux-cache && \
    test ! -e /usr/bin/pebble
COPY --from=ocr-builder /stage/usr/bin/tesseract /usr/bin/tesseract
COPY --from=ocr-builder /stage/usr/share/tesseract-ocr/5/tessdata/ /usr/share/tesseract-ocr/5/tessdata/
COPY --from=ocr-builder /stage/usr/share/doc/tesseract/ /usr/share/doc/tesseract/
COPY --from=web-builder /usr/bin/caddy /usr/bin/caddy
COPY --from=verified-x64 /opt/onnx/ /opt/onnx/
COPY --from=api-builder /build/target/release/r2archive-api /opt/server
COPY licenses/ /usr/share/doc/r2archive/
COPY --chown=0:100 --chmod=0640 Caddyfile /etc/caddy/Caddyfile
COPY --from=frontend-builder /app/frontend/dist /srv
ARG RELEASE_SHA=""
RUN if [ -n "$RELEASE_SHA" ]; then \
      echo "$RELEASE_SHA" | grep -Eq '^[a-f0-9]{40}$' && \
      sed -i "s|</head>|<meta name=\"r2-release\" content=\"$RELEASE_SHA\"></head>|" /srv/index.html && \
      grep -q "r2-release.*$RELEASE_SHA" /srv/index.html; \
    fi

FROM scratch AS release
COPY --from=runtime-slim / /
ARG RELEASE_SHA=""
LABEL org.opencontainers.image.revision="$RELEASE_SHA"
ENV OMP_THREAD_LIMIT=1 API_UPSTREAM=localhost:8000 TESSDATA_PREFIX=/usr/share/tesseract-ocr/5/tessdata PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
WORKDIR /app
USER 1026:100
RUN /opt/server --check-db 2>&1 | grep -Fx 'startup blocked: SESSION_SECRET' && \
    caddy version | grep -F 'v2.11.9' && tesseract --version | grep -Fx 'tesseract 5.5.6' && \
    tesseract --list-langs | grep -Fx eng && \
    test -s /opt/onnx/libonnxruntime.so && test -x /bin/kill && \
    test -s /usr/share/doc/r2archive/onnxruntime/LICENSE && \
    /opt/server validate-web
EXPOSE 3000 8000
CMD /opt/server web & exec /opt/server
