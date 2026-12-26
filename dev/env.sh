# Dot-source it in Git Bash: what the build needs, and shorthands.
D=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && { pwd -W 2>/dev/null || pwd; }); S=$D/target/dev; mkdir -p "$S"
export WINDRES=${WINDRES:-windres.exe} CARGO_TARGET_DIR=$D/target/quick CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_INCREMENTAL=true CARGO_PROFILE_RELEASE_OPT_LEVEL=2
A="--manifest-path $D/Cargo.toml --locked --offline --release --target x86_64-pc-windows-gnu"
# Tells only what matters, and ends as cargo ended: all that it said is in target/dev/build.txt.
build(){ local r=0; cargo build $A -p meniscus -p dialog > "$S/build.txt" 2>&1 || r=$?; grep -E "^(error|warning)|Finished" -A12 "$S/build.txt" | head -70; [ $r = 0 ] || echo "It did not build: $S/build.txt"; return $r; }
verify_quick_build(){ powershell.exe -NoProfile -NonInteractive -File "$D/dev/verify-build.ps1" -QuickOutput; }
look(){ verify_quick_build && "$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release/Meniscus.exe" --theme "$1" --shots "$S/$2-$1"; }   # look dark menus
sheet(){ powershell -NoProfile -ExecutionPolicy Bypass -File dev/sheet.ps1 "$@"; }
crop(){ powershell -NoProfile -ExecutionPolicy Bypass -File dev/crop.ps1 "$@" 2>&1 | head -5; }
