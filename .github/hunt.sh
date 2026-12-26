#!/usr/bin/env bash
# hunt.sh KIND PROCESSES MINUTES [CASE]: runs a test with JavaScript again and again, and shows where it crashed.
set -u
kind=$1; P=$2; minutes=$3; case=${4:-javascript_errors}; f=tests/native/$case.kr
T=/tmp/hunt; mkdir -p $T/cores; chmod 777 $T/cores
lscpu | grep "Model name\|^CPU(s)"; grep -o -w "pku\|ospke\|avx512f\|la57\|user_shstk\|ibt" /proc/cpuinfo | sort | uniq -c | tr '\n' ','; echo
uname -r; sysctl vm.mmap_rnd_bits vm.overcommit_memory; gcc --version | head -1; node --version; file "$(readlink -f "$(command -v node)")"; cat /sys/kernel/mm/transparent_hugepage/enabled; echo "stack $(ulimit -s)"
sudo sysctl -q -w kernel.core_pattern="$T/cores/core.%p"; ulimit -c unlimited
asan=$(gcc -print-file-name=libasan.so); export T asan f kind
flags=""; [ "$kind" = plain ] || flags="-fsanitize=address -fno-omit-frame-pointer -g"
target/release/krait build "$f" -o $T/a --cc-flags "$flags" || exit 1
cat > $T/one.sh <<'ONE'
i=$1
[ -e $T/stop ] && exit 255
options=detect_leaks=0:detect_stack_use_after_return=0:disable_coredump=0
case "$kind" in
    plain) $T/a > $T/o.$i 2>&1 & ;;
    asan) ASAN_OPTIONS=$options LD_PRELOAD=$asan $T/a > $T/o.$i 2>&1 & ;;
    own) ASAN_OPTIONS=$options:handle_segv=2 LD_PRELOAD=$asan $T/a > $T/o.$i 2>&1 & ;;
esac
pid=$!; wait $pid; s=$?
echo $s >> $T/statuses
if [ $s != 0 ]; then
    echo "run $i, process $pid: status $s"; tail -4 $T/o.$i | cut -c1-300 | sed 's/^/    /'; cp $T/o.$i $T/bad.$i
    [ $(ls $T/bad.* | wc -l) -ge ${ENOUGH:-6} ] && touch $T/stop
fi
rm -f $T/o.$i
exit 0
ONE
(sleep $((minutes * 60)); touch $T/stop) &
seq 1000000 | xargs -P $P -I{} bash $T/one.sh {} 2>/dev/null
echo "$kind, $P at a time: $(sort $T/statuses | uniq -c | tr '\n' ',')"
node=$(readlink -f "$(command -v node)")
for c in $(ls $T/cores/core.* 2>/dev/null | head -4); do
    echo "==== $c"; file "$c" | cut -c1-300
    gdb -q -batch -ex "set pagination off" -ex "set print frame-arguments scalars" -ex 'p $_siginfo._sifields._sigfault' -ex "info threads" -ex "bt 60" \
        -ex "info registers" -ex 'x/16i $pc-24' -ex "thread apply all bt 14" -ex "info proc mappings" "$node" "$c" > $c.txt 2>&1
    head -c 60000 $c.txt
done
[ -z "$(ls $T/bad.* 2>/dev/null)" ]
