#!/usr/bin/env bash
# Only export hardware, mount flags and benchmark settings. Mount paths can identify a tenant.
set -eu
date -u +"UTC %FT%TZ"
uname -srmo
lscpu | awk '/^CPU\(s\):|^Model name:|^Thread\(s\) per core:|^Core\(s\) per socket:/'
awk '/^MemTotal:/' /proc/meminfo
for field in cpu.max memory.max io.stat; do
    printf 'cgroup %s ' "$field"
    cat "/sys/fs/cgroup/$field"
done
df --output=fstype,size,avail -B1 .
for path in / /etc/hosts /proc/sys; do
    awk -v path="$path" '$5==path {gsub(/(lowerdir|upperdir|workdir)=[^, ]+/,"[path]"); print path,$6,$(NF-2),$(NF-1),$NF}' /proc/self/mountinfo
done
for path in /sys/class/nvme/nvme0/{model,firmware_rev} /sys/block/nvme0n1/queue/{write_cache,fua,logical_block_size}; do
    printf '%s ' "$path"
    cat "$path"
done
ls -d /sys/fs/xfs/nvme*
if [[ -e /dev/nvme0 ]]; then nvme get-feature /dev/nvme0 -f 6; else echo '/dev/nvme0 absent'; fi
if [[ -w /proc/sys/vm/drop_caches ]]; then echo 'drop_caches writable'; else echo 'drop_caches read-only'; fi
rustc -V
cargo -V
