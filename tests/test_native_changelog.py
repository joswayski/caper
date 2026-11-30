import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "native_changelog", Path(__file__).resolve().parents[1] / "scripts/native_changelog.py"
)
changelog = importlib.util.module_from_spec(spec)
spec.loader.exec_module(changelog)
notes_spec = importlib.util.spec_from_file_location(
    "release_notes", Path(__file__).resolve().parents[1] / "scripts/release_notes.py"
)
release_notes = importlib.util.module_from_spec(notes_spec)
with patch("sys.path", [str(Path(spec.origin).parent), *__import__("sys").path]):
    notes_spec.loader.exec_module(release_notes)
stores_spec = importlib.util.spec_from_file_location(
    "store_builds", Path(__file__).resolve().parents[1] / "scripts/store_builds.py"
)
store_builds = importlib.util.module_from_spec(stores_spec)
with patch("sys.path", [str(Path(spec.origin).parent), *__import__("sys").path]):
    stores_spec.loader.exec_module(store_builds)


class ChangelogTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.repo = Path(self.directory.name)
        self.git("init", "-q")
        self.git("config", "user.name", "Fixture")
        self.git("config", "user.email", "fixture@example.test")

    def git(self, *args):
        return subprocess.check_output(
            ["git", "-c", "commit.gpgsign=false", "-C", str(self.repo), *args], text=True
        ).strip()

    def commit(self, subject, files=None, author=None):
        if files is None:
            files = {"apps/native/desktop/src/main.rs": subject + "\n"}
        for name, contents in files.items():
            path = self.repo / name
            path.parent.mkdir(parents=True, exist_ok=True)
            if contents is None:
                path.unlink()
            else:
                path.write_text(contents)
        self.git("add", "-A")
        self.git("commit", "--allow-empty", "-qm", subject, *(["--author", author] if author else []))
        return self.git("rev-parse", "HEAD")

    def latest(self, build, commit):
        return {
            "schema": 1,
            "build": build,
            "version": f"0.1.{build}",
            "commit": commit,
            "notes": "Legacy title",
            "platforms": {},
        }

    def produce(self, latest, previous=None):
        path = self.repo / "latest.json"
        path.write_text(json.dumps(latest))
        args = ["python3", spec.origin, str(path)]
        if previous:
            old = self.repo / "previous.json"
            old.write_text(json.dumps(previous))
            args += ["--previous", str(old)]
        subprocess.run(args, cwd=self.repo, check=True, capture_output=True)
        return json.loads(path.read_bytes())

    def test_all_commits_between_releases_and_skipped_build_history(self):
        first = self.commit("Initial feature (#1)")
        old = self.produce(self.latest(9, first))
        self.commit("Channel navigation (#2)")
        newest = self.commit("Audio device fix (#3)")
        current = self.produce(self.latest(12, newest), old)
        self.assertEqual(current["notes"], "• Audio device fix (#3)\n• Channel navigation (#2)")
        self.assertEqual([entry["build"] for entry in current["changelog"]], [12, 9])
        self.assertEqual(current["changelog"][1]["notes"], "• Initial feature (#1)")
        self.assertEqual(current["changelog_from_build"], 0)

    def test_bootstrap_and_incremental_notes_exclude_internal_changes(self):
        first = self.commit("Initial feature (#1)")
        old = self.produce(self.latest(9, first))
        self.commit("Fix native UI checks (#2)", {"apps/native/apple/Tests/CaperCoreTests/ModelTests.swift": "test"})
        self.commit("Keep jobs queued for self-hosted machines (#3)", {".github/workflows/native.yml": "ci"})
        self.commit("Deploy gateway replicas (#4)", {"compose/gateway.yaml": "infra"})
        self.commit(
            "Make store-push-credentials.sh work on macOS (#5)", {"scripts/store-push-credentials.sh": "script"}
        )
        self.commit("Update release publishing dependencies (#6)", {"pyproject.toml": "tooling", "uv.lock": "lock"})
        self.commit("Clarify setup (#7)", {"README.md": "docs"})
        self.commit("Bump runtime dependency (#8)", {"apps/api/src/lib.rs": "dependency"})
        self.commit("Refresh runtime dependency (#9)", author="dependabot[bot] <bot@example.test>")
        self.commit("Upgrade JS tooling to Vite, Vitest and Oxc (#10)")
        self.commit("Fix desktop DM avatar test and API clippy (#11)")
        self.commit("Fix message editor limit feedback and browser regression coverage (#12)")
        self.commit("Fix macOS CI window isolation and message action hit targets (#14)")
        newest = self.commit("Fix stale queued push delivery (#13)", {"apps/api/src/push/delivery.rs": "fix"})
        expected = (
            "• Fix stale queued push delivery (#13)\n"
            "• Fix macOS CI window isolation and message action hit targets (#14)\n"
            "• Fix message editor limit feedback and browser regression coverage (#12)"
        )
        current = self.produce(self.latest(12, newest), old)
        self.assertEqual(current["notes"], expected)
        self.assertEqual(self.produce(self.latest(12, newest))["notes"], expected + "\n• Initial feature (#1)")

    def test_notes_for_some_desktop_apps_are_labelled_and_others_left_out(self):
        first = self.commit("Initial feature")
        old = self.produce(self.latest(1, first))
        self.commit("Tray menu", {"apps/native/windows/src/tray.rs": "windows"})
        self.commit("Mac menus", {"apps/native/apple/Sources/CaperCore/AppKitCaperMenu.swift": "mac"})
        self.commit("Phone sheet", {"apps/native/apple/Sources/CaperCore/UIKitReleaseNotes.swift": "ios"})
        self.commit("Android sheet", {"apps/native/android/app/src/main/java/Sheet.kt": "android"})
        self.commit("Desktop composer", {"apps/native/client/src/compose.rs": "both"})
        self.commit("Font", {"shared/fonts/inrond.css": "all"})
        self.commit("Web and Linux", {"apps/web/src/A.tsx": "web", "apps/native/linux/src/a.rs": "linux"})
        self.commit("Improve CI", {".github/workflows/native.yml": "ci"})
        newest = self.commit("Faster delivery", {"apps/api/src/push/delivery.rs": "server"})
        current = self.produce(self.latest(2, newest), old)
        self.assertEqual(
            current["notes"],
            "• Faster delivery\n• Linux: Web and Linux\n• Font\n• Windows, Linux: Desktop composer\n"
            "• macOS: Mac menus\n• Windows: Tray menu",
        )
        # Retained labelled notes still lose commits that later turned out internal.
        current["changelog"][0]["notes"] += "\n• Windows: Improve CI"
        self.assertNotIn("Improve CI", self.produce(self.latest(2, newest), current)["changelog"][0]["notes"])

    def test_store_notes_use_their_platforms_highlights_else_a_matching_commit(self):
        sha = "a" * 40
        answer = self.repo / "answer.json"

        def highlight(title, platforms):
            return {"title": title, "body": "Body.", "platforms": platforms, "commits": []}

        answer.write_text(
            json.dumps(
                {
                    "revision": sha,
                    "evidence": "x",
                    "result": {
                        "highlights": [highlight("Mac menus", ["macos"]), highlight("Faster", ["ios", "android"])]
                    },
                }
            )
        )
        self.assertEqual(release_notes.drafted(answer, sha, "ios"), [("Faster", "Body.")])
        self.assertEqual(release_notes.drafted(answer, "b" * 40, "ios"), [])
        self.assertEqual(release_notes.drafted(self.repo / "missing.json", sha, "ios"), [])
        two = [("One", "x"), ("Two", "y")]
        self.assertEqual(release_notes.notes("ios", sha, two, None, [], 15), "• One\nx")
        self.assertEqual(release_notes.notes("ios", sha, two, None, [], 16), "• One\nx\n\n• Two\ny")
        self.assertEqual(release_notes.notes("android", sha, two, None, [], 13), "One: x\nTwo: y")
        windows = ["apps/native/windows/src/tray.rs"]
        self.assertEqual(
            release_notes.notes("ios", sha, [], "Tray menu", windows, 4000), "Latest Caper build from aaaaaaa."
        )
        mac = ["apps/native/apple/Sources/CaperCore/AppKitCaperMenu.swift"]
        self.assertEqual(
            release_notes.notes("ios", sha, [], "Mac menus", mac, 4000), "Latest Caper build from aaaaaaa."
        )
        phone = ["apps/native/apple/Sources/CaperUIKit/Browse.swift"]
        self.assertEqual(release_notes.notes("ios", sha, [], "Browse", phone, 4000), "Browse")
        self.assertEqual(release_notes.notes("android", sha, [], "Fix API", ["apps/api/src/lib.rs"], 4000), "Fix API")
        # A build with nothing for this platform repeats its What's New history, newest first.
        feed = json.dumps(
            {
                "releases": [
                    {"revision": "c" * 40, "highlights": [highlight("Old", ["ios"])]},
                    {"revision": "b" * 40, "highlights": [highlight("Newer", ["ios"])]},
                    {"revision": sha, "highlights": [highlight("Current", ["ios"])]},
                ]
            }
        ).encode()
        earlier = release_notes.recent(feed, sha)
        self.assertEqual(earlier, [("Newer", "Body."), ("Old", "Body.")])
        self.assertEqual(release_notes.recent(b"not json", sha), [])
        self.assertEqual(
            release_notes.notes("ios", sha, [], "Tray menu", windows, 4000, earlier),
            "Nothing new for iPhone in this build.\n\nRecent changes\n\n• Newer\nBody.\n\n• Old\nBody.",
        )
        self.assertEqual(
            release_notes.notes("android", sha, [], "Tray menu", windows, 67, earlier),
            "Nothing new for Android in this build. Recent changes:\nNewer: Body.",
        )

    def test_test_paths_do_not_hide_mixed_product_changes(self):
        first = self.commit("Initial feature")
        old = self.produce(self.latest(1, first))
        self.commit(
            "Improve regression coverage",
            {
                "apps/web/src/server/chat.test.ts": "test",
                "apps/web/src/chat/Chat.spec.tsx": "test",
                "apps/api/src/push/tests.rs": "test",
                "apps/api/src/direct/tests/recovery.rs": "test",
                "apps/native/android/app/src/test/java/ModelTest.kt": "test",
                "apps/native/android/app/src/androidTest/java/MenuUiTest.kt": "test",
                "shared/fonts/test_native_fonts.py": "test",
                "tests/test_native_changelog.py": "test",
            },
        )
        newest = self.commit(
            "Add microphone test playback",
            {"shared/messages/mic-playback.ts": "feature", "shared/messages/mic-playback.test.ts": "test"},
        )
        self.assertEqual(self.produce(self.latest(2, newest), old)["notes"], "• Add microphone test playback")

    def test_product_assets_migrations_and_deletions_are_changes(self):
        first = self.commit("Initial feature")
        old = self.produce(self.latest(1, first))
        self.commit("Align controls", {"shared/design.css": "styles"})
        self.commit("Add notification settings", {"apps/api/migrations/notifications.sql": "migration"})
        self.commit("Improve launcher icon", {"assets/icon.svg": "icon"})
        self.commit("Improve emoji artwork", {"shared/emoji/café.svg": "artwork"})
        newest = self.commit("Remove obsolete desktop screen", {"apps/native/desktop/src/main.rs": None})
        self.assertEqual(
            self.produce(self.latest(2, newest), old)["notes"],
            "• Remove obsolete desktop screen\n• Improve emoji artwork\n• Improve launcher icon\n"
            "• Add notification settings\n• Align controls",
        )

    def test_merge_notes_use_only_first_parent_product_changes(self):
        first = self.commit("Initial feature")
        old = self.produce(self.latest(1, first))
        self.git("checkout", "-qb", "feature")
        self.commit("Implementation detail", {"shared/messages/chat.ts": "feature"})
        self.git("checkout", "-q", "-")
        self.git("merge", "--no-ff", "-qm", "Add channel navigation (#2)", "feature")
        self.git("checkout", "-qb", "checks")
        self.commit("Test implementation detail", {"shared/messages/chat.test.ts": "test"})
        self.git("checkout", "-q", "-")
        self.git("merge", "--no-ff", "-qm", "Improve navigation checks (#3)", "checks")
        newest = self.git("rev-parse", "HEAD")
        self.assertEqual(self.produce(self.latest(2, newest), old)["notes"], "• Add channel navigation (#2)")

    def test_retained_history_and_reruns_clean_old_unfiltered_notes(self):
        self.commit("Fix user-facing delivery (#1)", {"apps/api/src/push/delivery.rs": "fix"})
        internal = self.commit("Improve delivery checks (#2)", {"apps/api/src/push/tests.rs": "test"})
        old = self.latest(9, internal)
        old.update(
            notes="• Improve delivery checks (#2)\n• Fix user-facing delivery (#1)",
            changelog_from_build=0,
            changelog=[
                {
                    "build": 9,
                    "version": "0.1.9",
                    "notes": "• Improve delivery checks (#2)\n• Fix user-facing delivery (#1)",
                }
            ],
        )
        rerun = self.produce(self.latest(9, internal), old)
        self.assertEqual(rerun["notes"], "• Fix user-facing delivery (#1)")
        self.assertEqual(rerun["changelog"][0]["notes"], rerun["notes"])
        self.assertEqual(self.produce(self.latest(9, internal), rerun), rerun)
        newest = self.commit("Fix sign-in recovery (#3)")
        current = self.produce(self.latest(12, newest), old)
        self.assertEqual(current["changelog"][1]["notes"], "• Fix user-facing delivery (#1)")
        self.assertEqual([entry["build"] for entry in current["changelog"]], [12, 9])
        self.assertEqual(current["changelog_from_build"], 0)

    def test_retained_unknown_empty_and_ambiguous_notes_are_preserved(self):
        self.commit("Improve delivery", {"apps/api/src/push/tests.rs": "test"})
        newest = self.commit("Improve delivery", {"apps/api/src/push/delivery.rs": "fix"})
        old = self.latest(9, newest)
        old.update(
            notes="• Improve delivery\n• Custom release summary\nAdditional context.",
            changelog_from_build=0,
            changelog=[{"build": 9, "version": "0.1.9", "notes": ""}],
        )
        self.assertEqual(self.produce(self.latest(9, newest), old), old)

    def test_internal_only_build_is_not_reported_as_identical_source(self):
        first = self.commit("Initial feature")
        old = self.produce(self.latest(1, first))
        newest = self.commit("Improve CI", {".github/workflows/native.yml": "ci"})
        current = self.produce(self.latest(2, newest), old)
        self.assertEqual(current["notes"], "• No user-facing changes in this build.")
        self.assertEqual(current["changelog"][0]["notes"], current["notes"])
        self.assertEqual(current["changelog_from_build"], 0)
        old["notes"] = "• Improve CI"
        old["changelog"][0]["notes"] = "• Improve CI"
        old["commit"] = newest
        rerun = self.produce(self.latest(1, newest), old)
        self.assertEqual(rerun["notes"], "• No user-facing changes in this build.")
        self.assertEqual(rerun["changelog"][0]["notes"], rerun["notes"])

    def test_legacy_bootstrap_and_rerun_do_not_invent_or_lose_notes(self):
        first = self.commit("Already installed")
        old = self.latest(18, first)
        newest = self.commit("New change")
        current = self.produce(self.latest(20, newest), old)
        self.assertEqual(current["changelog_from_build"], 18)
        self.assertEqual(current["changelog"], [{"build": 20, "version": "0.1.20", "notes": "• New change"}])
        self.assertEqual(self.produce(self.latest(20, newest), current), current)

    def test_rollback_and_same_source_rebuild_are_explicit(self):
        first = self.commit("Earlier source")
        newest = self.commit("Later source")
        old = self.produce(self.latest(5, newest))
        rollback = self.produce(self.latest(6, first), old)
        self.assertEqual(rollback["notes"], f"• Rebuilt earlier source {first[:7]}; replaces the previous release.")
        rebuilt = self.produce(self.latest(7, first), rollback)
        self.assertEqual(rebuilt["notes"], "• Rebuilt the same source; no new code changes.")

    def test_published_build_number_cannot_regress_or_change_source(self):
        first = self.commit("First")
        second = self.commit("Second")
        old = self.latest(5, first)
        with self.assertRaises(subprocess.CalledProcessError):
            self.produce(self.latest(4, second), old)
        with self.assertRaises(subprocess.CalledProcessError):
            self.produce(self.latest(5, second), old)

    def test_size_limit_keeps_whole_groups_and_advances_exact_cutoff(self):
        manifest = self.latest(12, "abc")
        manifest.update(
            changelog_from_build=0,
            changelog=[
                {"build": 12, "version": "0.1.12", "notes": "Newest"},
                {"build": 9, "version": "0.1.9", "notes": "Keep this"},
                {"build": 4, "version": "0.1.4", "notes": "ü" * 200},
            ],
        )
        limit = len(changelog.encode({**manifest, "changelog": manifest["changelog"][:2], "changelog_from_build": 4}))
        with patch.object(changelog, "MAX_MANIFEST_BYTES", limit):
            result = changelog.fit(manifest)
        self.assertEqual(len(changelog.encode(result)), limit)
        self.assertEqual([entry["build"] for entry in result["changelog"]], [12, 9])
        self.assertEqual(result["changelog_from_build"], 4)
        with patch.object(changelog, "MAX_MANIFEST_BYTES", 10), self.assertRaises(ValueError):
            changelog.fit(result)


