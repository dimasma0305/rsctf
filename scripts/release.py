"""Prepare and publish the next RSCTF release from origin/main (Python 3.11+)."""
import argparse
from contextlib import contextmanager
import json
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
versions = runpy.run_path(str(ROOT / "scripts/check-release-versions.py"))
STABLE = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)")


def output(*args, cwd=ROOT):
    return subprocess.check_output(args, cwd=cwd, text=True).strip()


def push(root, refspec):
    output("git", "-c", "credential.https://github.com.helper=",
           "-c", "credential.https://github.com.helper=!gh auth git-credential",
           "push", "origin", refspec, cwd=root)


def remote_tags(root):
    tags = {}
    for line in output("git", "ls-remote", "--tags", "origin", "v*", cwd=root).splitlines():
        sha, ref = line.split()
        number = ref.removeprefix("refs/tags/v").removesuffix("^{}")
        if STABLE.fullmatch(number):
            if ref.endswith("^{}"):
                tags[number] = sha
            else:
                tags.setdefault(number, sha)
    return tags


def release_number(current, tags, head):
    if not STABLE.fullmatch(current):
        raise ValueError(f"Expected a stable package version, found {current}")
    if tags.get(current) == head:
        return current
    current_parts = tuple(map(int, current.split(".")))
    latest = max((tuple(map(int, tag.split("."))) for tag in tags), default=(-1, 0, 0))
    if current_parts > latest:
        return current  # Already prepared, including a retry after a failed build.
    major, minor, patch = latest
    return f"{major}.{minor}.{patch + 1}"


def prepare_files(root, current, new):
    edits = {}
    for name, directory in versions["PACKAGES"].items():
        for filename, table in (("Cargo.toml", "[package]"), ("Cargo.lock", "[[package]]")):
            path = root / directory / filename
            sections = re.split(r"(?=^\[)", path.read_text(), flags=re.M)
            matches = [i for i, section in enumerate(sections)
                       if section.splitlines()[:1] == [table]
                       and re.search(rf'^name = "{re.escape(name)}"$', section, re.M)]
            if len(matches) != 1:
                raise ValueError(f"Expected one package section for {name} in {path}")
            index = matches[0]
            sections[index], count = re.subn(rf'^version = "{re.escape(current)}"$',
                                              f'version = "{new}"', sections[index], flags=re.M)
            if count != 1:
                raise ValueError(f"Expected one version for {name} in {path}")
            edits[path] = "".join(sections)
    chart = root / "charts/rsctf/Chart.yaml"
    content = chart.read_text()
    for key in ("version", "appVersion"):
        content, count = re.subn(rf"^({key}:[ \t]*[\"']?){re.escape(current)}([\"']?[ \t]*(?:#.*)?)$",
                                 rf"\g<1>{new}\g<2>", content, flags=re.M)
        if count != 1:
            raise ValueError(f"Expected one {key} in {chart}")
    edits[chart] = content
    for path, content in edits.items():
        path.write_text(content)
    versions["check_versions"](root, new)
    return list(edits)


@contextmanager
def main_worktree():
    with tempfile.TemporaryDirectory() as temp:
        path = Path(temp) / "release"
        head = output("git", "ls-remote", "--exit-code", "origin", "refs/heads/main").split()[0]
        output("git", "fetch", "--no-tags", "--no-write-fetch-head", "origin", head)
        subprocess.run(["git", "worktree", "add", "--quiet", "--detach", path, head], cwd=ROOT, check=True)
        try:
            yield path, head
        finally:
            subprocess.run(["git", "worktree", "remove", "--force", path], cwd=ROOT, check=True)


def workflow(repo, file, ref, head, event):
    def find():
        result = output("gh", "run", "list", "--repo", repo, "--workflow", file, "--branch", ref,
                        "--commit", head, "--event", event, "--limit", "1", "--json", "databaseId")
        runs = json.loads(result)
        return runs[0]["databaseId"] if runs else None

    run = find()
    if not run and event == "workflow_dispatch":
        output("gh", "workflow", "run", file, "--repo", repo, "--ref", ref)
    for _ in range(30):
        if run:
            break
        time.sleep(3)
        run = find()
    if not run:
        raise ValueError(f"No {file} run found for {ref} at {head}. Check Actions before retrying.")
    print(f"Verifying {file}: https://github.com/{repo}/actions/runs/{run}", flush=True)
    subprocess.run(["gh", "run", "watch", str(run), "--repo", repo, "--interval", "45", "--exit-status"], check=True)
    receipt = json.loads(output("gh", "run", "view", str(run), "--repo", repo,
                                "--json", "headSha,headBranch,event,conclusion"))
    if receipt != {"headSha": head, "headBranch": ref, "event": event, "conclusion": "success"}:
        raise ValueError(f"Run {run} did not verify {ref} at {head}: {receipt}")


def release(dry_run):
    with main_worktree() as (root, head):
        tags = remote_tags(root)
        current = versions["check_versions"](root)
        number = release_number(current, tags, head)
        tag = "v" + number
        print(f"origin/main {head}: {tag}", flush=True)
        paths = prepare_files(root, current, number) if number != current else []
        if dry_run:
            print(f"Preview: {len(paths)} version files would change.")
            return
        remote = output("git", "remote", "get-url", "origin", cwd=root)
        repo = output("gh", "repo", "view", remote, "--json", "nameWithOwner", "--jq", ".nameWithOwner")
        if paths:
            output("git", "add", "--", *paths, cwd=root)
            output("git", "commit", "-m", f"Prepare RSCTF {tag}", cwd=root)
            head = output("git", "rev-parse", "HEAD", cwd=root)
            push(root, "HEAD:refs/heads/main")
        if tags.get(number) != head:
            workflow(repo, "image.yml", "main", head, "workflow_dispatch")
            if output("git", "ls-remote", "origin", "refs/heads/main", cwd=root).split()[0] != head:
                raise ValueError("main advanced during verification. Run the release command again.")
            push(root, f"{head}:refs/tags/{tag}")
        for file in ("image.yml", "chart.yml", "worker-agent-release.yml"):
            workflow(repo, file, tag, head, "push")
        print(f"Published https://github.com/{repo}/releases/tag/{tag}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dry-run", action="store_true", help="validate and preview the bump without publishing")
    try:
        release(parser.parse_args().dry_run)
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
