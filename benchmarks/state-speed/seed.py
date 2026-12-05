"""Seed in anonymous RAM with the prototype's own chunk loader, then sync to the test volume."""
import errno
import os
from pathlib import Path
import shutil
import subprocess
import sys

def install(f, directory, binary):
    size=os.fstat(f.fileno()).st_size
    allocated=os.fstat(f.fileno()).st_blocks*512
    if allocated + (2<<30) > shutil.disk_usage(directory).free:
        # Preserve headroom on shared filesystems. Record any physical-layout difference.
        subprocess.run([binary/"storage","compact-fixture",f"/proc/self/fd/{f.fileno()}"],
                       pass_fds=(f.fileno(),),check=True)
        size=os.fstat(f.fileno()).st_size
        allocated=os.fstat(f.fileno()).st_blocks*512
    if allocated + (1<<30) > shutil.disk_usage(directory).free:
        raise OSError("insufficient volume space for the native fixture")
    pending=directory/"seed.partial"
    with pending.open("xb") as dst:
        dst.truncate(size)
        offset=0
        while offset<size:
            try: offset=os.lseek(f.fileno(),offset,os.SEEK_DATA)
            except OSError as e:
                if e.errno==errno.ENXIO:break
                raise
            end=os.lseek(f.fileno(),offset,os.SEEK_HOLE)
            f.seek(offset);dst.seek(offset)
            while offset<end:
                chunk=f.read(min(4<<20,end-offset));assert chunk
                dst.write(chunk);offset+=len(chunk)
        dst.flush();os.fsync(dst.fileno())
    pending.rename(directory/"state.redb")
    fd=os.open(directory,os.O_DIRECTORY)
    try:os.fsync(fd)
    finally:os.close(fd)
    print("native image installed",size,"bytes,",allocated,"allocated, load",os.getloadavg(),flush=True)

def main():
    d=Path(os.environ["SPEED_DATA"]).resolve()
    assert (d/".state-speed-run").is_file()
    p=d/"prototype";p.mkdir(exist_ok=True)
    assert not list(p.iterdir()),"seed requires an empty prototype directory"
    binary=Path(os.environ["CARGO_TARGET_DIR"])/"release"
    if len(sys.argv)==2:
        with open(sys.argv[1],"r+b") as f:install(f,p,binary)
        return
    with os.fdopen(os.memfd_create("native-redb-fixture"),"w+b") as f:
        fd=f.fileno();link=p/"state.redb";link.symlink_to(f"/proc/self/fd/{fd}")
        try:
            subprocess.run([str(binary/"profile"),"--dir",str(p),"--resume","true","--sizes","11000000",
                            "--touch","1000","--blocks","30","--cache-mb","1024","--flat-max","0"],
                           pass_fds=(fd,),env={**os.environ,"SPEED_LOAD_ONLY":"1"},check=True)
        finally:link.unlink()
        install(f,p,binary)

if __name__=="__main__":main()
