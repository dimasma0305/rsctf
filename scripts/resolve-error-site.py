"""Resolve an admin error site against tracked Rust sources at the reported commit."""
import argparse
import hashlib
import re
import subprocess
from pathlib import Path


def resolve(commit, site):
    match = re.fullmatch(r"([0-9a-f]{16})-([0-9]{1,10})-([0-9]{1,10})", site)
    if not match or not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise ValueError("Provide the full build commit and the site ID from the error inbox.")
    digest, line, column = match.groups()
    paths = subprocess.check_output(
        ["git", "ls-tree", "-r", "-z", "--name-only", commit, "--", "src/"],
        cwd=Path(__file__).resolve().parent.parent,
    )
    matches = [
        path for path in paths.split(b"\0")
        if path.endswith(b".rs") and hashlib.sha256(path.removeprefix(b"src/")).hexdigest()[:16] == digest
    ]
    if len(matches) != 1:
        raise ValueError("No unique RSCTF source match at this commit.")
    position = f"{matches[0].decode()}:{line}"
    return f"{position}:{column}" if column != "0" else position


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("commit")
    parser.add_argument("site")
    args = parser.parse_args()
    try:
        print(resolve(args.commit, args.site))
    except (ValueError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
