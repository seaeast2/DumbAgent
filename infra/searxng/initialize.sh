#!/usr/bin/env bash
set -euo pipefail
umask 077

templates=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
state="${XDG_DATA_HOME:-$HOME/.local/share}/dumbagent-searxng"
image=docker.io/searxng/searxng
socket=${1:-/var/run/docker.sock}

# Compose runs against the Linux daemon in the selected WSL distribution.
unset DOCKER_CONTEXT DOCKER_HOST SEARXNG_DIGEST
if [[ $socket != /* || ! -S $socket ]]; then
    printf 'Docker Unix socket not found: %s\n' "$socket" >&2
    exit 1
fi
docker() {
    command docker --host "unix://$socket" "$@"
}

version=$(docker version --format '{{.Server.Version}}')
if [[ ! $version =~ ^([0-9]+)\. ]] || (( BASH_REMATCH[1] < 28 )); then
    printf 'Docker Engine 28 or newer is required for the localhost binding (found %s).\n' "$version" >&2
    exit 1
fi
docker compose version
mkdir -p -- "$state/config"
exec 9>"$state/install.lock"
flock -x 9
cd -- "$state"

if [[ ! -f .env ]]; then
    docker pull "$image:latest"
    pinned=$(docker image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' "$image:latest" |
        awk '/^(docker.io\/)?searxng\/searxng@sha256:/ && !found {print; found=1}')
    digest=${pinned##*@}
    [[ $digest =~ ^sha256:[0-9a-f]{64}$ ]] || { printf 'Missing SearXNG image digest.\n' >&2; exit 1; }
    printf 'SEARXNG_DIGEST=%s\n' "$digest" > .env.tmp
    mv -- .env.tmp .env
fi
if [[ ! -f config/settings.yml ]]; then
    key=$(od -An -N32 -tx1 /dev/urandom | tr -d ' \n')
    [[ $key =~ ^[0-9a-f]{64}$ ]]
    sed "s/__GENERATE_ON_FIRST_INSTALL__/$key/" "$templates/settings.yml.template" > config/settings.yml.tmp
    mv -- config/settings.yml.tmp config/settings.yml
fi
if ! grep -Eq '^[[:space:]]+secret_key:[[:space:]]*[^[:space:]]+' config/settings.yml ||
    grep -Eq "__GENERATE_ON_FIRST_INSTALL__|secret_key:[[:space:]]*(\"\"|''|null|~)?[[:space:]]*(#.*)?$" config/settings.yml; then
    printf 'Set a non-empty SearXNG secret key in the local settings first.\n' >&2
    exit 1
fi
if ! [[ $(cat .env) =~ ^SEARXNG_DIGEST=sha256:[0-9a-f]{64}$ ]]; then
    printf 'Invalid SearXNG digest in .env.\n' >&2
    exit 1
fi

cp -- "$templates/compose.yaml" compose.yaml
docker compose config --quiet
restored=
if [[ ${2:-standard} == restart-restored ]]; then
    restored=$(docker compose ps -q --status running searxng)
fi
docker compose up -d
if [[ -n $restored ]] && command -v curl >/dev/null; then
    # Leave a cold worker time to start. Re-publish only when its own HTTP
    # listener responds and the Docker-published address still fails.
    address=$(docker inspect --format '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$restored")
    if [[ $address =~ ^[0-9]+(\.[0-9]+){3}$ ]]; then
        deadline=$((SECONDS + 150))
        while (( SECONDS < deadline )); do
            if curl --noproxy '*' --fail --silent --max-time 2 --output /dev/null http://127.0.0.1:18080/; then
                break
            fi
            if curl --noproxy '*' --fail --silent --max-time 2 --output /dev/null "http://$address:8080/"; then
                docker compose restart searxng
                break
            fi
            sleep 2
        done
    fi
fi
[[ $(docker compose port searxng 8080) == 127.0.0.1:18080 ]]
docker compose ps
docker compose images searxng
printf 'SearXNG state: %s\n' "$state"
