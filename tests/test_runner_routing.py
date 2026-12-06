import json
import os
from pathlib import Path
import subprocess
import tempfile
import textwrap
import unittest


WORKFLOW = Path(__file__).resolve().parents[1] / ".github/workflows/mac-route.yml"


class RunnerRoutingTests(unittest.TestCase):
    def route(self, **overrides):
        # Execute the workflow's shell entry point, with only the GitHub API
        # replaced. Assertions cover the outputs consumed by calling workflows.
        script = textwrap.dedent(WORKFLOW.read_text().split("        run: |\n", 1)[1])
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            curl = root / "curl"
            curl.write_text('#!/usr/bin/env bash\nprintf "%s" "$RUNNER_RESPONSE"\n')
            curl.chmod(0o755)
            output = root / "outputs"
            env = {
                **os.environ,
                "PATH": f"{root}:{os.environ['PATH']}",
                "MAC": "on",
                "WINDOWS": "on",
                "LINUX": "on",
                "EVENT": "push",
                "REF": "refs/heads/main",
                "ATTEMPT": "1",
                "REPO": "fixture/repository",
                "TOKEN": "fixture-token",
                "GITHUB_OUTPUT": str(output),
                "GITHUB_STEP_SUMMARY": str(root / "summary"),
                "RUNNER_RESPONSE": json.dumps(
                    {
                        "runners": [
                            {"status": "online", "labels": [{"name": label}]}
                            for label in ("josemac", "josewin", "joselinux", "joselinux-arm")
                        ]
                    }
                ),
                **overrides,
            }
            result = subprocess.run(["bash", "-e", "-c", script], env=env, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            return dict(line.split("=", 1) for line in output.read_text().splitlines())

    def test_enabled_online_desktops_route_self_hosted(self):
        for event in ("push", "workflow_dispatch"):
            with self.subTest(event=event):
                self.assertEqual(
                    self.route(EVENT=event),
                    {"windows": "true", "linux": "true", "linux_arm": "true"},
                )

    def test_each_route_uses_its_own_switch_and_label(self):
        outputs = self.route(
            WINDOWS="off",
            RUNNER_RESPONSE=json.dumps({"runners": [{"status": "online", "labels": [{"name": "josewin"}]}]}),
        )
        self.assertEqual(outputs, {"windows": "false", "linux": "false", "linux_arm": "false"})

    def test_self_hosted_routes_fail_closed(self):
        for overrides in (
            {"MAC": "off", "WINDOWS": "off", "LINUX": "off"},
            {"EVENT": "pull_request"},
            {"REF": "refs/heads/feature"},
            {"ATTEMPT": "2"},
            {"TOKEN": ""},
            {"RUNNER_RESPONSE": "unavailable"},
            {"RUNNER_RESPONSE": '{"runners": []}'},
        ):
            with self.subTest(overrides=overrides):
                outputs = self.route(**overrides)
                self.assertEqual(outputs, {"windows": "false", "linux": "false", "linux_arm": "false"})

    def run_fallback(self, jobs, workflow_runs=None, attempt=1):
        workflow = WORKFLOW.with_name("mac-runner-fallback.yml")
        script = textwrap.dedent(workflow.read_text().split("        run: |\n", 1)[1])
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            gh = root / "gh"
            gh.write_text(
                "#!/usr/bin/env python3\n"
                + textwrap.dedent("""\
                    import os
                    from pathlib import Path
                    import subprocess
                    import sys

                    path = next(arg for arg in sys.argv if arg.startswith("repos/"))
                    if "/jobs?" in path:
                        if "--jq" in sys.argv:
                            subprocess.run(
                                ["jq", "-r", sys.argv[sys.argv.index("--jq") + 1]],
                                input=os.environ["TEST_JOBS"],
                                text=True,
                                check=True,
                            )
                        else:
                            print(os.environ["TEST_JOBS"])
                    elif "/actions/runs?status=queued" in path:
                        print(f"123 456 main {os.environ['TEST_ATTEMPT']}")
                    elif "/actions/runs?status=in_progress" in path:
                        pass
                    elif path.endswith(("/cancel", "/rerun")):
                        with Path(os.environ["TEST_ACTIONS"]).open("a") as output:
                            output.write(path.rsplit("/", 1)[-1] + "\\n")
                    elif path.endswith("/runs/123"):
                        print("completed")
                    elif "/actions/workflows/456/runs?" in path:
                        if "--jq" in sys.argv:
                            subprocess.run(
                                ["jq", "-r", sys.argv[sys.argv.index("--jq") + 1]],
                                input=os.environ["TEST_WORKFLOW_RUNS"],
                                text=True,
                                check=True,
                            )
                        else:
                            print(os.environ["TEST_WORKFLOW_RUNS"])
                    else:
                        raise SystemExit("Unexpected API call: " + path)
                    """)
            )
            gh.chmod(0o755)
            actions = root / "actions"
            env = {
                **os.environ,
                "PATH": f"{root}:{os.environ['PATH']}",
                "REPO": "fixture/repository",
                "RUNNER_TOKEN": "",
                "MAX_WAIT_MINUTES": "60",
                "MAX_BUSY_WAIT_MINUTES": "180",
                "TEST_ACTIONS": str(actions),
                "TEST_ATTEMPT": str(attempt),
                "TEST_JOBS": json.dumps({"jobs": jobs}),
                "TEST_WORKFLOW_RUNS": json.dumps({"workflow_runs": workflow_runs or []}),
            }
            result = subprocess.run(["bash", "-e", "-c", script], env=env, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            return actions.read_text() if actions.exists() else ""

    def test_fallback_never_cancels_unsuperseded_local_mac_work(self):
        windows = {
            "name": "Desktop / windows-x64",
            "status": "queued",
            "conclusion": None,
            "labels": ["self-hosted", "josewin"],
            "created_at": "2000-01-01T00:00:00Z",
        }
        for label in ("josemac-ui", "josemac-sim"):
            for status in ("queued", "in_progress", "completed"):
                with self.subTest(label=label, status=status):
                    actions = self.run_fallback(
                        [
                            windows,
                            {
                                **windows,
                                "name": "macOS / Apple-Silicon",
                                "labels": ["self-hosted", label],
                                "status": status,
                            },
                        ]
                    )
                    self.assertEqual(actions, "cancel\nrerun\n" if status == "completed" else "")

    def test_fallback_cancels_superseded_queued_or_doomed_local_mac_runs(self):
        pending_newer = [{"id": 124, "status": "pending"}]
        completed_newer = [{"id": 124, "status": "completed"}]

        # Superseded while Mac jobs are still queued (e.g. offline Mac): cancel without re-running.
        self.assertEqual(
            self.run_fallback(
                [
                    {
                        "name": "macOS / Apple-Silicon",
                        "status": "queued",
                        "conclusion": None,
                        "labels": ["self-hosted", "josemac-ui"],
                    },
                    {
                        "name": "iOS / TestFlight",
                        "status": "queued",
                        "conclusion": None,
                        "labels": ["self-hosted", "josemac-sim"],
                    },
                ],
                workflow_runs=pending_newer,
            ),
            "cancel\n",
        )

        # Superseded on a re-run (attempt 2) while Mac jobs are still queued: still cancel.
        self.assertEqual(
            self.run_fallback(
                [
                    {
                        "name": "macOS / Apple-Silicon",
                        "status": "queued",
                        "conclusion": None,
                        "labels": ["self-hosted", "josemac-ui"],
                    }
                ],
                workflow_runs=pending_newer,
                attempt=2,
            ),
            "cancel\n",
        )

        # Superseded while healthy Mac build is actively running: leave it running.
        self.assertEqual(
            self.run_fallback(
                [
                    {
                        "name": "Desktop checks / linux-x64",
                        "status": "completed",
                        "conclusion": "success",
                        "labels": ["ubuntu-24.04"],
                    },
                    {
                        "name": "macOS / Apple-Silicon",
                        "status": "in_progress",
                        "conclusion": None,
                        "labels": ["self-hosted", "josemac-ui"],
                    },
                ],
                workflow_runs=pending_newer,
            ),
            "",
        )

        # Superseded while Mac build is running, but a required Desktop gate already failed: cancel.
        self.assertEqual(
            self.run_fallback(
                [
                    {
                        "name": "Desktop checks / linux-x64",
                        "status": "completed",
                        "conclusion": "failure",
                        "labels": ["ubuntu-24.04"],
                    },
                    {
                        "name": "iOS / TestFlight",
                        "status": "in_progress",
                        "conclusion": None,
                        "labels": ["self-hosted", "josemac-sim"],
                    },
                ],
                workflow_runs=pending_newer,
            ),
            "cancel\n",
        )

        # Superseded after Apple Silicon succeeded and Publish is in progress while Intel is queued: leave running.
        self.assertEqual(
            self.run_fallback(
                [
                    {
                        "name": "macOS / Apple-Silicon",
                        "status": "completed",
                        "conclusion": "success",
                        "labels": ["self-hosted", "josemac-ui"],
                    },
                    {
                        "name": "Publish native-latest",
                        "status": "in_progress",
                        "conclusion": None,
                        "labels": ["ubuntu-24.04"],
                    },
                    {
                        "name": "macOS / Intel",
                        "status": "queued",
                        "conclusion": None,
                        "labels": ["self-hosted", "josemac-ui"],
                    },
                ],
                workflow_runs=pending_newer,
            ),
            "",
        )

        # Only a completed newer run exists (no active/pending successor): do not cancel.
        self.assertEqual(
            self.run_fallback(
                [
                    {
                        "name": "macOS / Apple-Silicon",
                        "status": "queued",
                        "conclusion": None,
                        "labels": ["self-hosted", "josemac-ui"],
                    }
                ],
                workflow_runs=completed_newer,
            ),
            "",
        )

    def test_release_sequences_macos_intel_after_apple_silicon(self):
        release = WORKFLOW.with_name("release.yml").read_text()
        intel_block = release.split("  macos-intel:\n", 1)[1].split("  testflight:\n", 1)[0]
        self.assertIn("needs: [resolve, macos]", intel_block)


if __name__ == "__main__":
    unittest.main()
