#!/usr/bin/env python3
"""Hand a freshly uploaded iOS build to every TestFlight tester group.

Uploading only makes a build appear in App Store Connect. This waits for Apple
to finish processing it, sets its "What to Test" text, adds it to each beta
group that does not already receive every build automatically, and submits it
for beta app review when an external group (such as the public link) needs it
and no earlier build is still waiting for review.

Environment: NOTARY_KEY_PATH (.p8), NOTARY_KEY_ID, NOTARY_ISSUER, BUILD_NUMBER,
CAPER_IOS_BUNDLE_ID (default chat.caper.ios), WHAT_TO_TEST (optional).
Requires PyJWT with the cryptography backend.
"""

from __future__ import annotations

import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

import jwt

API = "https://api.appstoreconnect.apple.com/v1"
PROCESSING_TIMEOUT_S = 40 * 60
GROUP_VISIBILITY_TIMEOUT_S = 10 * 60
GET_ATTEMPTS = 10
GET_RETRY_S = 30


def token() -> str:
    with open(os.environ["NOTARY_KEY_PATH"], encoding="utf-8") as key:
        private_key = key.read()
    now = int(time.time())
    return jwt.encode(
        {"iss": os.environ["NOTARY_ISSUER"], "iat": now, "exp": now + 15 * 60, "aud": "appstoreconnect-v1"},
        private_key,
        algorithm="ES256",
        headers={"kid": os.environ["NOTARY_KEY_ID"], "typ": "JWT"},
    )


def call(method: str, path: str, body: dict | None = None, query: dict | None = None) -> tuple[int, dict]:
    # Apple's API sometimes answers 5xx or stops accepting connections for a few
    # minutes. Reads are safe to repeat, so retry them with a bound; writes keep
    # their own handling below.
    attempts = GET_ATTEMPTS if method == "GET" else 1
    for attempt in range(1, attempts + 1):
        try:
            status, detail = request_once(method, path, body, query)
        except OSError as error:  # URLError, timeouts and resets
            if attempt == attempts:
                raise
            print(f"{method} {path}: {error}; retrying in {GET_RETRY_S} seconds", flush=True)
            time.sleep(GET_RETRY_S)
            continue
        if status < 500 or attempt == attempts:
            return status, detail
        print(f"{method} {path}: Apple returned HTTP {status}; retrying in {GET_RETRY_S} seconds", flush=True)
        time.sleep(GET_RETRY_S)
    raise AssertionError("unreachable")


def request_once(method: str, path: str, body: dict | None, query: dict | None) -> tuple[int, dict]:
    url = f"{API}{path}"
    if query:
        url += "?" + urllib.parse.urlencode(query)
    data = json.dumps(body).encode() if body is not None else None
    request = urllib.request.Request(
        url,
        data=data,
        method=method,
        headers={
            "Authorization": f"Bearer {token()}",
            "Content-Type": "application/json",
        },
    )
    try:
        with urllib.request.urlopen(request, timeout=60) as response:
            raw = response.read()
            return response.status, json.loads(raw) if raw else {}
    except urllib.error.HTTPError as error:
        raw = error.read()
        try:
            detail = json.loads(raw)
        except ValueError:
            detail = {"raw": raw.decode(errors="replace")}
        return error.code, detail


def must(result: tuple[int, dict], what: str) -> dict:
    status, body = result
    if status >= 300:
        sys.exit(f"{what} failed with HTTP {status}: {json.dumps(body)[:2000]}")
    return body


