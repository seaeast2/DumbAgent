#!/usr/bin/env bash
# Run only on a trusted local build.
set -euo pipefail
archive=$(realpath "${1:?usage: test-package-ubuntu.sh ARCHIVE [GGUF_OR_MODEL_DIRECTORY]}")
name=$(basename "$archive")
(cd "$(dirname "$archive")" && sha256sum -c "$name.sha256")
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
if [[ $name == *.deb ]]; then
    [[ $(dpkg-deb -f "$archive" Package) == dumbagent ]]
    [[ $(dpkg-deb -f "$archive" Architecture) == amd64 ]]
    dpkg-deb -x "$archive" "$tmp"
    root="$tmp/opt/dumbagent"
    [[ $(realpath "$tmp/usr/bin/dumbagent") == "$root/dumbagent" ]]
    [[ -x "$tmp/usr/bin/dumbagent-desktop" ]]
    sh -n "$tmp/usr/bin/dumbagent-desktop"
    entry="$tmp/usr/share/applications/dumbagent.desktop"
    desktop-file-validate "$entry"
    grep -Fxq 'Icon=dumbagent' "$entry"
    grep -Fxq 'StartupWMClass=dumbagent' "$entry"
    icons="$tmp/usr/share/icons/hicolor"
    cmp "$root/dumbagent.svg" "$icons/scalable/apps/dumbagent.svg"
    [[ -s "$icons/128x128/apps/dumbagent.png" ]]
    [[ -z $(find "$root" -iname '*.gguf' -print -quit) ]]
else
    root="$tmp/${name%.tar.gz}"
    tar -xzf "$archive" -C "$tmp"
fi
(cd "$root" && sha256sum -c SHA256SUMS)
export DUMBAGENT_HOME="$tmp/새 데이터"
workspace="$tmp/한글 프로젝트"
mkdir "$workspace"
version=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["version"])' "$root/build.json")
[[ $("$root/dumbagent" --version) == "dumbagent $version" ]]
if [[ $name == *.deb ]]; then
    deb_version=$(dpkg-deb -f "$archive" Version)
    [[ ${deb_version#*:} == "$version+"* && $name == "dumbagent_${deb_version#*:}_"*.deb ]]
else
    [[ $name == "DumbAgent-$version-ubuntu-"*.tar.gz ]]
fi
"$root/runner/DumbRunner" doctor
if result=$("$root/dumbagent" doctor --fast --workspace "$workspace" 2>&1); then
    echo 'Unexpected model found in model-free package' >&2
    exit 1
fi
echo "$result"
read -r model backend kind < <(python3 - "$root" <<'PYTHON'
import json, pathlib, sys
root = pathlib.Path(sys.argv[1])
runner = json.loads((root/'build.json').read_text())['runner']
text = json.loads((root/'runner/configs/text.json').read_text())['text']
expected = 'auto' if runner['device'] == 'cuda' else 'cpu'
if text['backend'] != expected:
    sys.exit('Wrong backend in packaged config')
print(text['id'], runner['device'], runner['kind'])
PYTHON
)
grep -Fq "$model" <<<"$result"
if [[ -n ${2:-} ]]; then
    if [[ $kind == voice ]]; then
        for file in Qwen3.5-9B-Q5_K_M.gguf whisper-tiny-Q8_0.gguf; do
            ln -s "$(realpath -e "$2/$file")" "$root/models/$file"
        done
        python3 "$root/setup-media-models.py" "$root" --verify-only
        # Exercise Korean synthesis and the packaged speech model without a microphone.
        /usr/bin/python3 -I "$(dirname "$0")/../apps/desktop/src/voice/synthesize.py" \
            <<< '감사합니다.' > "$tmp/audio.pcm"
        python3 - "$tmp/audio.pcm" "$workspace/speech.wav" <<'PYTHON'
import pathlib, sys, wave
pcm = pathlib.Path(sys.argv[1]).read_bytes()
if not any(pcm):
    sys.exit('Expected non-silent Korean speech')
with wave.open(sys.argv[2], 'wb') as wav:
    wav.setparams((1, 2, 22050, 0, 'NONE', ''))
    wav.writeframes(pcm)
PYTHON
        timeout 90 "$root/dumbagent" exec --workspace "$workspace" --read-only --json \
            '/tool transcribe {"path":"speech.wav"}' > "$tmp/speech"
        python3 - "$tmp/speech" <<'PYTHON'
import json, sys
events = [json.loads(line) for line in open(sys.argv[1])]
answer = next(e['text'] for e in events if e['type'] == 'answer_ready')
if events[-1].get('status') != 'success' or not json.loads(answer)['text'].strip():
    sys.exit('Packaged speech recognition failed')
print('Transcribed local test speech:', json.loads(answer)['text'])
PYTHON
    elif [[ $kind == media ]]; then
        for file in Qwen3.5-0.8B-Q4_K_M.gguf mmproj-Qwen3.5-0.8B-F16.gguf whisper-tiny-Q8_0.gguf; do
            ln -s "$(realpath -e "$2/$file")" "$root/models/$file"
        done
    else
        ln -s "$(realpath -e "$2")" "$root/models/qwen2.5-coder-7b-instruct-q4_k_m.gguf"
    fi
    "$root/dumbagent" doctor --fast --workspace "$workspace"
    timeout 240 "$root/dumbagent" exec --workspace "$workspace" --chat-only --json \
        '대한민국의 수도는 어디인가요? 도시 이름만 답하세요.' > "$tmp/answer"
    python3 - "$tmp/answer" "${EXPECT_DEVICE:-$backend}" <<'PYTHON'
import json, sys
events = [json.loads(line) for line in open(sys.argv[1])]
if events[-1].get('status') != 'success' or not any(e.get('type')=='answer_ready' and '서울' in e['text'] for e in events):
    sys.exit('Packaged inference failed')
event = next(e for e in events if e['type']=='model_finished')
print(json.dumps(event, ensure_ascii=False))
stats = event['stats']
if sys.argv[2] not in ('cuda','cpu') or (stats['gpu_layers'] > 0) != (sys.argv[2] == 'cuda') or stats['gpu_layers'] + stats['cpu_layers'] <= 0:
    sys.exit('Unexpected CPU/GPU placement')
PYTHON
fi
if [[ -n ${WAYLAND_DISPLAY:-} || -n ${DISPLAY:-} ]]; then
    timeout 45 "$root/dumbagent-desktop" --smoke-test
    timeout 45 "$root/dumbagent-desktop" --smoke-test-rich
    if [[ -n ${WAYLAND_DISPLAY:-} && -n ${DISPLAY:-} ]]; then
        env -u WAYLAND_DISPLAY timeout 45 "$root/dumbagent-desktop" --smoke-test
        env -u WAYLAND_DISPLAY timeout 45 "$root/dumbagent-desktop" --smoke-test-rich
    fi
fi
