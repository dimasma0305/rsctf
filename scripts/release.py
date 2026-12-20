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

# Inputs to the server, agents, chart and deployment bundle. Compare the full
# range since the last tag, including deletions and both sides of renames.
RELEASE_INPUTS = (
    "Cargo.toml", "Cargo.lock", "build.rs", "rust-toolchain.toml", "src", "lib",
    "agents", "Dockerfile", ".dockerignore", "web", "charts/rsctf", "deploy",
    "LICENSE.txt", "LICENSING.md", "NOTICE", "rsctf",
    "scripts/bootstrap-worker.*", "scripts/install-worker.*", "scripts/install.sh",
    "scripts/manage.py", "scripts/rsctf_services.py", "scripts/docker-proxy-firewall.sh",
    "scripts/*-maintenance-cutover.sh",
    ":(exclude)web/e2e", ":(exclude)web/playwright.config.mjs",
    ":(exclude)web/src/*.test.ts", ":(exclude)web/src/*.test.tsx",
)


def publishers(number):
    return {
        "image.yml": ("-f", "publish_release=false"),
        "chart.yml": ("-f", f"version={number}"),
        "worker-agent-release.yml": (),
    }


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


def latest_version(tags):
    return max((tuple(map(int, tag.split("."))) for tag in tags), default=(-1, 0, 0))


def release_number(current, tags, head):
    if not STABLE.fullmatch(current):
        raise ValueError(f"Expected a stable package version, found {current}")
    if tags.get(current) == head:
        return current
    current_parts = tuple(map(int, current.split(".")))
    latest = latest_version(tags)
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


def find_run(repo, file, ref, head, *, release_only=False):
    result = output("gh", "run", "list", "--repo", repo, "--workflow", file, "--branch", ref,
                    "--commit", head, "--limit", "20" if release_only else "1",
                    "--json", "databaseId,displayTitle")
    runs = json.loads(result)
    if release_only:
        runs = [run for run in runs if run["displayTitle"] == f"Verify release {head}"]
    return runs[0]["databaseId"] if runs else None


def require_current_main(root, head):
    if output("git", "ls-remote", "--exit-code", "origin", "refs/heads/main", cwd=root).split()[0] != head:
        raise ValueError("main advanced during verification. Run the release command again.")


def prepare_commit(root, head, current, number):
    if number == current:
        return head
    paths = prepare_files(root, current, number)
    output("git", "add", "--", *paths, cwd=root)
    output("git", "commit", "-m", f"Prepare RSCTF v{number}", cwd=root)
    head = output("git", "rev-parse", "HEAD", cwd=root)
    push(root, "HEAD:refs/heads/main")
    return head


def prepare_main(repo, head):
    """Only prepare and dispatch. The verified image workflow owns tagging."""
    if output("git", "rev-parse", "HEAD", cwd=ROOT) != head:
        raise ValueError("Checkout differs from the triggering commit.")
    if output("git", "ls-remote", "--exit-code", "origin", "refs/heads/main", cwd=ROOT).split()[0] != head:
        print("Superseded by a newer main push.")
        return
    tags = remote_tags(ROOT)
    if not tags:
        raise ValueError("Prepare the first stable release explicitly.")
    latest = ".".join(map(str, latest_version(tags)))
    if not output("git", "diff", "--name-only", "--no-renames", tags[latest], head,
                  "--", *RELEASE_INPUTS, cwd=ROOT):
        print(f"No unreleased product changes since v{latest}.")
        return
    current = versions["check_versions"](ROOT)
    number = release_number(current, tags, head)
    if number in tags:
        raise ValueError("Refusing to republish an older release.")
    prepared = prepare_commit(ROOT, head, current, number)
    require_current_main(ROOT, prepared)
    existing = find_run(repo, "image.yml", "main", prepared, release_only=True)
    if existing:
        print(f"Already requested verification in run {existing}. Rerun failed jobs there.")
        return
    print(f"Requesting full verification for v{number} at {prepared}.", flush=True)
    output("gh", "workflow", "run", "image.yml", "--repo", repo, "--ref", "main",
           "-f", "publish_release=true", "-f", f"expected_sha={prepared}")


