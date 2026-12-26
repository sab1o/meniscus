# All tests, the big part and the rest at the same time. Ends with 1 when one fails, when something does not build, or when a
# crate ends without telling how its tests went.   bash dev/tests.sh
cd "$(dirname "$0")/.." || exit 1; . dev/env.sh
cargo test $A --workspace --no-run > "$S/t-build.txt" 2>&1 || { grep -E "^(error|warning)" -A8 "$S/t-build.txt" | head -60; echo "The tests did not build: $S/t-build.txt"; exit 1; }
grep -E "^warning" -A8 "$S/t-build.txt" | head -60
cargo test $A --no-fail-fast -p meniscus > "$S/t-main.txt" 2>&1 & main=$!
cargo test $A --no-fail-fast --workspace --exclude meniscus > "$S/t-rest.txt" 2>&1 & rest=$!
bad=0
wait $main || bad=1
wait $rest || bad=1
all=("$S/t-main.txt" "$S/t-rest.txt")
grep -hE "^test .*FAILED$|panicked at|^error" -A3 "${all[@]}" | head -60
began=$(grep -hcE "^ +(Running|Doc-tests) " "${all[@]}" | awk '{n+=$1} END{print n+0}'); told=$(grep -hc "^test result" "${all[@]}" | awk '{n+=$1} END{print n+0}')
grep -h "^test result" "${all[@]}" | awk '{p+=$4;f+=$6;i+=$8} END{print "passed",p+0,"failed",f+0,"ignored",i+0}'
if [ "$began" != "$told" ] || [ "$told" = 0 ]; then echo "$began test programs began and $told told how they went: $S/t-main.txt, $S/t-rest.txt"; bad=1; fi
exit $bad
