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
                '[{"databaseId":1}]', json.dumps({**good, field: "wrong"}),
            ]), patch.object(subprocess, "run"), self.assertRaises(ValueError):
                release.workflow("owner/rsctf", "image.yml", "main", "abc", "workflow_dispatch")


if __name__ == "__main__":
    unittest.main()