def main() -> None:
    bundle_id = os.environ.get("CAPER_IOS_BUNDLE_ID", "chat.caper.ios")
    build_number = os.environ["BUILD_NUMBER"]
    notes = os.environ.get("WHAT_TO_TEST", "").strip()[:4000]

    apps = must(call("GET", "/apps", query={"filter[bundleId]": bundle_id}), "Looking up the app")["data"]
    if not apps:
        sys.exit(f"No App Store Connect app has bundle ID {bundle_id}.")
    app_id = apps[0]["id"]

    # Apple lists the build a few minutes after upload and then processes it.
    deadline = time.monotonic() + PROCESSING_TIMEOUT_S
    build = None
    while time.monotonic() < deadline:
        found = must(
            call(
                "GET",
                "/builds",
                query={
                    "filter[app]": app_id,
                    "filter[version]": build_number,
                    "limit": "1",
                },
            ),
            "Looking up the build",
        )["data"]
        state = found[0]["attributes"].get("processingState") if found else "NOT_LISTED"
        print(f"Build {build_number}: {state}", flush=True)
        if state == "VALID":
            build = found[0]
            break
        if state in {"FAILED", "INVALID"}:
            sys.exit(f"App Store Connect rejected build {build_number} ({state}); see the email from Apple.")
        time.sleep(30)
    if build is None:
        sys.exit(f"Build {build_number} was not processed within {PROCESSING_TIMEOUT_S // 60} minutes.")
    build_id = build["id"]

    if notes:
        localizations = must(call("GET", f"/builds/{build_id}/betaBuildLocalizations"), "Reading What to Test")["data"]
        english = next((item for item in localizations if item["attributes"].get("locale") == "en-US"), None)
        if english:
            must(
                call(
                    "PATCH",
                    f"/betaBuildLocalizations/{english['id']}",
                    {
                        "data": {
                            "type": "betaBuildLocalizations",
                            "id": english["id"],
                            "attributes": {"whatsNew": notes},
                        }
                    },
                ),
                "Updating What to Test",
            )
        else:
            must(
                call(
                    "POST",
                    "/betaBuildLocalizations",
                    {
                        "data": {
                            "type": "betaBuildLocalizations",
                            "attributes": {"locale": "en-US", "whatsNew": notes},
                            "relationships": {"build": {"data": {"type": "builds", "id": build_id}}},
                        }
                    },
                ),
                "Setting What to Test",
            )

    groups = must(call("GET", f"/apps/{app_id}/betaGroups", query={"limit": "200"}), "Listing tester groups")["data"]
    if not groups:
        print("::warning::No TestFlight tester groups exist yet; create one in App Store Connect → TestFlight.")
    external = False
    for group in groups:
        attributes = group["attributes"]
        name = attributes.get("name", group["id"])
        if attributes.get("isInternalGroup") and attributes.get("hasAccessToAllBuilds"):
            print(f"{name}: internal group already receives every build")
            continue
        # A newly VALID build can still return NOT_FOUND from the group endpoint,
        # and Apple's side sometimes answers 5xx. Retry this relationship only,
        # with a bound; never mask authorization or validation errors or upload
        # another binary to work around propagation.
        deadline = time.monotonic() + GROUP_VISIBILITY_TIMEOUT_S
        while True:
            status, body = call(
                "POST",
                f"/betaGroups/{group['id']}/relationships/builds",
                {
                    "data": [{"type": "builds", "id": build_id}],
                },
            )
            if (status != 404 and status < 500) or time.monotonic() >= deadline:
                break
            print(
                f"{name}: Apple returned HTTP {status} adding build {build_number}; retrying in 30 seconds", flush=True
            )
            time.sleep(30)
        if status >= 300 and status != 409:
            sys.exit(f"Adding the build to {name} failed with HTTP {status}: {json.dumps(body)[:2000]}")
        print(f"{name}: build {build_number} added")
        external = external or not attributes.get("isInternalGroup")

    pending = []
    if external:
        # Apple caps beta review submissions per day, so don't spend one while an
        # earlier build still waits: once it is approved, a later release's build
        # is submitted. If the lookup fails, submit as before.
        status, body = call(
            "GET",
            "/builds",
            query={
                "filter[app]": app_id,
                "filter[betaAppReviewSubmission.betaReviewState]": "WAITING_FOR_REVIEW,IN_REVIEW",
                "limit": "1",
            },
        )
        pending = body.get("data", []) if status < 300 else []
    if pending:
        print(
            f"Beta app review: build {pending[0]['attributes'].get('version')} is already waiting for review; "
            f"build {build_number} stays with internal testers, and a later build will reach external testers."
        )
    elif external:
        status, body = call(
            "POST",
            "/betaAppReviewSubmissions",
            {
                "data": {
                    "type": "betaAppReviewSubmissions",
                    "relationships": {"build": {"data": {"type": "builds", "id": build_id}}},
                }
            },
        )
        codes = {error.get("code") for error in body.get("errors", [])} if isinstance(body, dict) else set()
        if status == 409:
            print("Beta app review: already submitted or not required for this build")
        elif status == 422 and "ENTITY_UNPROCESSABLE.SUBMISSION_LIMIT_REACHED" in codes:
            # Apple caps beta review submissions per period. The build is already
            # in every group (internal testers have it); a later release's build
            # reaches external testers once the cap resets.
            print(
                f"::warning::Apple's beta app review submission limit is reached; build {build_number} "
                "stays with internal testers, and a later build will reach external testers."
            )
        elif status >= 300:
            sys.exit(f"Submitting for beta app review failed with HTTP {status}: {json.dumps(body)[:2000]}")
        else:
            print(
                "Submitted for beta app review; external testers get it once Apple approves (usually quickly after the first build)"
            )

    record_tester_build(app_id, groups, build)


def record_tester_build(app_id: str, groups: list[dict], build: dict) -> None:
    """Write the newest build every tester can install to $GITHUB_OUTPUT, and
    this build as the newest one internal testers have.

    The app's "Update available" offers the first build, and the public link is
    an external group, so it must have passed beta app review: an internal-only
    build would prompt external testers for an update TestFlight doesn't show
    them. Builds approved after this run are picked up by the next release.
    The app offers `internal` only when it already runs a build newer than the
    first, which only internal testers can install.
    """
    external = [group["id"] for group in groups if not group["attributes"].get("isInternalGroup")]
    newest = build["attributes"]["version"] if not external else None
    if external:
        status, body = call(
            "GET",
            "/builds",
            query={
                "filter[app]": app_id,
                "filter[betaGroups]": ",".join(external),
                "filter[expired]": "false",
                "filter[processingState]": "VALID",
                "sort": "-uploadedDate",
                "include": "buildBetaDetail",
                "limit": "50",
            },
        )
        if status >= 300:
            print(f"::warning::Reading which builds external testers have failed with HTTP {status}")
            return
        states = {
            item["id"]: item["attributes"].get("externalBuildState")
            for item in body.get("included", [])
            if item["type"] == "buildBetaDetails"
        }
        for item in body.get("data", []):
            detail = (item.get("relationships", {}).get("buildBetaDetail", {}).get("data") or {}).get("id")
            if states.get(detail) == "IN_BETA_TESTING":
                newest = item["attributes"]["version"]
                break
    # CFBundleVersion 2026120102.1 is release build 2026120102, version 2026.12.01.2.
    number = (newest or "").split(".")[0]
    if not (len(number) == 10 and number.isdigit()):
        print("::warning::No build is available to every TestFlight tester yet")
        return
    version = f"{number[:4]}.{number[4:6]}.{number[6:8]}.{int(number[8:])}"
    internal = build["attributes"]["version"].split(".")[0]
    print(f"Every tester can install build {number} ({version}); internal testers have {internal}")
    if output := os.environ.get("GITHUB_OUTPUT"):
        with open(output, "a", encoding="utf-8") as file:
            file.write(f"build={number}\nversion={version}\ninternal={internal}\n")


if __name__ == "__main__":
    main()
