#!/bin/bash
# AEGIS — Windows x64 build (portable folder, no installer) cross-compiled on a Mac.
# Target x86_64-pc-windows-gnu, linker zig (pip "ziglang" + cargo-zigbuild), resources with
# "zig rc" through a windres shim. The official installers (.exe NSIS, .msi) are still built
# on a native Windows runner by the CI (.github/workflows/build.yml).
#
# Prerequisites (once):
#   rustup target add x86_64-pc-windows-gnu
#   python3 -m pip install --user ziglang
#   cargo install --locked cargo-zigbuild
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TRIPLE=x86_64-pc-windows-gnu
# Build outside the exFAT drive (AppleDouble "._*" files break the Tauri build).
ENGINE_TARGET="${ENGINE_TARGET:-$HOME/Library/Caches/aegis-win-target}"
APP_TARGET="${APP_TARGET:-$HOME/Library/Caches/aegis-desktop-target}"
OUT="${OUT:-$ROOT/RELEASES/v1-windows/AEGIS-V1-windows-x64}"

SHIM="$(mktemp -d)"
trap 'rm -rf "$SHIM"' EXIT
cat > "$SHIM/x86_64-w64-mingw32-windres" <<'EOF'
#!/bin/bash
# windres shim -> zig rc (writes a .res, which lld accepts as a link input)
in=""; out=""; incs=(); defs=()
while [ $# -gt 0 ]; do
  case "$1" in
    --input) in="$2"; shift 2;;
    --output) out="$2"; shift 2;;
    --include-dir|-I) incs+=("/i" "$2"); shift 2;;
    -D) defs+=("/d" "$2"); shift 2;;
    *) shift;;
  esac
done
[ -z "$in" ] && { echo "zig rc shim"; exit 0; }
exec python3 -m ziglang rc "${incs[@]}" "${defs[@]}" /fo "$out" -- "$in"
EOF
chmod +x "$SHIM/x86_64-w64-mingw32-windres"
export PATH="$SHIM:$PATH"

cd "$ROOT"
CARGO_TARGET_DIR="$ENGINE_TARGET" cargo zigbuild --release -p aegisd --target "$TRIPLE"
cp "$ENGINE_TARGET/$TRIPLE/release/aegisd.exe" "desktop/src-tauri/binaries/aegisd-$TRIPLE.exe"

cd desktop
CARGO_TARGET_DIR="$APP_TARGET" npx tauri build --runner cargo-zigbuild --target "$TRIPLE" --no-bundle

R="$APP_TARGET/$TRIPLE/release"
mkdir -p "$OUT/connecteur-MT5" "$OUT/config"
cp "$R/aegis-desktop.exe" "$OUT/AEGIS.exe"
cp "$R/aegisd.exe" "$R/WebView2Loader.dll" "$OUT/"
cp "$ROOT/mt5/AegisConnector.mq5" "$ROOT/mt5/AegisProtocol.mqh" "$ROOT/mt5/AegisSelfTest.mq5" "$OUT/connecteur-MT5/"
cp "$ROOT/config/aegis.example.toml" "$OUT/config/"
find "$OUT" -name '._*' -delete
echo "Windows build: $OUT (add the MetaEditor-compiled AegisConnector.ex5 and LISEZMOI.txt by hand)"
