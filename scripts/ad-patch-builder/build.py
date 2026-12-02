"""Build a saved defensive patch on a disposable, offline Linux x86-64 guest."""

import argparse
from contextlib import ExitStack, contextmanager
import ctypes
from dataclasses import dataclass
import errno
import hashlib
import json
import os
from pathlib import Path
import re
import resource
import signal
import stat
import subprocess
import sys
import tempfile


# Sector-aligned header followed by an opaque OCI archive. Never mount a guest filesystem.
HEADER_BYTES = 65536
MAX_IMAGE_BYTES = 256 * 1024 * 1024
DEADLINE_SECONDS = 300


@dataclass(frozen=True)
class ImageReceipt:
    archive_hash: str
    manifest_digest: str | None
    config_digest: str | None

    def format(self, structured):
        archive = "sha256:" + self.archive_hash
        if structured:
            return json.dumps({"archiveDigest": archive, "manifestDigest": self.manifest_digest,
                               "configDigest": self.config_digest})
        return archive


def copy_result(source, output, recipe=b""):
    source.seek(0)
    header = source.read(HEADER_BYTES)
    failure = re.fullmatch(rb"RSCTF-PATCH-FAILED (startup|context|base|daemon|build|export)\n\x00*", header)
    if failure:
        raise ValueError("patch VM failed during " + failure[1].decode())
    version = b"3 " + hashlib.sha256(recipe).hexdigest().encode() if recipe else b"2"
    receipt = re.fullmatch(rb"RSCTF-PATCH-OCI " + version + rb" ([1-9][0-9]{0,8}) ([a-f0-9]{64}) "
                           rb"(sha256:[a-f0-9]{64}) (sha256:[a-f0-9]{64})\n\x00*", header)
    manifest = config = None
    if receipt:
        manifest, config = receipt[3].decode(), receipt[4].decode()
    elif not recipe:
        # Operators can upgrade the worker before replacing their existing guest.
        receipt = re.fullmatch(rb"RSCTF-PATCH-OCI 1 ([1-9][0-9]{0,8}) ([a-f0-9]{64})\n\x00*", header)
    if not receipt:
        raise ValueError("patch VM did not finish the OCI export")
    remaining = int(receipt[1])
    if remaining > MAX_IMAGE_BYTES:
        raise ValueError("patch image exceeds the worker output limit")
    digest = hashlib.sha256()
    while remaining:
        data = source.read(min(remaining, 1024 * 1024))
        if not data:
            raise ValueError("truncated patch image")
        output.write(data)
        digest.update(data)
        remaining -= len(data)
    if digest.hexdigest().encode() != receipt[2]:
        raise ValueError("patch image transfer digest mismatch")
    return ImageReceipt(digest.hexdigest(), manifest, config)


def constrain_emulator(parent):
    # Linux PR_SET_PDEATHSIG. Check the race where the parent exited first.
    if ctypes.CDLL(None).prctl(1, signal.SIGKILL, 0, 0, 0) != 0 or os.getppid() != parent:
        os._exit(1)
    limit = DEADLINE_SECONDS * 2
    _, hard = resource.getrlimit(resource.RLIMIT_CPU)
    if hard != resource.RLIM_INFINITY:
        limit = min(limit, hard)
    resource.setrlimit(resource.RLIMIT_CPU, (limit, limit))


def read_recipe(path):
    if path is None:
        return b""
    with path.open("rb") as source:
        recipe = source.read(65537)
    if not 0 < len(recipe) <= 65536:
        raise ValueError("organizer recipe must be between 1 and 65536 bytes")
    return recipe


