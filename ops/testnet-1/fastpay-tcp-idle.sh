#!/bin/sh
# Runtime only. The operator retains the pre-trial value for rollback.
set -eu
name=net.ipv4.tcp_slow_start_after_idle
case "${1:-check}" in
    check) exec sysctl -n "$name" ;;
    apply) wanted=0 ;;
    restore) wanted=${2:-} ;;
    *) echo 'usage: fastpay-tcp-idle.sh check | apply | restore 0|1' >&2; exit 2 ;;
esac
case "$wanted" in 0|1) ;; *) echo 'expected saved value 0 or 1' >&2; exit 2 ;; esac
current=$(sysctl -n "$name")
if [ "$current" != "$wanted" ]; then
    sysctl -w "$name=$wanted"
fi
test "$(sysctl -n "$name")" = "$wanted"
