#!/usr/bin/env python3
"""Which store builds (TestFlight, Google Play) a native release uploads.

A release goes to a store only when something that builds into that phone app
changed since the last release whose store job succeeded, so a desktop, web or
server change does not hand testers an identical build. Manual runs, and any
case without a known earlier upload, always upload. Prints `ios=true|false`
and `android=true|false` lines for $GITHUB_OUTPUT.

    store_builds.py SHA   # in release.yml; needs GH_TOKEN, GITHUB_REPOSITORY, GITHUB_RUN_ID, GITHUB_EVENT_NAME
"""

import argparse
import json
import os
import subprocess
import sys

try:
    from .native_changelog import TEST_DIRECTORIES, TEST_FILE, path_platforms
except ImportError:
    from native_changelog import TEST_DIRECTORIES, TEST_FILE, path_platforms

JOBS = {"ios": "iOS / TestFlight", "android": "Android / release APK"}
# Build inputs both phone apps share; release tooling counts so its fixes reach the stores.
SHARED = (
    "apps/native/mobile/",
    "apps/native/client/src/names.rs",
    "apps/web/public/audio/",
    "apps/web/public/caper-face.svg",
    "shared/",
    "scripts/",
    ".github/",
    "pyproject.toml",
    "uv.lock",
)
SEARCHED_RUNS = 100


def builds_into(platform, path):
    """Whether a changed path can change `platform`'s store build."""
    if path.endswith(".md") or TEST_FILE.search(path):
        return False
    if TEST_DIRECTORIES.intersection(part.lower() for part in path.split("/")):
        return False
    if path.startswith("apps/native/android/"):
        return platform == "android"
    if path.startswith("apps/native/apple/"):
        return platform in path_platforms(path)
    return path.startswith(SHARED)


def changed(platform, paths):
    return any(builds_into(platform, path) for path in paths)


def gh(path):
    result = subprocess.run(["gh", "api", path], capture_output=True, text=True, check=True)
    return json.loads(result.stdout)


def last_upload(repo, job_name, run_id):
    """The commit of the newest earlier push release whose `job_name` succeeded,
    or None when unknown (none found, or a manual run whose commit may differ)."""
    runs = gh(f"repos/{repo}/actions/workflows/release.yml/runs?branch=main&per_page={SEARCHED_RUNS}")
    for run in runs["workflow_runs"]:
        if run["id"] >= run_id or run["status"] != "completed":
            continue
        jobs = gh(f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=100")["jobs"]
        if any(job["name"] == job_name and job["conclusion"] == "success" for job in jobs):
            return run["head_sha"] if run["event"] == "push" else None
    return None


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sha")
    args = parser.parse_args()
    repo, run_id = os.environ["GITHUB_REPOSITORY"], int(os.environ["GITHUB_RUN_ID"])
    manual = os.environ.get("GITHUB_EVENT_NAME") != "push"
    for platform, job_name in JOBS.items():
        upload = True
        base = None if manual else last_upload(repo, job_name, run_id)
        if base and git("merge-base", "--is-ancestor", base, args.sha).returncode == 0:
            paths = git("diff", "--name-only", base, args.sha).stdout.splitlines()
            upload = changed(platform, paths)
            print(
                f"::notice::{job_name}: {'uploads' if upload else 'skipped, nothing changed for it'} since {base[:7]}.",
                file=sys.stderr,
            )
        print(f"{platform}={'true' if upload else 'false'}")


if __name__ == "__main__":
    main()
