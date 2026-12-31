#!/usr/bin/env bash
# Builds VT-LINK for Linux and Windows (x86_64) and packs both into dist/.
# Needs: cargo, cargo-zigbuild with zig, the two rustup targets, python3.
# llvm-windres is optional: it adds the icon and version info to the exe.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD

die() { echo "build-release: $*" >&2; exit 1; }
for tool in cargo cargo-zigbuild python3; do
    command -v "$tool" >/dev/null || die "$tool is not in PATH"
done
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version *= *"\(.*\)"/\1/p' Cargo.toml)
[ -n "$version" ] || die "no version in Cargo.toml"

build=$(realpath -m "${CARGO_TARGET_DIR:-target}")
export TMPDIR=${TMPDIR:-$build/tmp}
mkdir -p "$build" "$TMPDIR" dist

# The glibc suffix lets the Linux binary run on distributions from 2020 on.
linux=x86_64-unknown-linux-gnu
# Keeps the builder's home path out of the binaries.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build"
windows=x86_64-pc-windows-gnu

# Cargo locks its target directory, so parallel builds need one each.
compile() { # name, target
    CARGO_TARGET_DIR="$build/$1" cargo zigbuild --release --locked -p vt-app --target "$2" -j8 >"$build/$1.log" 2>&1
}
stage=$(mktemp -d)
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$stage"' EXIT
trap 'exit 130' INT TERM

echo "Building VT-LINK $version (logs: $build/linux.log, $build/windows.log)"
compile linux "$linux.2.31" & linux_job=$!
compile windows "$windows" & windows_job=$!
failed=
wait "$linux_job" || failed+=" linux"
wait "$windows_job" || failed+=" windows"
for name in $failed; do echo "--- $name ---" >&2; tail -n 30 "$build/$name.log" >&2; done
[ -z "$failed" ] || die "build failed:$failed"

l=$stage/vt-link-$version-linux-x86_64
w=$stage/vt-link-$version-windows-x86_64
mkdir -p "$l/packaging" "$w"

install -m755 "$build/linux/$linux/release/vt-link" "$l/vt-link"
python3 packaging/third-party.py "$stage/THIRD-PARTY.txt"
cp README.md LICENSE "$stage/THIRD-PARTY.txt" "$l/"
cp -r packaging/linux "$l/packaging/"
[ ! -f packaging/icon.png ] || cp packaging/icon.png "$l/packaging/"

cp "$build/windows/$windows/release/vt-link.exe" README.md LICENSE "$stage/THIRD-PARTY.txt" packaging/windows/* "$w/"
# Notepad on older Windows versions needs CRLF.
sed -i 's/\r*$/\r/' "$w"/*.txt "$w"/*.md

cd "$stage"
tar --owner=0 --group=0 -czf "$root/dist/${l##*/}.tar.gz" "${l##*/}"
rm -f "$root/dist/${w##*/}.zip"
python3 -m zipfile -c "$root/dist/${w##*/}.zip" "${w##*/}"
ls -lh "$root/dist/${l##*/}.tar.gz" "$root/dist/${w##*/}.zip"
