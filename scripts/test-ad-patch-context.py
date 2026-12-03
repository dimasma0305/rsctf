"""Build a fixed benign patch through the CLI and BuildKit on a disposable CI runner."""

import argparse
import pathlib
import subprocess
import tarfile
import tempfile
import uuid


def check(binary, directory):
    source = directory / "source"
    source.mkdir()
    (source / "Dockerfile").write_text(
        f'FROM scratch\nLABEL org.rsctf.test-run="{uuid.uuid4()}"\nCOPY service /service\nRUN ["/service"]\n'
    )
    subprocess.run(
        ["cc", "-static", "-s", "-x", "c", "-", "-o", "service"],
        cwd=source,
        input=b'#include <stdio.h>\n#include <net/if.h>\n#include <string.h>\n#include <unistd.h>\n'
        b'int main(void) { struct if_nameindex *ifs = if_nameindex(); if (!ifs) return 2; '
        b'for (struct if_nameindex *i=ifs; i->if_index; i++) if (strcmp(i->if_name,"lo")) return 3; '
        b'if (!access("/var/run/docker.sock",F_OK) || !access("/work/run/buildkit.sock",F_OK) '
        b'|| !access("/work/src/Dockerfile",F_OK)) return 4; '
        b'FILE *f = fopen("/version", "w"); if (!f) return 1; '
        b'if (fputs("patched\\n", f) < 0) return 1; return fclose(f) != 0; }\n',
        check=True,
    )
    subprocess.run(["git", "init", "-q", "--object-format=sha256"], cwd=source, check=True)
    subprocess.run(["git", "add", "Dockerfile", "service"], cwd=source, check=True)
    tree = subprocess.check_output(["git", "write-tree"], cwd=source, text=True).strip()
    archive = directory / "revision.zip"
    subprocess.run(["git", "archive", "--format=zip", "-o", archive, tree], cwd=source, check=True)

    context = directory / "context.tar"
    with context.open("wb") as output:
        subprocess.run([binary, "challenge", "patch-context", archive, tree], stdout=output, check=True)
    result = directory / "rootfs.tar"
    with context.open("rb") as stream:
        subprocess.run(
            ["docker", "buildx", "build", "--network=none", "--no-cache",
             "--output", f"type=tar,dest={result}", "-"],
            stdin=stream, timeout=120, check=True,
        )
    with tarfile.open(result) as image:
        service = image.getmember("service")
        if not service.isfile() or service.mode & 0o777 != 0o755:
            raise ValueError("service lost its executable permissions")
        if image.extractfile("version").read() != b"patched\n":
            raise ValueError("built service has the wrong version")



if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=pathlib.Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="rsctf-patch-context-") as temporary:
        check(args.binary.resolve(strict=True), pathlib.Path(temporary))
