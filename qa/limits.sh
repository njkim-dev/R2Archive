set -euo pipefail
docker pull traefik:v3.7.19
for kind in control split; do
  node qa/proxy.mjs "$kind" > proxy.json
  docker run --name edge --network host -v "$PWD/proxy.json:/etc/traefik/routes.json:ro" -d traefik:v3.7.19 --entrypoints.browser.address=127.0.0.1:3443 --providers.file.filename=/etc/traefik/routes.json --log.level=ERROR
  curl -kfsS --retry 4 --retry-connrefused -H "X-R2Archive-Test: 1" https://127.0.0.1:3443/api/health/ready
  node qa/rate.mjs "$kind" | tee "proof/$kind.txt"
  docker stop edge
  docker rm edge
done
