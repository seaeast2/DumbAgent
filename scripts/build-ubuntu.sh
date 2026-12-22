#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

profile=debug
device=cuda
kind=text
for arg in "$@"; do
    case "$arg" in
        --release) profile=release ;;
        --cpu) device=cpu ;;
        --media|--voice)
            if [[ $kind != text && $kind != "${arg#--}" ]]; then
                echo "Choose either --media or --voice" >&2
                exit 2
            fi
            kind=${arg#--} ;;
        --help|-h) echo "Usage: $0 [--release] [--cpu] [--media|--voice]"; exit 0 ;;
        *) echo "Usage: $0 [--release] [--cpu] [--media|--voice]" >&2; exit 2 ;;
    esac
done

if ! command -v cargo >/dev/null && [[ -f "$HOME/.cargo/env" ]]; then
    source "$HOME/.cargo/env"
fi

# Ubuntu desktops can have the runtime libraries without the development packages.
if ! pkg-config --exists fontconfig; then
    export RUST_FONTCONFIG_DLOPEN=1
fi

for name in xkbcommon xkbcommon-x11; do
    if [[ ! -f "$(cc -print-file-name="lib$name.so")" ]]; then
        library=$(cc -print-file-name="lib$name.so.0")
        if [[ ! -f "$library" ]]; then
            echo "Install lib$name-dev with apt." >&2
            exit 1
        fi
        mkdir -p .local/ubuntu-lib
        ln -sfn "$library" ".local/ubuntu-lib/lib$name.so"
        export LIBRARY_PATH="$PWD/.local/ubuntu-lib${LIBRARY_PATH:+:$LIBRARY_PATH}"
    fi
done

runner=third_party/DumbRunner
if [[ ! -f "$runner/CMakeLists.txt" ]]; then
    git submodule update --init -- "$runner"
fi
"$runner/scripts/setup-server.sh"
build="target/runner-linux-$device-$kind"
options=()
cuda=OFF
media=OFF
arch=
if [[ $device == cuda ]]; then
    if ! command -v nvcc >/dev/null; then
        echo "CUDA Toolkit required. Use --cpu for a CPU-only build." >&2
        exit 1
    fi
    arch=${DUMBAGENT_CUDA_ARCH:-}
    if [[ -z $arch ]]; then
        arch=$(nvidia-smi --query-gpu=compute_cap --format=csv,noheader | tr -d . | sort -u | paste -sd ';') || true
    fi
    if [[ ! $arch =~ ^[0-9]+(\;[0-9]+)*$ ]]; then
        echo "Set DUMBAGENT_CUDA_ARCH (e.g. 120) or use --cpu." >&2
        exit 1
    fi
    cuda=ON
    options+=("-DCMAKE_CUDA_ARCHITECTURES=$arch")
fi
if [[ $kind == media || $kind == voice ]]; then
    media=ON
    if [[ -d .local/av/usr/lib/x86_64-linux-gnu/pkgconfig ]]; then
        av="$PWD/.local/av/usr"
        export PKG_CONFIG_PATH="$av/lib/x86_64-linux-gnu/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
        export LD_LIBRARY_PATH="$av/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
        export PATH="$av/bin:$PATH"
    fi
fi
# Optional user-local extraction of Ubuntu's libicu-dev package.
if [[ -d .local/icu/usr/include/unicode ]]; then
    options+=("-DICU_ROOT=$PWD/.local/icu/usr" "-DCMAKE_LIBRARY_PATH=$PWD/.local/icu/usr/lib/x86_64-linux-gnu")
fi
cmake -S "$runner" -B "$build" -G Ninja -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_SKIP_RPATH=ON -DDR_SERVER=ON -DDR_CUDA="$cuda" -DDR_MEDIA="$media" "${options[@]}"
cmake --build "$build" --parallel "${JOBS:-4}"
ctest --test-dir "$build" --output-on-failure

export CARGO_TARGET_DIR="$PWD/target"
cargo build --locked --workspace --profile "${profile/debug/dev}"
install -Dm755 "$build/DumbRunner" "target/$profile/runner/DumbRunner"
python3 - "$build" "target/$profile/runner" "$device" "$kind" "$arch" <<'PYTHON'
import json, pathlib, re, sys
build, dest = map(pathlib.Path, sys.argv[1:3])
device, kind, arch = sys.argv[3:]
if kind == 'voice':
    config = json.loads(pathlib.Path('docs/qwen35-9b-q5.json').read_text())
    speech = json.loads(pathlib.Path('third_party/DumbRunner/configs/multimodal.json').read_text())['speech']
    speech['path'] = '../../models/' + pathlib.Path(speech['path']).name
    speech['backend'] = 'cpu'
    config['speech'] = speech
elif kind == 'media':
    source = pathlib.Path('third_party/DumbRunner/configs/multimodal.json')
    config = json.loads(source.read_text())
    config.pop('radio', None)
    for role in ('text', 'speech', 'vision'):
        config[role]['path'] = '../../models/' + pathlib.Path(config[role]['path']).name
        if device == 'cpu':
            config[role]['backend'] = 'cpu'
else:
    config = json.loads(pathlib.Path('docs/qwen25-coder-7b.json').read_text())
config['text']['backend'] = 'auto' if device == 'cuda' else 'cpu'
version = None
if device == 'cuda':
    compiler = max((build/'CMakeFiles').glob('*/CMakeCUDACompiler.cmake'), key=lambda p:p.stat().st_mtime)
    version = re.search(r'set\(CMAKE_CUDA_COMPILER_VERSION "([^"]+)"',compiler.read_text())[1]
info = dict(device=device, kind=kind, cuda_version=version, cuda_architectures=arch.split(';') if arch else [])
(dest/'configs').mkdir(exist_ok=True)
(dest/'configs/text.json').write_text(json.dumps(config, indent=2)+'\n')
(dest/'build.json').write_text(json.dumps(info, indent=2)+'\n')
PYTHON
mkdir -p "target/$profile/models"
# Keep stable names for launchers and package contents.
read -r product version < <("target/$profile/dumbagent" --version)
[[ $product == dumbagent && -n $version ]]
for binary in dumbagent dumbagent-desktop; do
    ln -fT "target/$profile/$binary" "target/$profile/$binary-$version"
    echo "Built target/$profile/$binary-$version"
done
