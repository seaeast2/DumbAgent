#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if ! command -v cargo >/dev/null && [[ -f "$HOME/.cargo/env" ]]; then
    source "$HOME/.cargo/env"
fi
runner=third_party/DumbRunner
if [[ ! -f "$runner/CMakeLists.txt" ]]; then
    git submodule update --init -- "$runner"
fi
revision=$(git -C "$runner" rev-parse HEAD)
if [[ $revision != "$(git rev-parse ":$runner")" || -n $(git -C "$runner" status --porcelain) ]]; then
    echo "Package requires the clean, pinned DumbRunner revision." >&2
    exit 1
fi
./scripts/build-ubuntu.sh --release "$@"
variant=$(python3 -c 'import json; m=json.load(open("target/release/runner/build.json")); print(m["device"]+"-"+m["kind"])')
read -r product version < <(target/release/dumbagent --version)
[[ $product == dumbagent && -n $version ]]
name="DumbAgent-$version-ubuntu-x86_64-$variant-$(git rev-parse --short HEAD)-$(date -u +%Y%m%dT%H%M%SZ)"
out="$PWD/target/package/release"
dir="$out/$name"
mkdir -p "$out"
mkdir "$dir"
mkdir -p "$dir/runner/configs" "$dir/models"
install -m755 target/release/{dumbagent,dumbagent-desktop} "$dir/"
install -m755 target/release/runner/DumbRunner "$dir/runner/"
install -m644 target/release/runner/configs/text.json "$dir/runner/configs/"
install -m644 docs/runner-notices.txt "$dir/runner/"
install -m644 README.md "$dir/"
install -m644 apps/desktop/assets/dumbagent.svg "$dir/"
if [[ $variant == *-media || $variant == *-voice ]]; then
    install -m755 scripts/setup-media-models.py "$dir/"
fi
if [[ $variant == *-voice ]]; then
    mkdir -p "$dir/docs"
    install -m644 docs/2026-12-22_DumbAgent_로컬_음성_대화_completed.md "$dir/docs/"
    cp -R docs/voice-2026-12-22 "$dir/docs/"
fi
cargo metadata --offline --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu > "$dir/metadata.tmp"
python3 - "$dir" "$revision" "$version" <<'PY'
import json, pathlib, subprocess, sys
root = pathlib.Path(sys.argv[1])
metadata = root / 'metadata.tmp'
packages = json.loads(metadata.read_text())['packages']
metadata.unlink()
for name in ('dumbagent-cli', 'dumbagent-desktop'):
    if next(p['version'] for p in packages if p['name'] == name) != sys.argv[3]:
        sys.exit(f'{name} version does not match the built CLI')
def git(*args):
    return subprocess.check_output(['git', *args], text=True).strip()
manifest = dict(product='DumbAgent', profile='release', target='x86_64-unknown-linux-gnu',
                version=sys.argv[3],
                base_commit=git('rev-parse','HEAD'), uncommitted_changes=bool(git('status','--porcelain')),
                runner=json.loads(pathlib.Path("target/release/runner/build.json").read_text()),
                runner_bundled=True, runner_commit=sys.argv[2], models_bundled=False)
(root/'build.json').write_text(json.dumps(manifest, indent=2)+'\n')
with (root/'THIRD_PARTY_NOTICES.txt').open('w') as out:
    for p in packages:
        if not p['source']:
            continue
        print(p['name'], p['version'], p['license'], file=out)
        for f in sorted(pathlib.Path(p['manifest_path']).parent.iterdir()):
            if f.name.upper().startswith(('LICENSE','LICENCE','COPYING','NOTICE','COPYRIGHT')) and f.is_file() and not f.is_symlink() and f.stat().st_size <= 524288:
                print(f.read_text(errors='replace'), file=out)
PY
(
    cd "$dir"
    find . -type f ! -name SHA256SUMS -print0 | sort -z | xargs -0 sha256sum > SHA256SUMS
)
cd "$out"
tar -czf "$name.tar.gz" "$name"
sha256sum "$name.tar.gz" > "$name.tar.gz.sha256"
echo "$out/$name.tar.gz"
