#!/usr/bin/env bash
# Run the local Q5 model without changing the saved runner profile.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
av="$root/.local/av/usr/lib/x86_64-linux-gnu"
if [[ -d "$av" ]]; then
    export LD_LIBRARY_PATH="$av${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi
if [[ -x "$root/.local/ocr/usr/bin/tesseract" ]]; then
    ocr="$root/.local/ocr/usr"
    export PATH="$ocr/bin:$PATH"
    export LD_LIBRARY_PATH="$ocr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    export TESSDATA_PREFIX="$ocr/share/tesseract-ocr/5/tessdata"
fi
exec "$root/target/release/dumbagent" --runner "$root/target/release/runner/DumbRunner" \
    --runner-config "$root/docs/qwen35-9b-q5.json" --model q9 "$@"
