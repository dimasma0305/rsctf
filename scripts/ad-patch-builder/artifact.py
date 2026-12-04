"""Private verified artifact receipts for optional registry transfer."""

from contextlib import ExitStack, contextmanager
from dataclasses import dataclass
import errno
import json
import os

MAX_IMAGE_BYTES = 2 * 1024 * 1024 * 1024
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
