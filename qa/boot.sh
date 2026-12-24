set -eu
app=(-v "$PWD/backend/catalog_cache.py:/app/backend/catalog_cache.py:ro" -v "$PWD/backend/routers/pmang_songs.py:/app/backend/routers/pmang_songs.py:ro")
if [[ "${ORIGINAL:-}" == 1 ]]; then app=(-v "$PWD/previous/backend:/app/backend:ro"); fi
docker run -d --name api --network host -v "$PWD/qa:/qa:ro" -v "$PWD/tools:/tools:ro" "${app[@]}" \
  -v "$PWD/backend/tests:/tests:ro" -e R2_NATIVE="$1" -e SESSION_SECRET -e COOKIE_SECURE=0 -e DB_HOST=127.0.0.1 -e DB_NAME=perf -e DB_USER=postgres -e DB_PASSWORD=ci-only \
  -e CSRF_TRUSTED_ORIGINS=http://127.0.0.1:3000,https://127.0.0.1:3443 -e API_UPSTREAM=127.0.0.1:8000 "$IMAGE"
curl --retry-connrefused --retry 6 -fsS -H 'X-R2Archive-Test: 1' http://127.0.0.1:3000/api/health/ready

docker exec -w /app/backend api python /qa/covers.py
