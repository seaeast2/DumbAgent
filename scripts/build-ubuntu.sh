#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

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

profile=debug
if [[ ${1:-} == --release ]]; then
    profile=release
    shift
fi
if (( $# )); then
    echo "Usage: $0 [--release]" >&2
    exit 2
fi
runner=third_party/DumbRunner
if [[ ! -f "$runner/CMakeLists.txt" ]]; then
    git submodule update --init -- "$runner"
fi
"$runner/scripts/setup-server.sh"
build=target/runner-linux
options=()
# Optional user-local extraction of Ubuntu's libicu-dev package.
if [[ -d .local/icu/usr/include/unicode ]]; then
    options+=("-DICU_ROOT=$PWD/.local/icu/usr" "-DCMAKE_LIBRARY_PATH=$PWD/.local/icu/usr/lib/x86_64-linux-gnu")
fi
cmake -S "$runner" -B "$build" -G Ninja -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_SKIP_RPATH=ON -DDR_SERVER=ON -DDR_CUDA=OFF "${options[@]}"
cmake --build "$build" --parallel "${JOBS:-4}"
ctest --test-dir "$build" --output-on-failure

export CARGO_TARGET_DIR="$PWD/target"
cargo build --locked --workspace --profile "${profile/debug/dev}"
install -Dm755 "$build/DumbRunner" "target/$profile/runner/DumbRunner"
install -Dm644 docs/qwen25-coder-7b.json "target/$profile/runner/configs/text.json"
mkdir -p "target/$profile/models"
