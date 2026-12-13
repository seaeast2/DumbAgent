#!/usr/bin/env bash
set -euo pipefail
umask 077

[[ $(id -u) == 0 ]]
state="${XDG_DATA_HOME:-$HOME/.local/share}/dumbagent-searxng"
mkdir -p -- "$state"
exec >>"$state/dockerd.log" 2>&1
exec 9>"$state/dockerd.lock"
flock -n 9

# Reuse the distro's Docker data. Avoid starting a second daemon on it.
if pgrep -x dockerd >/dev/null; then
    printf 'Docker is already running in this distribution. Use its existing socket.\n' >&2
    exit 1
fi
if [[ ! -e /run/user/0 ]]; then
    install -d -m 0700 -o root -g root /run/user/0
fi
[[ $(stat -c '%u:%a' /run/user/0) == 0:700 ]]
export XDG_RUNTIME_DIR=/run/user/0
exec dockerd --host unix:///run/dumbagent-docker.sock
