#!/usr/bin/env bash
# Local, loopback-only SearXNG for DumbAgent. No global Python installation.
set -euo pipefail
cd "$(dirname "$0")/.."
base=$PWD/.local
rev=7338ddb4683a620c534c4803b7c29dc091949131
case "${1:-start}" in
install)
    mkdir -p "$base"
    if [[ ! -d $base/searxng ]]; then
        git init "$base/searxng"
        git -C "$base/searxng" fetch --depth=1 https://github.com/searxng/searxng.git "$rev"
        git -C "$base/searxng" checkout --detach FETCH_HEAD
    fi
    [[ $(git -C "$base/searxng" rev-parse HEAD) == "$rev" ]]
    python3 -m venv "$base/search-venv"
    "$base/search-venv/bin/pip" install -r "$base/searxng/requirements.txt"
    ;;
start)
    exec systemd-run --user --unit=dumbagent-searxng --collect --quiet \
        --property=UMask=0077 "$PWD/scripts/searxng-ubuntu.sh" serve
    ;;
stop) exec systemctl --user stop dumbagent-searxng ;;
serve)
    umask 077
    export SEARXNG_SETTINGS_PATH="$PWD/scripts/searxng-ubuntu.yml"
    export SEARXNG_SECRET="$(python3 -c 'import secrets; print(secrets.token_hex(32))')"
    export XDG_CACHE_HOME="$base/search-cache"
    cd "$base/searxng"
    exec "$base/search-venv/bin/python" -m searx.webapp
    ;;
*) echo "Usage: $0 install|start|stop|serve" >&2; exit 2 ;;
esac
