# After dev/install.ps1 -Times: dev/move.ps1 for each place, and where the frames' time went.
f=target/dev/times.txt
[ $# -gt 0 ] || set -- dock menu desk
for w in "$@"; do n=$(wc -l < $f); powershell -NoProfile -ExecutionPolicy Bypass -File dev/move.ps1 -Where $w
tail -n +$n $f | awk '{k=$2; c[k]++; a[k]+=$5; e[k]+=$7-$6; for(i=8;i<=NF;i++){split($i,p,"="); s[k" "p[1]]+=p[2]; m[k" "p[1]]++}} END{for(k in c){printf "  %s: %d frames, %.2f ms scene, %.2f show\n",k,c[k],a[k]/c[k],e[k]/c[k]; for(q in s) if(index(q,k" ")==1 && s[q]/m[q]>30) printf "     %-20s %5d times %5d us\n",q,m[q],s[q]/m[q]}}'; done
