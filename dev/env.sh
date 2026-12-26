# Dot-source it in Git Bash: what the build needs, and shorthands.
D=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -W); S=$D/target/dev; mkdir -p $S
export WINDRES=windres.exe CARGO_TARGET_DIR=$D/target/quick CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_INCREMENTAL=true CARGO_PROFILE_RELEASE_OPT_LEVEL=2
A="--manifest-path $D/Cargo.toml --offline --release --target x86_64-pc-windows-gnu"
build(){ cargo build $A -p meniscus -p dialog 2>&1 | grep -E "^(error|warning)|Finished" -A12 | head -70; }
look(){ $CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release/Meniscus.exe --theme $1 --shots "$S/$2-$1"; }   # look dark menus
sheet(){ powershell -NoProfile -ExecutionPolicy Bypass -File dev/sheet.ps1 "$@"; }
crop(){ powershell -NoProfile -ExecutionPolicy Bypass -File dev/crop.ps1 "$@" 2>&1 | head -5; }
