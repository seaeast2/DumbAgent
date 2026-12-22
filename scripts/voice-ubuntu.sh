#!/usr/bin/env bash
# Launch the source build without changing the user's saved runner settings.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
release="$root/target/release"
if [[ ! -x "$release/dumbagent-desktop" ]] || ! grep -q '"kind": "voice"' "$release/runner/build.json"; then
    echo '먼저 ./scripts/build-ubuntu.sh --release --voice 를 실행하세요.' >&2
    exit 1
fi
av="$root/.local/av/usr/lib/x86_64-linux-gnu"
if [[ -d "$av" ]]; then
    export LD_LIBRARY_PATH="$av${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi
for name in Qwen3.5-9B-Q5_K_M.gguf whisper-tiny-Q8_0.gguf; do
    dest="$release/models/$name"
    for src in "$HOME/ai/models/$name" "$root/.local/weights/$name"; do
        if [[ ! -e "$dest" && ! -L "$dest" && -f "$src" ]]; then
            ln -s "$src" "$dest"
        fi
    done
    if [[ ! -f "$dest" ]]; then
        echo "모델 파일을 준비하세요. $dest" >&2
        exit 1
    fi
done
exec "$release/dumbagent-desktop" "$@"
