#!/usr/bin/env bash
# Docker image smoke test (#12): builds the image, runs it with dummy Azure settings,
# and checks the site, the live manifest, non-root, TLS to Entra, and no snapshots inside.
# Usage: tests/docker/smoke.sh. IMAGE overrides the tag; SKIP_BUILD=1 tests an existing image.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
image=${IMAGE:-ktpm-atlas:smoke}
zero=00000000-0000-0000-0000-000000000000
name=ktpm-smoke-$$
fail() { echo "FAIL: $*" >&2; exit 1; }
tmp=$(mktemp)
cleanup() { docker rm -f "$name" >/dev/null 2>&1 || true; rm -f "$tmp"; }
trap cleanup EXIT

# .dockerignore: a snapshot in any allowlisted directory must stay out of the build
# context. Checked on a throwaway context with this repo's .dockerignore and marker files.
ctx=$(mktemp -d)
cleanup_ctx() { rm -rf "$ctx"; }
trap 'cleanup; cleanup_ctx' EXIT
cp "$root/.dockerignore" "$ctx/"
for d in . public public/data assets src src/components server server/src; do
  mkdir -p "$ctx/$d"
  echo '{"value":[]}' >"$ctx/$d/ktpm-probe.json"
done
echo keep >"$ctx/public/keep.txt"
printf 'FROM scratch\nCOPY . /ctx/\n' >"$ctx/Dockerfile.probe"
probe=ktpm-ctx-probe-$$
docker build -q -f "$ctx/Dockerfile.probe" -t "$probe" "$ctx" >/dev/null
listing=$(docker create --name "$probe" "$probe" true >/dev/null && docker export "$probe" | tar -t) || fail "context probe"
docker rm "$probe" >/dev/null; docker rmi "$probe" >/dev/null
grep -qx 'ctx/public/keep.txt' <<<"$listing" || fail "context probe copied nothing; the check is broken"
leaked=$(grep 'ktpm-probe\.json' <<<"$listing" || true)
[[ -z $leaked ]] || fail "snapshots enter the build context: $leaked"
echo "ok   .dockerignore keeps ktpm-*.json out of the build context"

if [[ ${SKIP_BUILD:-0} != 1 ]]; then
  docker build --progress=plain -t "$image" "$root"
fi

# Dummy service principal: Entra must answer (AADSTS…) over TLS from inside the container.
docker run -d --name "$name" --read-only --cap-drop ALL -p 127.0.0.1::8080 \
  -e AZURE_SUBSCRIPTION_ID=$zero -e AZURE_TENANT_ID=$zero -e AZURE_CLIENT_ID=$zero \
  -e AZURE_CLIENT_SECRET=not-a-secret -e KTPM_REGIONS=eastus "$image" >/dev/null
port=$(docker port "$name" 8080/tcp | head -1 | sed 's/.*://')
base=http://127.0.0.1:$port

for _ in $(seq 100); do
  curl -fsS -o /dev/null "$base/data/manifest.json" 2>/dev/null && break
  [[ $(docker inspect -f '{{.State.Running}}' "$name") == true ]] || { docker logs "$name" >&2; fail "container exited"; }
  sleep 0.1
done

manifest=$(curl -fsS "$base/data/manifest.json") || fail "manifest unreachable"
[[ $manifest == '{"live":true,"regions":["eastus"]}' ]] || fail "manifest: $manifest"
echo "ok   manifest is live"

index=$(curl -fsS "$base/") || fail "/ unreachable"
[[ $index == *'<html'* ]] || fail "/ does not serve the site"
script=$(grep -oE 'src="[^"]+\.js"' <<<"$index" | head -1 | sed 's/^src="//; s/"$//') || true
[[ -n $script ]] || fail "no script tag in index.html"
curl -fsS -o /dev/null "$base/${script#/}" || fail "site script $script not served"
echo "ok   site served"

uid=$(docker top "$name" -eo pid,uid | awk 'NR == 2 { print $2 }') || fail "docker top failed"
[[ $uid == 65532 ]] || fail "server runs as uid $uid, not nonroot (65532)"
echo "ok   runs as nonroot"

code=$(curl -sS -o "$tmp" -w '%{http_code}' --max-time 60 "$base/data/ktpm-eastus.json")
body=$(cat "$tmp")
[[ $code == 502 ]] || fail "region with dummy credentials: HTTP $code, want 502"
grep -q AADSTS <<<"$body" || fail "no Entra (AADSTS) error, so TLS to Entra may be broken: ${body:0:300}"
echo "ok   TLS to Entra works (dummy credentials refused with AADSTS)"

files=$(docker export "$name" | tar -t)
grep -E '(^|/)ktpm-[^/]*\.json$' <<<"$files" && fail "usage snapshot inside the image"
grep -qx 'app/ktpm-server' <<<"$files" || fail "app/ktpm-server missing"
echo "ok   no usage snapshots in the image"
# Starts with nothing but a subscription ID: the default regions, no credential needed to serve.
docker rm -f "$name" >/dev/null
docker run -d --name "$name" --read-only --cap-drop ALL -p 127.0.0.1::8080 \
  -e AZURE_SUBSCRIPTION_ID=$zero "$image" >/dev/null
port=$(docker port "$name" 8080/tcp | head -1 | sed 's/.*://')
for _ in $(seq 100); do
  manifest=$(curl -fsS "http://127.0.0.1:$port/data/manifest.json" 2>/dev/null) && break
  [[ $(docker inspect -f '{{.State.Running}}' "$name") == true ]] || { docker logs "$name" >&2; fail "container exited with only AZURE_SUBSCRIPTION_ID"; }
  sleep 0.1
done
[[ $manifest == '{"live":true,"regions":["eastus","eastus2","westus","westus2","westus3"]}' ]] \
  || fail "subscription-only manifest: ${manifest:-none}"
echo "ok   starts with only AZURE_SUBSCRIPTION_ID"

# docker stop sends SIGTERM: the server must exit cleanly, well inside the grace period.
start=$(date +%s)
docker stop -t 20 "$name" >/dev/null
took=$(( $(date +%s) - start ))
code=$(docker inspect -f '{{.State.ExitCode}}' "$name")
(( took < 10 )) && [[ $code == 0 ]] || fail "docker stop took ${took}s, exit code $code; want prompt exit 0"
echo "ok   stops cleanly on SIGTERM (${took}s)"
echo "smoke: all checks passed"
