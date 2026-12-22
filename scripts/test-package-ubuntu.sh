#!/usr/bin/env bash
# Run only on a trusted local build.
set -euo pipefail
archive=$(realpath "${1:?usage: test-package-ubuntu.sh ARCHIVE [GGUF]}")
name=$(basename "$archive" .tar.gz)
(cd "$(dirname "$archive")" && sha256sum -c "$name.tar.gz.sha256")
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
root="$tmp/$name"
tar -xzf "$archive" -C "$tmp"
(cd "$root" && sha256sum -c SHA256SUMS)
export DUMBAGENT_HOME="$tmp/새 데이터"
workspace="$tmp/한글 프로젝트"
mkdir "$workspace"
"$root/runner/DumbRunner" doctor
if result=$("$root/dumbagent" doctor --fast --workspace "$workspace" 2>&1); then
    echo 'Unexpected model found in model-free package' >&2
    exit 1
fi
echo "$result"
grep -Fq 'qwen25-coder-7b' <<<"$result"
if [[ -n ${2:-} ]]; then
    ln -s "$(realpath "$2")" "$root/models/qwen2.5-coder-7b-instruct-q4_k_m.gguf"
    "$root/dumbagent" doctor --fast --workspace "$workspace"
    timeout 240 "$root/dumbagent" exec --workspace "$workspace" --chat-only --stream \
        '대한민국의 수도는 어디인가요? 도시 이름만 답하세요.' | tee "$tmp/answer"
    grep -q '서울' "$tmp/answer"
fi
if [[ -n ${WAYLAND_DISPLAY:-} || -n ${DISPLAY:-} ]]; then
    timeout 45 "$root/dumbagent-desktop" --smoke-test
    if [[ -n ${WAYLAND_DISPLAY:-} && -n ${DISPLAY:-} ]]; then
        env -u WAYLAND_DISPLAY timeout 45 "$root/dumbagent-desktop" --smoke-test
    fi
fi