def build_to(args, scratch, candidate, source=None):
    if os.getuid() == 0:
        raise ValueError("run the patch VM as an unprivileged worker account")
    kernel = (args.guest / "vmlinuz").resolve(strict=True)
    initrd = (args.guest / "initramfs.cpio").resolve(strict=True)
    if bool(args.base_oci) != bool(args.base_manifest):
        raise ValueError("the starter image needs both --base-oci and --base-manifest")
    if args.base_manifest and not re.fullmatch(r"sha256:[a-f0-9]{64}", args.base_manifest):
        raise ValueError("invalid starter image manifest digest")
    with ExitStack() as stack:
        # Anonymous spools disappear on cancellation or worker death, even
        # when the emulator has produced hundreds of MiB of private bytes.
        out = stack.enter_context(tempfile.TemporaryFile(dir=scratch))
        subprocess.run([args.rsctf, "challenge", "patch-context", args.zip, args.tree],
                       stdin=source, stdout=out, check=True, timeout=DEADLINE_SECONDS)
        context = stack.enter_context(open(f"/proc/self/fd/{out.fileno()}", "rb"))
        disk = stack.enter_context(tempfile.TemporaryFile(dir=scratch))
        disk.truncate(HEADER_BYTES + MAX_IMAGE_BYTES)
        # QEMU probes a raw device read-only before opening the writable backend.
        disk_read = stack.enter_context(open(f"/proc/self/fd/{disk.fileno()}", "rb"))
        base_drive = []
        inherited = [context.fileno(), disk.fileno(), disk_read.fileno()]
        boot_args = "panic=1 rdinit=/init"
        if args.base_oci:
            base = stack.enter_context(args.base_oci.open("rb"))
            metadata = os.fstat(base.fileno())
            if not stat.S_ISREG(metadata.st_mode) or not 0 < metadata.st_size <= MAX_IMAGE_BYTES:
                raise ValueError("invalid starter OCI archive size")
            inherited.append(base.fileno())
            base_drive = [
                "-add-fd", f"fd={base.fileno()},set=3",
                "-drive", "file=/dev/fdset/3,format=raw,if=none,id=starter,readonly=on",
                "-device", "virtio-blk-pci,drive=starter,serial=rsctf-starter",
            ]
            boot_args += " rsctf_base=" + args.base_manifest
        recipe = args.recipe_bytes
        if recipe:
            if not args.base_manifest:
                raise ValueError("organizer recipe requires an approved base")
            recipe_disk = stack.enter_context(tempfile.TemporaryFile(dir=scratch))
            recipe_disk.write(recipe)
            recipe_disk.truncate((len(recipe) + 511) // 512 * 512)
            recipe_disk.flush()
            reader = stack.enter_context(open(f"/proc/self/fd/{recipe_disk.fileno()}", "rb"))
            inherited.append(reader.fileno())
            base_drive.extend([
                "-add-fd", f"fd={reader.fileno()},set=4",
                "-drive", "file=/dev/fdset/4,format=raw,if=none,id=recipe,readonly=on",
                "-device", "virtio-blk-pci,drive=recipe,serial=rsctf-recipe",
            ])
            boot_args += f" rsctf_recipe_size={len(recipe)}"
        accelerator = "kvm" if args.kvm else "tcg"
        parent = os.getpid()
        emulator_env = {key: os.environ[key] for key in ("PATH", "QEMU_MODULE_DIR") if key in os.environ}
        subprocess.run([
            "qemu-system-x86_64", "-no-user-config", "-nodefaults", "-machine", f"q35,accel={accelerator}",
            "-cpu", "max", "-smp", "2", "-m", "1536", "-nic", "none", "-display", "none",
            "-monitor", "none", "-serial", "none", "-no-reboot",
            "-sandbox", "on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny",
            "-kernel", str(kernel), "-initrd", str(initrd), "-append", boot_args,
            "-add-fd", f"fd={context.fileno()},set=1",
            "-drive", "file=/dev/fdset/1,format=raw,if=none,id=context,readonly=on",
            "-device", "virtio-blk-pci,drive=context,serial=rsctf-context",
            "-add-fd", f"fd={disk.fileno()},set=2",
            "-add-fd", f"fd={disk_read.fileno()},set=2",
            "-drive", "file=/dev/fdset/2,format=raw,if=none,id=result",
            "-device", "virtio-blk-pci,drive=result,serial=rsctf-result",
            *base_drive,
        ], pass_fds=inherited, stdin=subprocess.DEVNULL, env=emulator_env, check=True, timeout=DEADLINE_SECONDS,
            preexec_fn=lambda: constrain_emulator(parent))
        return copy_result(disk, candidate, recipe)


@contextmanager
def private_archive(path):
    """Publish a complete private archive once, even with competing writers."""
    if path.exists():
        raise FileExistsError("patch output already exists")
    with ExitStack() as stack:
        directory = os.open(path.parent, os.O_DIRECTORY)
        stack.callback(os.close, directory)
        try:
            fd = os.open(".", os.O_TMPFILE | os.O_WRONLY, 0o600, dir_fd=directory)
        except OSError as error:
            if error.errno in (errno.EOPNOTSUPP, errno.EINVAL, errno.EISDIR):
                raise ValueError("use a local worker output directory supporting O_TMPFILE") from error
            raise
        candidate = stack.enter_context(os.fdopen(fd, "wb"))
        yield candidate
        candidate.flush()
        os.fsync(candidate.fileno())
        # Link the verified inode exactly once. A concurrent winner is preserved.
        os.link(f"/proc/self/fd/{candidate.fileno()}", path.name, dst_dir_fd=directory)
        os.fsync(directory)


def build(args):
    with private_archive(args.output) as candidate:
        return build_to(args, args.output.parent, candidate)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("zip", type=Path)
    parser.add_argument("tree", help="full Git tree ID from the saved revision")
    parser.add_argument("--guest", required=True, type=Path, help="trusted kernel and initramfs directory")
    parser.add_argument("--output", required=True, type=Path, help="new private OCI archive")
    parser.add_argument("--json", action="store_true", help="include the registry manifest and Docker config digests")
    parser.add_argument("--rsctf", default="rsctf", help="rsctf CLI executable")
    parser.add_argument("--kvm", action="store_true", help="use an available KVM device")
    parser.add_argument("--recipe", type=Path, help="organizer-owned offline Dockerfile outside the revision")
    parser.add_argument("--base-oci", type=Path, help="organizer-approved OCI tar for FROM rsctf-starter")
    parser.add_argument("--base-manifest", help="approved sha256 manifest digest inside the starter archive")
    try:
        args = parser.parse_args()
        args.recipe_bytes = read_recipe(args.recipe)
        receipt = build(args)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
    print(receipt.format(args.json))


if __name__ == "__main__":
    main()
