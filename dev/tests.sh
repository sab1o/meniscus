# All tests, the big part and the rest at the same time.
cd "$(dirname "$0")/.."; . dev/env.sh
cargo test $A --workspace --no-run 2>&1 | grep -E "^(error|warning)" -A8 | head -60
R="--exclude meniscus"
cargo test $A -p meniscus > $S/t-main.txt 2>&1 & cargo test $A --workspace $R > $S/t-rest.txt 2>&1 & wait
grep -h "^test result" $S/t-main.txt $S/t-rest.txt | awk '{p+=$4;f+=$6;i+=$8} END{print "passed",p,"failed",f,"ignored",i}'
grep -hE "FAILED$|panicked at|^error" -A3 $S/t-main.txt $S/t-rest.txt | head -40; true
