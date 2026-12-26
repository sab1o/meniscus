# What filming the screen holds and misses, in peace and while twelve programs have all of the processor. A small box
# blinks on the main screen meanwhile; nothing of the film is kept. About 25 seconds.
cd "$(dirname "$0")/.." || exit 1; . dev/env.sh
cargo test $A -p meniscus --no-run > "$S/filmed-build.txt" 2>&1 || { tail -40 "$S/filmed-build.txt"; exit 1; }
M=$(grep -oE "target.*Meniscus-[0-9a-f]+\.exe" "$S/filmed-build.txt" | tr '\\' /)
run() { echo "$1"; MENISCUS_CLASS=$2 timeout 20 "$M" what_a_film_holds --ignored --nocapture 2>&1 | grep "pictures\|panicked"; }
run "in peace" 32768
busy=(); trap 'kill "${busy[@]}" 2>/dev/null' EXIT
for i in $(seq 12); do yes >/dev/null & busy+=($!); done
run "all busy" 32768
