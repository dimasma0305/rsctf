"""Test working-volume visibility, atomic publication and cross-client flock.

The coordinator starts one owner per phase. A peer on a second Linux host
joins both phases through a new, private directory on the disposable RWX mount.
No server, S3 or database credentials are needed on that host.
"""

import errno
import fcntl
import hashlib
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import time


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def private(path):
    info = path.lstat()
    require(stat.S_ISDIR(info.st_mode) and info.st_uid == os.geteuid()
            and info.st_mode & 0o077 == 0, "Expected a private owned directory")


def wait_for(path, timeout=45):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        try:
            info = path.lstat()
        except FileNotFoundError:
            time.sleep(0.1)
            continue
        require(stat.S_ISREG(info.st_mode) and info.st_size <= 256, "Invalid fixture file")
        return path.read_text(encoding="ascii")
    raise TimeoutError("Timed out waiting for working-storage peer")


def publish(path, payload):
    tmp = path.with_suffix(".tmp")
    with tmp.open("x", encoding="ascii") as out:
        out.write(payload)
        out.flush()
        os.fsync(out.fileno())
    os.replace(tmp, path)


def identity(run):
    # Keep host identifiers out of evidence. Two containers sharing one kernel
    # cannot stand in for two Linux hosts.
    boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
    require(re.fullmatch(r"[a-f0-9-]{36}", boot), "Missing Linux boot identifier")
    return hashlib.sha256((run + boot).encode()).hexdigest()


def phase_paths(base, phase, run):
    private(base)
    require(wait_for(base / "owner") == run, "Wrong working-storage run")
    require(phase in ("files", "recovered"), "Unknown phase")
    work = base / phase / "repositories"
    for folder in (work.parent, work):
        info = folder.lstat()
        require(stat.S_ISDIR(info.st_mode) and info.st_uid == os.geteuid(),
                "Unexpected working directory")
    require(wait_for(work / "restore-marker") == "mutable working state\n",
            "Shared working state did not survive")
    marker = work / "peer-state"
    if phase == "recovered":
        require(wait_for(marker) == run + "-files", "Missing peer state in restored snapshot")
    else:
        require(not marker.is_symlink() and not marker.exists(), "Dirty fixture directory")
    return work / "restore-marker", marker


def peer(base, phase, run, external):
    prefix = base / phase
    owner = wait_for(prefix.with_suffix(".ready"), 480 if external else 40)
    lock, marker = phase_paths(base, phase, run)
    require((owner != identity(run)) == external, "Unexpected working-storage host identity")
    with lock.open("r+") as handle:
        try:
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError as exc:
            if exc.errno not in (errno.EAGAIN, errno.EACCES):
                raise
        else:
            raise RuntimeError("Shared lock was invisible to the peer")
        publish(prefix.with_suffix(".blocked"), run)
        require(wait_for(prefix.with_suffix(".released")) == run, "Wrong release")
        fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        publish(marker, run + "-" + phase)
    publish(prefix.with_suffix(".done"), run)


def owner(base, phase, run, external):
    lock, marker = phase_paths(base, phase, run)
    prefix = base / phase
    child = None
    try:
        with lock.open("r+") as handle:
            fcntl.flock(handle, fcntl.LOCK_SH | fcntl.LOCK_NB)
            if not external:
                child = subprocess.Popen([sys.executable, "-I", __file__, "local-peer",
                                          str(base), phase, run])
            publish(prefix.with_suffix(".ready"), identity(run))
            require(wait_for(prefix.with_suffix(".blocked")) == run, "Peer missed the lock")
        publish(prefix.with_suffix(".released"), run)
        require(wait_for(prefix.with_suffix(".done")) == run, "Peer publication failed")
        require(wait_for(marker) == run + "-" + phase, "Missing peer publication")
        if child:
            require(child.wait(timeout=5) == 0, "Local peer failed")
    finally:
        if child and child.poll() is None:
            child.kill()
            child.wait()


def main():
    os.umask(0o077)
    require(os.environ.get("RSCTF_RESTORE_DISPOSABLE") == "1", "Disposable fixture required")
    if sys.argv[1:] == ["peer"]:
        parent = Path(os.environ["RESTORE_SHARED_PARENT"])
        run = os.environ["RESTORE_SHARED_ID"]
        require(parent.is_absolute() and parent.resolve() == parent, "Expected an absolute mount")
        require(re.fullmatch(r"[0-9a-f]{32}", run), "Invalid shared run ID")
        private(parent)
        base = parent / ("rsctf-restore-" + run)
        for phase in ("files", "recovered"):
            peer(base, phase, run, True)
        return
    role, directory, phase, run = sys.argv[1:]
    require(re.fullmatch(r"[0-9a-f]{32}", run), "Invalid run ID")
    base = Path(directory)
    require(base.is_absolute() and base.name == "rsctf-restore-" + run, "Wrong fixture")
    if role == "local-peer":
        peer(base, phase, run, False)
    else:
        require(role in ("owner", "local-owner"), "Invalid probe role")
        owner(base, phase, run, role == "owner")


if __name__ == "__main__":
    main()