class StoreBuildTests(unittest.TestCase):
    def test_only_changes_built_into_a_phone_app_upload_it(self):
        def uploads(*paths):
            return [p for p in ("ios", "android") if store_builds.changed(p, paths)]

        # Desktop, web and server changes leave both stores alone.
        self.assertEqual(
            uploads(
                "apps/native/windows/src/scroll.rs",
                "apps/native/desktop/build.sh",
                "apps/native/client/src/chat.rs",
                "apps/native/apple/Sources/CaperCore/AppKitCaperMenu.swift",
                "apps/web/src/chat/Chat.tsx",
                "apps/web/public/robots.txt",
                "apps/api/src/lib.rs",
                "apps/native/android/README.md",
                "apps/native/android/app/src/test/java/ModelTest.kt",
            ),
            [],
        )
        self.assertEqual(uploads("apps/native/apple/Sources/CaperUIKit/Browse.swift"), ["ios"])
        self.assertEqual(uploads("apps/native/apple/Sources/CaperCore/Chat.swift"), ["ios"])
        self.assertEqual(uploads("apps/native/android/app/src/main/java/Chat.kt"), ["android"])
        for shared in (
            "apps/native/mobile/src/lib.rs",
            "apps/native/client/src/names.rs",
            "shared/messages/formatting.rs",
            "apps/web/public/audio/speaker-test.wav",
            ".github/workflows/release.yml",
        ):
            self.assertEqual(uploads(shared), ["ios", "android"], shared)

    def test_the_last_upload_is_the_newest_push_run_whose_store_job_passed(self):
        runs = [
            {"id": 9, "status": "in_progress", "event": "push", "head_sha": "current"},
            {"id": 8, "status": "completed", "event": "push", "head_sha": "skipped"},
            {"id": 7, "status": "completed", "event": "push", "head_sha": "failed"},
            {"id": 6, "status": "completed", "event": "push", "head_sha": "uploaded"},
            {"id": 5, "status": "completed", "event": "workflow_dispatch", "head_sha": "manual"},
        ]
        jobs = {
            8: [{"name": "iOS / TestFlight", "conclusion": "skipped"}],
            7: [{"name": "iOS / TestFlight", "conclusion": "failure"}],
            6: [{"name": "iOS / TestFlight", "conclusion": "success"}],
            5: [{"name": "Android / release APK", "conclusion": "success"}],
        }

        def gh(path):
            if "/jobs" in path:
                return {"jobs": jobs[int(path.split("/runs/")[1].split("/")[0])]}
            return {"workflow_runs": runs}

        with patch.object(store_builds, "gh", gh):
            self.assertEqual(store_builds.last_upload("o/r", "iOS / TestFlight", 9), "uploaded")
            # A manual run may have built another commit, so it is no baseline.
            self.assertIsNone(store_builds.last_upload("o/r", "Android / release APK", 9))


if __name__ == "__main__":
    unittest.main()
