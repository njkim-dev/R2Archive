FROM rust:1-slim-trixie AS api-builder
WORKDIR /build
RUN apt-get update && apt-get install -y --no-install-recommends build-essential cmake pkg-config libssl-dev perl
COPY rust-api/Cargo.toml rust-api/Cargo.lock ./
COPY rust-api/src ./src
COPY rust-api/sql ./sql
RUN cargo build --locked --release --features deploy && strip target/release/r2archive-api

FROM node:22-slim AS frontend-builder

WORKDIR /app/frontend

COPY frontend/package*.json ./
RUN npm ci

COPY frontend/ ./

# 프로덕션에서는 Caddy가 /api, /static 경로를 프록시하므로 origin은 비움
ARG VITE_API_URL=""
ENV VITE_API_URL=${VITE_API_URL}

RUN npm run build


# Poetry 없이 실행 이미지에 고정된 백엔드 의존성을 전달한다.
FROM python:3.12-slim AS backend-requirements

WORKDIR /build/backend

RUN python -m pip install --no-cache-dir poetry poetry-plugin-export

COPY backend/pyproject.toml backend/poetry.lock ./

RUN poetry export --only main --format requirements.txt --without-hashes --output /requirements.txt


FROM rust:1.93-slim-bookworm AS native-builder
WORKDIR /build
COPY tools/texture_native/Cargo.toml tools/texture_native/Cargo.lock ./
COPY tools/texture_native/src ./src
RUN PYO3_NO_PYTHON=1 cargo build --locked --release --features pyo3/extension-module

FROM python:3.12-slim

WORKDIR /app
ENV OMP_THREAD_LIMIT=1
ENV API_UPSTREAM=localhost:8000

ARG SECURITY_REFRESH=0
RUN apt-get update && apt-get upgrade -y && \
    apt-get install -y curl debian-keyring debian-archive-keyring apt-transport-https tesseract-ocr && \
    curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/gpg.key' | gpg --dearmor -o /usr/share/keyrings/caddy-stable-archive-keyring.gpg && \
    curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/debian.deb.txt' | tee /etc/apt/sources.list.d/caddy-stable.list && \
    apt-get update && apt-get install -y caddy && \
    apt-get clean && rm -rf /var/lib/apt/lists/*

# 애플리케이션 의존성만 설치하고 패키징 도구는 실행 이미지에서 제거한다.
COPY --from=backend-requirements /requirements.txt /tmp/requirements.txt
RUN python -m pip install --no-cache-dir --upgrade "pip>=26.1.2" "setuptools>=78.1.1" && \
    python -m pip install --no-cache-dir --requirement /tmp/requirements.txt && \
    python -c "from importlib.metadata import version; assert tuple(map(int, version('msgpack').split('.'))) >= (1, 2, 3)" && \
    python -m pip uninstall --yes pip setuptools && \
    rm -f /tmp/requirements.txt

RUN mkdir -p /opt/onnx && \
    cp /usr/local/lib/python*/site-packages/onnxruntime/capi/libonnxruntime.so.* /opt/onnx/libonnxruntime.so && \
    cp /usr/local/lib/python*/site-packages/onnxruntime/capi/libonnxruntime_providers_shared.so /opt/onnx/
COPY --from=api-builder /build/target/release/r2archive-api /opt/server
RUN /opt/server --check-db 2>&1 | grep -Fx 'startup blocked: SESSION_SECRET'
COPY backend/ ./backend/
COPY --from=native-builder /build/target/release/libr2_texture_native.so /app/backend/r2_texture_native.abi3.so
ENV R2_NATIVE=1
RUN PYTHONPATH=/app/backend python -c "from native_core import core; assert core.bpm_events('60:120') == [(1.0, 120.0)]"

COPY --from=frontend-builder /app/frontend/dist /srv
ARG RELEASE_SHA=""
RUN if [ -n "$RELEASE_SHA" ]; then \
      echo "$RELEASE_SHA" | grep -Eq '^[a-f0-9]{40}$' && \
      sed -i "s|</head>|<meta name=\"r2-release\" content=\"$RELEASE_SHA\"></head>|" /srv/index.html && \
      grep -q "r2-release.*$RELEASE_SHA" /srv/index.html; \
    fi

COPY Caddyfile /etc/caddy/Caddyfile
RUN chown root:caddy /etc/caddy/Caddyfile && chmod 0640 /etc/caddy/Caddyfile

# root 권한 없이 record_screenshots를 쓰도록 NAS 소유 계정의 UID와 GID를 맞춘다.
RUN useradd --uid 1026 --gid 100 --home-dir /app --no-create-home app \
    && usermod --append --groups caddy app \
    && chown -R app:users /app

EXPOSE 3000 8000

USER app

CMD python /app/backend/redacted_process.py caddy run --config /etc/caddy/Caddyfile & \
    exec /opt/server
