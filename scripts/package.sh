#!/usr/bin/env bash
# Builds the release program and packs it into dist/.
# Usage: scripts/package.sh   (Linux, or Windows in Git Bash)
set -euo pipefail
cd "$(dirname "$0")/.."

export MSYS2_ENV_CONV_EXCL=CARGO_ENCODED_RUSTFLAGS

case "$(uname -s)" in
  Linux)
    platform=linux-x64 triple=x86_64-unknown-linux-gnu exe=reader
    lib=pdfium/linux-x64/lib/libpdfium.so
    about_triple=x86_64-unknown-linux-musl
    about_sha=3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4
    native() { printf '%s' "$1"; }
    ;;
  MINGW* | MSYS*)
    platform=windows-x64 triple=x86_64-pc-windows-msvc exe=reader.exe
    lib=pdfium/win-x64/bin/pdfium.dll
    about_triple=x86_64-pc-windows-msvc
    about_sha=9e2942533ef1c592c4a70bdb384cae1550a3f5fc9ae40379b6662e3d2f16fe02
    native() { cygpath -w "$1"; }
    ;;
  *) echo "unsupported system" >&2; exit 1 ;;
esac
pdfium=pdfium/${platform/windows/win}
[ -f "$lib" ] || scripts/fetch-pdfium.sh "${platform/windows/win}"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name=papir-$version-$platform
out=dist/$name
target=${CARGO_TARGET_DIR:-$PWD/target}
cargo_home=${CARGO_HOME:-$HOME/.cargo}

# No paths of this machine in the program.
flags=(
  "--remap-path-prefix=$(native "$cargo_home")=/papir-cargo"
  "--remap-path-prefix=$(native "$PWD")=/papir-src"
  "--remap-path-prefix=$(native "$target")=/papir-target"
)
# Windows: no Visual C++ redistributable needed.
[ "$platform" = windows-x64 ] && flags+=("-Ctarget-feature=+crt-static")
CARGO_ENCODED_RUSTFLAGS=$(IFS=$'\x1f'; echo "${flags[*]}") \
  cargo build --locked --release --bin reader --target "$triple"

rm -rf "$out" "dist/$name".{tar.gz,zip}{,.sha256}
mkdir -p "$out/licenses/pdfium" "$out/licenses/fonts" "$out/licenses/rust-std"
cp "$target/$triple/release/$exe" "$lib" "$out/"
cp scripts/package-readme.txt "$out/README.txt"
cp LICENSE.md "$out/"

# Licences: PDFium and its parts.
cp "$pdfium/LICENSE" "$pdfium/VERSION" "$out/licenses/pdfium/"
cp -r "$pdfium/licenses/." "$out/licenses/pdfium/"

# Rust crates linked for this target.
tool=$target/tools/cargo-about-0.9.3-$about_triple
# Run it, not just look for the folder: the CI cache can restore that empty.
if ! "$tool/cargo-about" --version >/dev/null 2>&1; then
  mkdir -p "$target/tools"
  curl -fsSL --retry 3 -o "$tool.tar.gz" \
    "https://github.com/EmbarkStudios/cargo-about/releases/download/0.9.3/${tool##*/}.tar.gz"
  echo "$about_sha  $tool.tar.gz" | sha256sum -c - >/dev/null
  tar -xzf "$tool.tar.gz" -C "$target/tools"
fi
about() { "$tool"/cargo-about generate --fail --locked -c about.toml --target "$triple" "$@"; }
about -o "$out/licenses/rust-crates.txt" scripts/about.hbs
about -o "$target/crates.list" scripts/about-crates.hbs

# Notices that the report above leaves out (NOTICE, COPYRIGHT, bundled parts).
notices=$out/licenses/rust-notices.txt
fonts=
while read -r crate crate_version manifest; do
  [ -n "$crate" ] || continue
  [ "$platform" = windows-x64 ] && manifest=$(cygpath -u "$manifest")
  dir=$(dirname "$manifest")
  [ "$crate" = epaint_default_fonts ] && fonts=$dir/fonts
  while read -r file; do
    printf '\n===== %s %s: %s\n\n' "$crate" "$crate_version" "${file#./}"
    cat "$dir/$file"
  done < <(cd "$dir" && find . -type f ! -name '*.rs' \( -iname 'NOTICE*' -o -iname 'COPYRIGHT*' \
    -o -iname 'COPYING*' -o -iname '*THIRD-PARTY*' -o -iname 'LICENSE-LIBM*' \
    -o -path './src/*' -iname 'LICENSE*' \) | LC_ALL=C sort)
done <"$target/crates.list" >"$notices"
# AccessKit's code derived from Chromium; the crates do not ship this file.
{
  printf '\n===== accesskit: LICENSE.chromium\n\n'
  cat scripts/licenses/accesskit-LICENSE.chromium
} >>"$notices"

# Fonts embedded by egui.
cp "$fonts"/*.txt "$out/licenses/fonts/"

# The Rust standard library.
doc=$(rustc --print sysroot)
[ "$platform" = windows-x64 ] && doc=$(cygpath -u "$doc")
doc=$doc/share/doc/rust
cp "$doc/COPYRIGHT-library.html" "$doc/licenses/MIT.txt" "$doc/licenses/Apache-2.0.txt" \
  "$out/licenses/rust-std/"

# Checks on what is shipped.
fail() { echo "package.sh: $*" >&2; exit 1; }
for path in "$HOME" "$PWD" "$cargo_home" "$target"; do
  forms=("$path/")
  [ "$platform" = windows-x64 ] && forms+=("$(cygpath -w "$path")" "$(cygpath -m "$path")")
  for form in "${forms[@]}"; do
    ! grep -aqF -- "$form" "$out/$exe" || fail "$exe contains the build path $form"
  done
done
! grep -aq DejaVu "$out/$exe" || fail "the test font DejaVu is in $exe"
if [ "$platform" = windows-x64 ]; then
  ! grep -aiqE '(vcruntime|msvcp)[0-9_]*\.dll|api-ms-win-crt' "$out/$exe" "$out/pdfium.dll" ||
    fail "needs the Visual C++ runtime"
fi

(cd "$out" && find . -type f ! -name SHA256SUMS -printf '%P\0' | LC_ALL=C sort -z |
  xargs -0 sha256sum >SHA256SUMS)

cd dist
if [ "$platform" = linux-x64 ]; then
  archive=$name.tar.gz
  tar --owner=0 --group=0 --numeric-owner -czf "$archive" "$name"
else
  archive=$name.zip
  # Git Bash has no zip; the tar that comes with Windows writes it.
  "$(cygpath -u "$SYSTEMROOT")/System32/tar.exe" -a -cf "$archive" "$name"
fi
sha256sum "$archive" >"$archive.sha256"
ls -l "$archive" "$name"
