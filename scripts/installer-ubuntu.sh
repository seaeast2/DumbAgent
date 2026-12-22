#!/usr/bin/env bash
# Build a native package without installing it on the build machine.
set -euo pipefail
cd "$(dirname "$0")/.."
umask 022
usage() { echo "Usage: $0 [--cpu] [--media|--voice]"; }
for arg in "$@"; do
    case "$arg" in
        -h|--help) usage; exit 0 ;;
        --cpu|--voice|--media|--release) ;;
        *) usage >&2; exit 2 ;;
    esac
done
for tool in dpkg-deb dpkg-shlibdeps dpkg-architecture desktop-file-validate; do
    command -v "$tool" >/dev/null || { echo "Missing $tool. Install dpkg-dev and desktop-file-utils." >&2; exit 1; }
done
[[ $(dpkg-architecture -qDEB_HOST_ARCH) == amd64 ]] || { echo "Ubuntu amd64 required" >&2; exit 1; }

out="$PWD/target/package/release"
mkdir -p "$out"
tmp=$(mktemp -d "$out/.deb.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
# Use this invocation's exact portable package, even with other builds present.
./scripts/package-ubuntu.sh "$@" | tee "$tmp/build.log"
archive=$(tail -n 1 "$tmp/build.log")
base=$(basename "$archive" .tar.gz)
(cd "$out" && sha256sum -c "$base.tar.gz.sha256")
tar -xzf "$archive" -C "$tmp"
payload="$tmp/$base"
(cd "$payload" && sha256sum -c SHA256SUMS)
read -r version variant < <(python3 - "$payload/build.json" <<'PY'
import json, sys
m = json.load(open(sys.argv[1]))
r = m['runner']
if not m['runner_bundled'] or m['models_bundled'] or m['profile'] != 'release':
    sys.exit('Unexpected package manifest')
print(m['version'], r['device'] + '-' + r['kind'])
PY
)
version="$version+$(date -u +%Y%m%d%H%M%S)"
package="dumbagent_${version}_${variant}_amd64.deb"
# Keep epoch 1 in dpkg metadata so 0.0.1 upgrades the earlier 0.1.0 builds.
deb_version="1:$version"
root="$tmp/debian/dumbagent"
mkdir -p "$root"/{opt,DEBIAN,usr/bin,usr/share/applications}
mv "$payload" "$root/opt/dumbagent"
ln -s ../../opt/dumbagent/dumbagent "$root/usr/bin/dumbagent"
cat > "$root/usr/bin/dumbagent-desktop" <<'LAUNCHER'
#!/bin/sh
set -eu
# A menu launch commonly starts in $HOME, which also contains private app data.
if [ "${1:-}" = --from-menu ] || [ "$PWD" = "$HOME" ] || [ "$PWD" = / ]; then
    if [ "${1:-}" = --from-menu ]; then shift; fi
    mkdir -p -m 700 "$HOME/DumbAgentWorkspace"
    cd "$HOME/DumbAgentWorkspace"
fi
exec /opt/dumbagent/dumbagent-desktop "$@"
LAUNCHER
chmod 755 "$root/usr/bin/dumbagent-desktop"
entry="$root/usr/share/applications/dumbagent.desktop"
install -m644 apps/desktop/assets/dumbagent.desktop "$entry"
icons="$root/usr/share/icons/hicolor"
install -Dm644 "$root/opt/dumbagent/dumbagent.svg" "$icons/scalable/apps/dumbagent.svg"
install -Dm644 apps/desktop/assets/dumbagent.png "$icons/128x128/apps/dumbagent.png"
desktop-file-validate "$entry"

# Resolve actual ELF dependencies, including ICU and the build host's libc ABI.
# A developer may have extracted Ubuntu FFmpeg locally without installing it.
lib="$PWD/.local/av/usr/lib/x86_64-linux-gnu"
cd "$tmp"
printf 'Source: dumbagent\n\nPackage: dumbagent\nArchitecture: amd64\n' > debian/control
extra=()
if [[ -d "$lib" && $variant != *-text ]]; then
    extra+=("-l$lib")
    for name in avcodec avformat avutil swresample swscale; do
        for path in "$lib/lib$name.so."[0-9]*; do
            [[ $path =~ \.so\.([0-9]+)$ && -e $path ]] || continue
            printf 'lib%s %s lib%s%s\n' "$name" "${BASH_REMATCH[1]}" "$name" "${BASH_REMATCH[1]}"
        done
    done > debian/shlibs.local
fi
deps=$(dpkg-shlibdeps -O "${extra[@]}" debian/dumbagent/opt/dumbagent/{dumbagent,dumbagent-desktop,runner/DumbRunner})
[[ $deps == shlibs:Depends=?* ]] || { echo 'Dependency resolution failed' >&2; exit 1; }
deps="${deps#shlibs:Depends=}, libvulkan1, libfontconfig1, libwayland-client0"
audio="pipewire-bin, libespeak-ng1, espeak-ng-data, python3"
if [[ $variant == *-text ]]; then
    recommends="Recommends: $audio"
else
    deps="$deps, $audio"
    recommends="Recommends: curl"
fi
cat > "$root/DEBIAN/control" <<CONTROL
Package: dumbagent
Version: $deb_version
Architecture: amd64
Section: utils
Priority: optional
Maintainer: DumbAgent <seaeast2@users.noreply.github.com>
Depends: $deps
$recommends
Installed-Size: $(du -sk "$root/opt" "$root/usr" | awk '{sum+=$1} END{print sum}')
Description: DumbAgent local desktop and CLI with DumbRunner ($variant)
 Local language model assistant. Model weights are not included.
CONTROL
dpkg-deb --root-owner-group -Zxz -z3 --build "$root" "$package"
dpkg-deb --info "$package"
mv "$package" "$out/"
cd "$out"
sha256sum "$package" > "$package.sha256"
echo "$out/$package"
