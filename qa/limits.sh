set -euo pipefail
docker pull traefik:v3.7.19
for kind in control split; do
  node qa/proxy.mjs "$kind" > proxy.json
  docker run --name edge --network host -v "$PWD/proxy.json:/etc/traefik/routes.yaml:ro" -d traefik:v3.7.19 --entrypoints.browser.address=127.0.0.1:3443 --providers.file.filename=/etc/traefik/routes.yaml --log.level=ERROR
  curl -kfsS --retry 4 --retry-all-errors --retry-connrefused -H "X-R2Archive-Test: 1" https://127.0.0.1:3443/api/health/ready || { docker logs edge 2>&1 | head -15; exit 1; }
  node qa/rate.mjs "$kind" | tee "proof/$kind.txt"
  docker stop edge
  docker rm edge
done
