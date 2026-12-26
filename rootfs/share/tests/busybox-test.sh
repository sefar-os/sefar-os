# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

# Run by the kernel tests with BusyBox's shell: `busybox sh busybox-test.sh`.
echo "bb: start"
cd /tmp && echo "hello world" > a.txt && echo "second line" >> a.txt
cat a.txt | grep -c line
wc -l < a.txt
ls /bin | grep -q busybox && echo "ls ok"
x=$((6 * 7)); echo "math $x"
for i in 1 2 3; do printf "%s" "$i"; done; echo
echo "abc" | sed 's/b/X/'
echo "a b c" | awk '{print $2}'
mkdir -p /tmp/bbdir/sub && find /tmp/bbdir -type d | sort | tr '\n' ' '; echo
seq 1 5 | sort -r | head -n 1
sh -c 'exit 3'; echo "status $?"
true && echo "and ok"
pwd
echo "bb: done"