def publish_prepared(repo, head):
    """Called only by the main image job after its CI and attestations succeed."""
    if output("git", "rev-parse", "HEAD", cwd=ROOT) != head:
        raise ValueError("The checkout differs from the verified commit.")
    number = versions["check_versions"](ROOT)
    tags = remote_tags(ROOT)
    tag = "v" + number
    if (not STABLE.fullmatch(number) or tuple(map(int, number.split("."))) < latest_version(tags)
            or (number in tags and tags[number] != head)):
        print(f"No new stable release prepared at {head} ({tag}).")
        return
    require_current_main(ROOT, head)
    if number not in tags:
        # Creating a ref never moves a tag that appeared since the preflight.
        output("gh", "api", "--method", "POST", f"repos/{repo}/git/refs",
               "-f", f"ref=refs/tags/{tag}", "-f", f"sha={head}")
        print(f"Created {tag} at {head}.", flush=True)

    # GITHUB_TOKEN tag pushes do not trigger push workflows. On a partial
    # dispatch retry, start only the missing publishers for this exact tag.
    for file, inputs in publishers(number).items():
        if number in tags and find_run(repo, file, tag, head):
            continue
        output("gh", "workflow", "run", file, "--repo", repo, "--ref", tag, *inputs)
        print(f"Dispatched {file} for {tag}.", flush=True)


def workflow(repo, file, ref, head, event):
    run = find_run(repo, file, ref, head, release_only=event == "workflow_dispatch")
    if not run and event == "workflow_dispatch":
        output("gh", "workflow", "run", file, "--repo", repo, "--ref", ref,
               "-f", "publish_release=true", "-f", f"expected_sha={head}")
    for _ in range(30):
        if run:
            break
        time.sleep(3)
        run = find_run(repo, file, ref, head, release_only=event == "workflow_dispatch")
    if not run:
        raise ValueError(f"No {file} run found for {ref} at {head}. Check Actions before retrying.")
    print(f"Verifying {file}: https://github.com/{repo}/actions/runs/{run}", flush=True)
    subprocess.run(["gh", "run", "watch", str(run), "--repo", repo, "--interval", "45", "--exit-status"], check=True)
    receipt = json.loads(output("gh", "run", "view", str(run), "--repo", repo,
                                "--json", "headSha,headBranch,event,conclusion"))
    allowed = {"push", "workflow_dispatch"} if event == "push" else {event}
    if receipt.pop("event", None) not in allowed or receipt != {
        "headSha": head, "headBranch": ref, "conclusion": "success"
    }:
        raise ValueError(f"Run {run} did not verify {ref} at {head}: {receipt}")


def release(dry_run):
    with main_worktree() as (root, head):
        tags = remote_tags(root)
        current = versions["check_versions"](root)
        number = release_number(current, tags, head)
        tag = "v" + number
        print(f"origin/main {head}: {tag}", flush=True)
        if dry_run:
            paths = prepare_files(root, current, number) if number != current else []
            print(f"Preview: {len(paths)} version files would change.")
            return
        remote = output("git", "remote", "get-url", "origin", cwd=root)
        repo = output("gh", "repo", "view", remote, "--json", "nameWithOwner", "--jq", ".nameWithOwner")
        head = prepare_commit(root, head, current, number)
        if tags.get(number) != head:
            workflow(repo, "image.yml", "main", head, "workflow_dispatch")
            published = remote_tags(root).get(number)
            if published is None:  # Older or image-only runs leave tagging to this command.
                require_current_main(root, head)
                push(root, f"{head}:refs/tags/{tag}")
            elif published != head:
                raise ValueError(f"{tag} already belongs to a different commit.")
        for file in publishers(number):
            workflow(repo, file, tag, head, "push")
        print(f"Published https://github.com/{repo}/releases/tag/{tag}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dry-run", action="store_true", help="validate and preview the bump without publishing")
    try:
        release(parser.parse_args().dry_run)
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
