"""Regression tests for incomplete release bumps and stale package locks."""
from pathlib import Path
import importlib.util
import json
import os
import runpy
import subprocess
import tempfile
import unittest
from unittest.mock import patch

module = runpy.run_path(str(Path(__file__).with_name("check-release-versions.py")))
check_versions = module["check_versions"]
spec = importlib.util.spec_from_file_location("release", Path(__file__).with_name("release.py"))
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)


class ReleaseVersionsTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        for name, directory in module["PACKAGES"].items():
            (self.root / directory).mkdir(parents=True, exist_ok=True)
            for filename, header in (("Cargo.toml", "[package]"), ("Cargo.lock", "[[package]]")):
                (self.root / directory / filename).write_text(f'{header}\nname = "{name}"\nversion = "1.2.3"\n')
        chart = self.root / "charts/rsctf/Chart.yaml"
        chart.parent.mkdir(parents=True)
        chart.write_text('version: 1.2.3\nappVersion: "1.2.3"\n')

    def test_complete_bump_and_requested_version(self):
        self.assertEqual(check_versions(self.root), "1.2.3")
        self.assertEqual(check_versions(self.root, "1.2.3"), "1.2.3")
        for requested in ("1.2.4", "v1.2.3", ""):
            with self.subTest(requested=requested), self.assertRaises(ValueError):
                check_versions(self.root, requested)

    def test_each_manifest_and_lock_must_match(self):
        for path in list(self.root.rglob("Cargo.toml")) + list(self.root.rglob("Cargo.lock")):
            original = path.read_text()
            path.write_text(original.replace("1.2.3", "1.2.2"))
            with self.subTest(path=path), self.assertRaises(ValueError):
                check_versions(self.root)
            path.write_text(original)

    def test_chart_fields_cannot_be_stale_missing_or_duplicated(self):
        chart = self.root / "charts/rsctf/Chart.yaml"
        original = chart.read_text()
        for content in (original.replace("1.2.3", "1.2.2", 1), 'version: 1.2.3\n',
                        original + "version: 1.2.3\n", 'version: 1.2.3\nappVersion: 1.2.2\n'):
            chart.write_text(content)
            with self.subTest(content=content), self.assertRaises(ValueError):
                check_versions(self.root)

    def test_lock_must_identify_one_matching_package(self):
        path = self.root / "agents/byoc-agent/Cargo.lock"
        original = path.read_text()
        for content in (original.replace("rsctf-byoc-agent", "unrelated"), original + original):
            path.write_text(content)
            with self.subTest(content=content), self.assertRaises(ValueError):
                check_versions(self.root)

    def test_prepare_changes_only_coordinated_versions(self):
        lock = self.root / "Cargo.lock"
        dependency = '[[package]]\nname = "other"\nversion = "1.2.3"\n'
        lock.write_text(dependency + lock.read_text())
        changed = release.prepare_files(self.root, "1.2.3", "1.2.10")
        self.assertEqual(len(changed), 7)
        self.assertEqual(check_versions(self.root), "1.2.10")
        self.assertTrue(lock.read_text().startswith(dependency))

    def test_selection_accounts_for_reserved_and_prepared_versions(self):
        tags = {"1.2.9": "old", "1.2.10": "reserved"}
        self.assertEqual(release.release_number("1.2.9", tags, "new"), "1.2.11")
        self.assertEqual(release.release_number("1.2.11", tags, "new"), "1.2.11")
        self.assertEqual(release.release_number("1.2.10", tags, "reserved"), "1.2.10")

    def test_main_push_prepares_once_and_dispatches_only_for_unreleased_inputs(self):
        def git(*args):
            return subprocess.check_output(["git", *args], cwd=self.root, text=True).strip()

        with tempfile.TemporaryDirectory() as remote, patch.object(release, "ROOT", self.root):
            git("init", "-q", "-b", "main")
            git("config", "user.name", "Release test")
            git("config", "user.email", "test@example.invalid")
            git("init", "--bare", "-q", remote)
            git("remote", "add", "origin", remote)

            def commit(path):
                target = self.root / path
                target.parent.mkdir(exist_ok=True, parents=True)
                target.write_text("fixture")
                git("add", ".")
                git("commit", "-qm", path)
                git("push", "-q", "origin", "main", "--tags")
                return git("rev-parse", "HEAD")

            initial = commit("src/removed.rs")
            git("tag", "-a", "v1.2.3", "-m", "Released")
            real_output = release.output
            requests = []
            runs = [{"databaseId": 1, "displayTitle": "Container image"}]

            def run(*args, cwd=None):
                if args[:3] == ("gh", "run", "list"):
                    self.assertEqual(args[7:11], ("--branch", "main", "--commit", git("rev-parse", "HEAD")))
                    return json.dumps(runs)
                if args[0] == "gh":
                    requests.append(args)
                    return ""
                return real_output(*args, cwd=cwd or self.root)

            with patch.object(release, "output", side_effect=run):
                for path in ("docs/help.md", "tests/load/file.js", "web/src/foo/example.test.ts"):
                    head = commit(path)
                    release.prepare_main("owner/rsctf", head)
                    self.assertEqual(git("rev-parse", "HEAD"), head)
                with self.assertRaisesRegex(ValueError, "Checkout differs"):
                    release.prepare_main("owner/rsctf", initial)
                self.assertEqual(requests, [])
                git("rm", "-q", "src/removed.rs")
                commit("TODO.md")
                # A later docs push can supersede the original product push.
                head = commit("docs/other.md")
                release.prepare_main("owner/rsctf", head)
                prepared = git("rev-parse", "HEAD")
                self.assertNotEqual(prepared, head)
                self.assertEqual(check_versions(self.root), "1.2.4")
                self.assertEqual(git("ls-remote", "origin", "refs/heads/main").split()[0], prepared)
                self.assertEqual(release.remote_tags(self.root), {"1.2.3": initial})
                self.assertEqual(requests, [("gh", "workflow", "run", "image.yml", "--repo",
                                            "owner/rsctf", "--ref", "main", "-f", "publish_release=true",
                                            "-f", f"expected_sha={prepared}")])
                runs.append({"databaseId": 2, "displayTitle": f"Verify release {prepared}"})
                release.prepare_main("owner/rsctf", prepared)
                self.assertEqual(len(requests), 1)
                self.assertEqual(git("rev-parse", "HEAD"), prepared)

    def test_verified_publish_resumes_only_missing_tag_workflows(self):
        repo = "owner/rsctf"
        tags = {"1.2.2": "previous"}
        dispatched = {}
        fail_chart = True

        def run(*args, cwd=None):
            nonlocal fail_chart
            if args == ("git", "rev-parse", "HEAD"):
                return "verified"
            if args == ("git", "ls-remote", "--exit-code", "origin", "refs/heads/main"):
                return "verified\trefs/heads/main"
            if args[:2] == ("gh", "api"):
                self.assertEqual(args[2:], ("--method", "POST", f"repos/{repo}/git/refs",
                                            "-f", "ref=refs/tags/v1.2.3", "-f", "sha=verified"))
                self.assertNotIn("1.2.3", tags)
                tags["1.2.3"] = "verified"
                return ""
            if args[:3] == ("gh", "run", "list"):
                self.assertEqual(args[7:11], ("--branch", "v1.2.3", "--commit", "verified"))
                return '[{"databaseId":42}]' if args[6] in dispatched else "[]"
            self.assertEqual(args[:3], ("gh", "workflow", "run"))
            self.assertEqual(tags["1.2.3"], "verified")
            self.assertEqual(args[4:8], ("--repo", repo, "--ref", "v1.2.3"))
            self.assertNotIn(args[3], dispatched)
            if args[3] == "chart.yml" and fail_chart:
                fail_chart = False
                raise subprocess.CalledProcessError(1, "gh")
            dispatched[args[3]] = args[8:]
            return ""

        with patch.object(release, "ROOT", self.root), patch.object(release, "remote_tags",
                side_effect=lambda root: tags.copy()), patch.object(release, "output", side_effect=run):
            with self.assertRaises(subprocess.CalledProcessError):
                release.publish_prepared(repo, "verified")
            self.assertEqual(dispatched, {"image.yml": ("-f", "publish_release=false")})
            release.publish_prepared(repo, "verified")
            release.publish_prepared(repo, "verified")
            self.assertEqual(dispatched, {
                "image.yml": ("-f", "publish_release=false"),
                "chart.yml": ("-f", "version=1.2.3"),
                "worker-agent-release.yml": (),
            })

    def test_automatic_publication_requires_a_new_version_and_current_verified_head(self):
        with patch.object(release, "ROOT", self.root), patch.object(release, "remote_tags") as tags, \
                patch.object(release, "output") as run:
            for existing in [{"1.2.3": "previous"}, {"1.2.4": "later"}]:
                tags.return_value = existing
                run.return_value = "verified"
                release.publish_prepared("owner/rsctf", "verified")
                run.assert_called_once_with("git", "rev-parse", "HEAD", cwd=self.root)
                run.reset_mock()
            tags.return_value = {}
            run.side_effect = ["wrong", "verified", "newer\trefs/heads/main"]
            with self.assertRaisesRegex(ValueError, "checkout differs"):
                release.publish_prepared("owner/rsctf", "verified")
            with self.assertRaisesRegex(ValueError, "main advanced"):
                release.publish_prepared("owner/rsctf", "verified")
            self.assertFalse(any(call.args[0] == "gh" for call in run.call_args_list))

    def test_release_watcher_accepts_automatic_tag_dispatch_and_rejects_other_events(self):
        for event in ["push", "workflow_dispatch", "pull_request"]:
            receipt = {"headSha": "abc", "headBranch": "v1.2.3", "event": event, "conclusion": "success"}
            with self.subTest(event=event), patch.object(release, "output", side_effect=[
                '[{"databaseId":1}]', json.dumps(receipt),
            ]), patch.object(subprocess, "run"):
                if event == "pull_request":
                    with self.assertRaises(ValueError):
                        release.workflow("owner/rsctf", "image.yml", "v1.2.3", "abc", "push")
                else:
                    release.workflow("owner/rsctf", "image.yml", "v1.2.3", "abc", "push")

    def test_local_command_does_not_push_a_second_tag_after_automatic_publication(self):
        with patch.object(release, "main_worktree") as checkout, \
                patch.object(release, "output", side_effect=["origin", "owner/rsctf"]), \
                patch.object(release, "remote_tags", side_effect=[{}, {"1.2.3": "verified"}]), \
                patch.object(release, "workflow") as watch, patch.object(release, "push") as push:
            checkout.return_value.__enter__.return_value = (self.root, "verified")
            release.release(False)
            push.assert_not_called()
            self.assertEqual([call.args[2] for call in watch.call_args_list],
                             ["main", "v1.2.3", "v1.2.3", "v1.2.3"])

    def test_quality_failure_and_resume_against_a_real_git_remote(self):
        def git(*args):
            return subprocess.check_output(["git", *args], cwd=self.root, text=True).strip()

        # Keep the bare remote outside the maintainer checkout.
        with tempfile.TemporaryDirectory() as remote, patch.dict(os.environ, {
            "GIT_AUTHOR_NAME": "Release test", "GIT_COMMITTER_NAME": "Release test",
            "GIT_AUTHOR_EMAIL": "test@example.invalid", "GIT_COMMITTER_EMAIL": "test@example.invalid",
        }):
            git("init", "-q", "-b", "main")
            git("add", ".")
            git("commit", "-qm", "Initial release")
            git("tag", "-a", "v1.2.3", "-m", "Released")
            git("init", "--bare", "-q", remote)
            git("remote", "add", "origin", remote)
            git("push", "-q", "--tags", "origin", "main")
            self.assertEqual(release.remote_tags(self.root)["1.2.3"], git("rev-parse", "HEAD"))
            git("commit", "--allow-empty", "-qm", "Product change")
            git("push", "-q", "origin", "main")
            original = git("rev-parse", "HEAD")
            (self.root / "scratch.txt").write_text("uncommitted")

            real_output = release.output
            def run(*args, cwd=None):
                if args[:3] == ("gh", "repo", "view"):
                    return "owner/rsctf"
                return real_output(*args, cwd=cwd or self.root)

            with patch.object(release, "ROOT", self.root), patch.object(release, "output", side_effect=run):
                release.release(True)
                self.assertEqual(original, git("ls-remote", "origin", "refs/heads/main").split()[0])
                with patch.object(release, "workflow", side_effect=ValueError("failed checks")):
                    with self.assertRaisesRegex(ValueError, "failed checks"):
                        release.release(False)
                prepared = git("ls-remote", "origin", "refs/heads/main").split()[0]
                self.assertNotEqual(original, prepared)
                self.assertNotIn("1.2.4", release.remote_tags(self.root))
                # An ordinary push during CI must not publish the stale build.
                def advance_main(*_):
                    with tempfile.TemporaryDirectory() as peer:
                        git("clone", "-q", "-b", "main", remote, peer)
                        git("-C", peer, "commit", "--allow-empty", "-qm", "Concurrent change")
                        git("-C", peer, "push", "-q", "origin", "main")
                with patch.object(release, "workflow", side_effect=advance_main):
                    with self.assertRaisesRegex(ValueError, "main advanced"):
                        release.release(False)
                self.assertNotIn("1.2.4", release.remote_tags(self.root))
                prepared = git("ls-remote", "origin", "refs/heads/main").split()[0]
                with patch.object(release, "workflow") as verify:
                    release.release(False)
                    self.assertEqual(verify.call_count, 4)
                    self.assertEqual(verify.call_args_list[0].args[1:],
                                     ("image.yml", "main", prepared, "workflow_dispatch"))
                    verify.reset_mock()
                    release.release(False)
                    self.assertEqual(verify.call_count, 3)
                    self.assertTrue(all(call.args[2:] == ("v1.2.4", prepared, "push")
                                        for call in verify.call_args_list))
                self.assertEqual(release.remote_tags(self.root)["1.2.4"], prepared)
                self.assertEqual(git("status", "--porcelain"), "?? scratch.txt")
                self.assertEqual(git("rev-parse", "HEAD"), original)

    def test_run_receipt_must_match_sha_ref_event_and_success(self):
        good = {"headSha": "abc", "headBranch": "main", "event": "workflow_dispatch", "conclusion": "success"}
        for field in good:
            with self.subTest(field=field), patch.object(release, "output", side_effect=[
                '[{"databaseId":1,"displayTitle":"Verify release abc"}]', json.dumps({**good, field: "wrong"}),
            ]), patch.object(subprocess, "run"), self.assertRaises(ValueError):
                release.workflow("owner/rsctf", "image.yml", "main", "abc", "workflow_dispatch")


if __name__ == "__main__":
    unittest.main()
