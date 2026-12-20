"""Fixture-driven Android UI parity smoke test for one fresh API 36 emulator."""

from __future__ import annotations

import json
import os
from pathlib import Path
import re
import subprocess
import time
import traceback
import urllib.request
import xml.etree.ElementTree as ET


ROOT = Path(__file__).resolve().parent
DIST = ROOT / "dist"
OUTPUT = DIST / "ui"
APK = Path(os.environ.get("CAPER_ANDROID_FIXTURE_APK", DIST / "Caper-android-fixture-debug.apk"))
PACKAGE = "chat.caper.android.debug"
ACTIVITY = f"{PACKAGE}/chat.caper.android.MainActivity"


def adb(*args: str, timeout: int = 120) -> str:
    return subprocess.check_output(["adb", *args], text=True, timeout=timeout).strip()


def fixture(body: dict) -> None:
    request = urllib.request.Request(
        "http://127.0.0.1:3001/__fixture/control",
        data=json.dumps(body).encode(),
        headers={"content-type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(request, timeout=5) as response:
        assert response.status == 200


def hierarchy() -> ET.Element:
    """Read a fresh hierarchy, tolerating transient uiautomator/animation failures.

    `uiautomator dump` writes diagnostics to stdout and can leave an empty or
    stale destination file when the window is changing. Never parse that
    command output as XML, and preserve enough evidence to debug a final CI
    failure rather than surfacing an opaque ElementTree error.
    """
    attempts: list[str] = []
    raw = b""
    for attempt in range(1, 5):
        subprocess.run(
            ["adb", "shell", "rm", "-f", "/sdcard/caper-ui.xml"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=30,
            check=False,
        )
        dumped = subprocess.run(
            ["adb", "shell", "uiautomator", "dump", "--compressed", "/sdcard/caper-ui.xml"],
            capture_output=True,
            timeout=30,
            check=False,
        )
        fetched = subprocess.run(
            ["adb", "exec-out", "cat", "/sdcard/caper-ui.xml"],
            capture_output=True,
            timeout=30,
            check=False,
        )
        raw = fetched.stdout
        start = raw.find(b"<hierarchy")
        end = raw.rfind(b"</hierarchy>")
        attempts.append(
            f"attempt {attempt}: dump={dumped.returncode} cat={fetched.returncode} "
            f"bytes={len(raw)} stdout={dumped.stdout.decode(errors='replace').strip()!r} "
            f"stderr={dumped.stderr.decode(errors='replace').strip()!r}"
        )
        if dumped.returncode == 0 and fetched.returncode == 0 and start >= 0 and end >= start:
            try:
                return ET.fromstring(raw[start : end + len(b"</hierarchy>")])
            except ET.ParseError as error:
                attempts[-1] += f" parse={error}"
        time.sleep(0.5 * attempt)

    OUTPUT.mkdir(parents=True, exist_ok=True)
    (OUTPUT / "hierarchy-failure.txt").write_text("\n".join(attempts) + "\n")
    (OUTPUT / "hierarchy-failure.xml").write_bytes(raw)
    with (OUTPUT / "hierarchy-failure.png").open("wb") as image:
        subprocess.run(["adb", "exec-out", "screencap", "-p"], stdout=image, check=False, timeout=30)
    raise AssertionError(f"Unable to acquire Android UI hierarchy after 4 attempts; diagnostics written to {OUTPUT}")


def nodes(root: ET.Element):
    return root.iter("node")


def find(
    root: ET.Element,
    *,
    text: str | None = None,
    description: str | None = None,
    contains: str | None = None,
    resource_id: str | None = None,
) -> ET.Element | None:
    for node in nodes(root):
        if text is not None and node.get("text") == text:
            return node
        if description is not None and node.get("content-desc") == description:
            return node
        if contains is not None and contains in (node.get("text", "") + node.get("content-desc", "")):
            return node
        if resource_id is not None and node.get("resource-id") == resource_id:
            return node
    return None


def button(root: ET.Element, label: str) -> ET.Element | None:
    """The target screen readers hear as the button `label`. Compose names a button
    that has children through them, and puts its role on a child covering it."""
    for node in nodes(root):
        heard = [node, *node]
        if (
            node.get("clickable") == "true"
            and any(label in (part.get("text"), part.get("content-desc")) for part in heard)
            and any(part.get("class") == "android.widget.Button" for part in heard)
        ):
            return node
    return None


def toggle(root: ET.Element, label: str) -> ET.Element | None:
    """The switch or checkbox screen readers hear as `label`. Compose gives a switch
    no class; the tree shows it as checkable and names it through a child."""
    for node in nodes(root):
        if node.get("checkable") == "true" and any(
            label in (part.get("text"), part.get("content-desc")) for part in (node, *node)
        ):
            return node
    return None


def named_field(root: ET.Element, name: str) -> bool:
    """Whether a text field is named `name` for screen readers. Compose puts the
    name on a node covering exactly the EditText, not on the EditText itself."""
    named = find(root, description=name)
    return named is not None and any(
        node.get("class") == "android.widget.EditText" and node.get("bounds") == named.get("bounds")
        for node in nodes(root)
    )


def bounds(node: ET.Element) -> tuple[int, int, int, int]:
    left, top, right, bottom = map(int, re.findall(r"-?\d+", node.get("bounds", "")))
    return left, top, right, bottom


def within(inner: ET.Element, outer: ET.Element) -> bool:
    """Whether `inner` lies inside `outer` on screen."""
    il, it, ir, ib = bounds(inner)
    ol, ot, orr, ob = bounds(outer)
    return ol <= il and ot <= it and ir <= orr and ib <= ob


def dismiss_system_not_responding(root: ET.Element) -> bool:
    """Answer Android's own "System UI isn't responding" dialog with Wait.

    A loaded CI emulator sometimes stalls System UI; the dialog then covers
    Caper and hides its nodes from uiautomator even though the app is fine.
    Only the framework's dialog (package "android") is touched.
    """
    title = next(
        (
            node
            for node in nodes(root)
            if node.get("package") == "android" and "isn't responding" in node.get("text", "")
        ),
        None,
    )
    wait = next(
        (node for node in nodes(root) if node.get("package") == "android" and node.get("text") == "Wait"),
        None,
    )
    if title is None or wait is None:
        return False
    print(f"NOTE: dismissing emulator dialog {title.get('text')!r} with Wait")
    x, y = center(wait)
    adb("shell", "input", "tap", str(x), str(y))
    time.sleep(1)
    return True


def wait_for(
    *,
    text: str | None = None,
    description: str | None = None,
    contains: str | None = None,
    resource_id: str | None = None,
    seconds: int = 20,
) -> ET.Element:
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        root = hierarchy()
        if dismiss_system_not_responding(root):
            deadline += 5
            continue
        match = find(root, text=text, description=description, contains=contains, resource_id=resource_id)
        if match is not None:
            return root
        time.sleep(0.5)
    raise AssertionError(
        f"UI did not show text={text!r}, description={description!r}, contains={contains!r}, resource_id={resource_id!r}"
    )


def center(node: ET.Element) -> tuple[int, int]:
    left, top, right, bottom = map(int, re.findall(r"\d+", node.attrib["bounds"]))
    return (left + right) // 2, (top + bottom) // 2


def drag(x1: int, x2: int, y: int, steps: int = 8) -> None:
    """A finger drag sent as separate motion events. One `input swipe` reaches a stalled emulator
    frame as a single batch (its frames take over a second), and the app sees no drag; here every
    move arrives on its own, and the drag travels far enough to commit without a fling."""
    adb("shell", "input", "motionevent", "DOWN", str(x1), str(y))
    for step in range(1, steps + 1):
        adb("shell", "input", "motionevent", "MOVE", str(x1 + (x2 - x1) * step // steps), str(y))
    adb("shell", "input", "motionevent", "UP", str(x2), str(y))


def drag_until(x1: int, x2: int, y: int, *, description: str | None = None, text: str | None = None) -> None:
    """Drags, then waits for the result; retries twice, as a stalled frame can still swallow a drag."""
    for attempt in range(3):
        drag(x1, x2, y)
        try:
            wait_for(description=description, text=text, seconds=8)
            return
        except AssertionError:
            if attempt == 2:
                raise


def tap(*, text: str | None = None, description: str | None = None, resource_id: str | None = None) -> None:
    root = wait_for(text=text, description=description, resource_id=resource_id)
    node = find(root, text=text, description=description, resource_id=resource_id)
    assert node is not None
    x, y = center(node)
    adb("shell", "input", "tap", str(x), str(y))


def enter_first_field(value: str) -> None:
    root = hierarchy()
    field = next((node for node in nodes(root) if node.get("class") == "android.widget.EditText"), None)
    assert field is not None, "Expected an editable field"
    x, y = center(field)
    adb("shell", "input", "tap", str(x), str(y))
    deadline = time.monotonic() + 10
    focused: ET.Element | None = None
    while time.monotonic() < deadline:
        current = hierarchy()
        focused = next(
            (
                node
                for node in nodes(current)
                if node.get("class") == "android.widget.EditText" and node.get("focused") == "true"
            ),
            None,
        )
        if focused is not None:
            break
        time.sleep(0.25)
    assert focused is not None, "Editable field did not receive focus"

    # API 36's input command supports key combinations. Explicitly clear the
    # focused editor and wait briefly for the IME connection before typing;
    # otherwise its startup can consume the first keystrokes on CI emulators.
    adb("shell", "input", "keycombination", "KEYCODE_CTRL_LEFT", "KEYCODE_A")
    adb("shell", "input", "keyevent", "KEYCODE_DEL")
    time.sleep(0.5)
    # The select-all chord can be dropped while the IME connects; delete
    # whatever text is left one character at a time.
    for _ in range(3):
        editor = next(
            (
                node
                for node in nodes(hierarchy())
                if node.get("class") == "android.widget.EditText" and node.get("focused") == "true"
            ),
            None,
        )
        remaining = len(editor.get("text", "")) if editor is not None else 0
        if remaining == 0:
            break
        adb("shell", "input", "keyevent", "KEYCODE_MOVE_END", *["KEYCODE_DEL"] * remaining)
        time.sleep(0.3)
    # adb input uses %s as its space escape. Arguments are passed without a
    # shell, so characters such as @ must remain literal.
    adb("shell", "input", "text", value.replace(" ", "%s"))

    observed = ""
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        current = hierarchy()
        editor = next(
            (
                node
                for node in nodes(current)
                if node.get("class") == "android.widget.EditText" and node.get("focused") == "true"
            ),
            None,
        )
        observed = editor.get("text", "") if editor is not None else ""
        if observed == value:
            break
        time.sleep(0.25)
    assert observed == value, f"Editable field value mismatch: expected {value!r}, observed {observed!r}"
    adb("shell", "input", "keyevent", "KEYCODE_BACK")


def capture(name: str, expected: str, seconds: int = 20) -> ET.Element:
    root = wait_for(contains=expected, seconds=seconds)
    OUTPUT.mkdir(parents=True, exist_ok=True)
    ET.ElementTree(root).write(OUTPUT / f"{name}.xml", encoding="unicode")
    with (OUTPUT / f"{name}.png").open("wb") as image:
        subprocess.run(["adb", "exec-out", "screencap", "-p"], stdout=image, check=True, timeout=30)
    return root


def reveal(text: str | None = None, *, anchor: str, up: bool = False, description: str | None = None) -> ET.Element:
    """Scroll the scrollable container around `anchor` (a tall dialog) until `text` (or the node
    named `description`) is on screen; `up` scrolls back toward the top."""
    root = hierarchy()
    marker = find(root, text=anchor)
    assert marker is not None, f"Missing {anchor!r}"
    container = next(node for node in nodes(root) if node.get("scrollable") == "true" and within(marker, node))
    left, top, right, bottom = bounds(container)
    x = str((left + right) // 2)
    for _ in range(4):
        if find(root, text=text, description=description) is not None:
            return root
        low, high = str(top + (bottom - top) * 3 // 4), str(top + (bottom - top) // 4)
        adb("shell", "input", "swipe", x, high if up else low, x, low if up else high, "400")
        root = hierarchy()
    raise AssertionError(f"{text or description!r} never scrolled into view")


def viewport(width_dp: int, height_dp: int) -> None:
    # DPR 2, matching the supplied Chromium references.
    adb("shell", "wm", "size", f"{width_dp * 2}x{height_dp * 2}")
    adb("shell", "wm", "density", "320")


def launch() -> None:
    adb("shell", "am", "force-stop", PACKAGE)
    adb("shell", "am", "start", "-W", "-n", ACTIVITY)


def preserve_failure_artifacts(error: BaseException) -> None:
    """Best-effort bounded evidence for failures before or between named captures."""
    OUTPUT.mkdir(parents=True, exist_ok=True)
    (OUTPUT / "final-failure.txt").write_text(
        "".join(traceback.format_exception(type(error), error, error.__traceback__)),
    )
    with (OUTPUT / "final-failure.png").open("wb") as image:
        subprocess.run(
            ["adb", "exec-out", "screencap", "-p"],
            stdout=image,
            stderr=subprocess.DEVNULL,
            timeout=30,
            check=False,
        )
    try:
        ET.ElementTree(hierarchy()).write(OUTPUT / "final-failure.xml", encoding="unicode")
    except Exception as hierarchy_error:
        with (OUTPUT / "final-failure-hierarchy.txt").open("a") as details:
            details.write(f"{type(hierarchy_error).__name__}: {hierarchy_error}\n")

    pid = subprocess.run(
        ["adb", "shell", "pidof", "-s", PACKAGE],
        capture_output=True,
        text=True,
        timeout=15,
        check=False,
    ).stdout.strip()
    if pid.isdigit():
        logcat = subprocess.run(
            ["adb", "logcat", "-d", "-t", "400", "--pid", pid],
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        (OUTPUT / "final-failure-logcat.txt").write_text(
            logcat.stdout[-256_000:] + ("\nSTDERR:\n" + logcat.stderr[-16_000:] if logcat.stderr else ""),
        )
    else:
        (OUTPUT / "final-failure-logcat.txt").write_text(
            "App process was not running; no app-scoped logcat available.\n"
        )


def main() -> None:
    if not APK.is_file():
        raise SystemExit(f"Missing fixture APK: {APK}. Run ./fixture-build.sh first.")
    urllib.request.urlopen("http://127.0.0.1:3001/health", timeout=5).close()
    # Stop a Caper left running by an earlier run first, or it syncs its draft back after the reset.
    adb("shell", "am", "force-stop", PACKAGE)
    fixture({"reset": True})
    adb("reverse", "tcp:3001", "tcp:3001")
    viewport(1440, 900)
    adb("install", "-r", str(APK))
    adb("shell", "pm", "clear", PACKAGE)
    launch()

    # The first launch after a fresh install also compiles and warms the app,
    # which can take well over 20 s on a loaded CI emulator.
    # Signed-out users now land at authentication. The retired public General
    # demo must not be reconstructed by the fixture; authenticate before
    # exercising the populated account-space coverage below.
    login = capture("caper-android-login", "Welcome to Caper", seconds=60)
    for required in ("Email address", "Email me a code"):
        assert find(login, text=required) is not None, f"Login is missing {required!r}"
    # The field is named by its visible label (web: <label for>), not only by its placeholder.
    assert named_field(login, "Email address"), "The email field is named"
    assert find(login, text="WELCOME TO CAPER") is None, "Login must not repeat the welcome heading"
    for retired in ("general", "Join", "TEST FIXTURE", "Message #"):
        assert find(login, contains=retired) is None, f"Signed-out screen exposes retired demo content: {retired!r}"
    assert find(login, description="Channel options") is None
    assert find(login, description="Create channel") is None

    fixture({"failure": {"path": "/api/auth/email/request", "method": "POST", "status": 503}})
    enter_first_field("fixture@example.test")
    tap(text="Email me a code")
    error = capture("caper-android-login-error", "temporarily unavailable")
    assert find(error, text="fixture@example.test") is not None
    tap(text="Email me a code")
    verification = wait_for(text="Check your email.")
    assert named_field(verification, "Sign-in code"), "The code field is named"
    assert find(verification, text="WELCOME TO CAPER") is None, "Verification must not repeat the welcome heading"
    enter_first_field("ABC234")
    tap(text="Continue")
    wait_for(description="Fixture Studio")

    # A failed saved-session restore shows web's "Caper didn’t load." page, not
    # sign-in or the retired Guest/General workspace. Only a 401 signs out: a
    # transient failure keeps the session, so Try again and the next launch
    # both restore the account.
    adb("shell", "am", "force-stop", PACKAGE)
    fixture(
        {
            "failure": {
                "path": "/api/account/me",
                "method": "GET",
                "status": 503,
                "error": "Session restoration temporarily unavailable.",
            }
        }
    )
    launch()
    restore_error = capture("caper-android-restore-error", "Caper didn’t load.")
    assert find(restore_error, text="Check your connection, then try again.") is not None
    assert find(restore_error, text="Log out") is not None
    for absent in ("Welcome to Caper", "Email address", "Guest", "Message #general", "TEST FIXTURE"):
        assert find(restore_error, contains=absent) is None, f"Restore failure shows {absent!r}"
    tap(text="Try again")
    wait_for(description="Fixture Studio")
    adb("shell", "am", "force-stop", PACKAGE)
    launch()
    wait_for(description="Fixture Studio")

    tap(description="Fixture Studio")
    wait_for(text="design")
    wait_for(contains="TEST FIXTURE")
    desktop = capture("caper-android-populated-desktop", "Fixture Studio")
    for required in ("Channels", "general", "design", "planning", "Maya"):
        assert find(desktop, contains=required) is not None, f"Populated shell is missing {required!r}"
    assert find(desktop, text="Members") is not None, "Wide chat opens with the members list visible"
    assert find(desktop, description="Hide member list") is not None
    tap(description="Hide member list")
    assert find(hierarchy(), text="Members") is None
    tap(description="Show member list")
    members_open = capture("caper-android-desktop-members", "Members")
    assert find(members_open, contains="Message #general") is not None, "Opening members must keep the conversation"
    tap(description="Hide member list")
    assert find(hierarchy(), text="Members") is None
    assert find(desktop, text="caper") is None, "The workspace must not have a web-style branding header"
    # Screen readers hear the open space and channel as the selected buttons (web: aria-current).
    # Compose reports "selected", outside tabs, as checked.
    rows = {name: button(desktop, name) for name in ("general", "planning")}
    assert all(row is not None for row in rows.values()), f"Channel rows are buttons: {rows}"
    assert rows["general"].get("checked") == "true", "The open channel is selected"
    assert rows["planning"].get("checked") == "false", "Other channels are not selected"
    tile = button(desktop, "Fixture Studio")
    assert tile is not None, "Space tiles are buttons"
    assert tile.get("checked") == "true", "The open space's tile is selected"
    for label in ("Create space", "Join with invite link"):
        assert button(desktop, label) is not None, f"{label} is a button"
    general = find(desktop, text="general")
    menu = find(desktop, description="general channel menu")
    assert general is not None and menu is not None, "General must expose its channel menu"
    assert abs(center(general)[1] - center(menu)[1]) <= 4, "Channel name and menu must share the top row"
    # Voice lives in the channel list: the fixture's #design occupants turn its row into a card
    # under the Channels heading: the channel and the call's duration on its first line, then who
    # is there and a Join pill. Nothing sits above the channels and nothing says "Live".
    # Joining never changes the chat being read.
    wait_for(description="Join voice in #design")
    live = wait_for(description="Join voice in #general")
    channels_heading = find(live, text="Channels")
    design_row = find(live, text="design")
    sub_row = find(live, description="Voice in #design, 2 people")
    room_names = find(live, text="TEST FIXTURE Maya and TEST FIXTURE Alex")
    room_timer = find(live, description="Call duration")
    room_join = find(live, description="Join voice in #design")
    assert channels_heading is not None and design_row is not None, "The sidebar lists #design under Channels"
    assert sub_row is not None, "#design's card says how many people are in voice"
    assert room_names is not None and room_join is not None, "#design's card names who is in voice and offers Join"
    assert room_timer is not None, "Another room's card shows its call duration"
    assert find(live, text="Live now") is None and find(live, text="Live") is None, "No Live label"
    assert center(channels_heading)[1] < center(design_row)[1] < center(sub_row)[1], (
        "#design's card sits under the Channels heading, its people under its name"
    )
    assert abs(center(room_timer)[1] - center(design_row)[1]) <= 4, "The call's duration shares #design's line"
    assert bounds(design_row)[2] <= bounds(room_timer)[0], "The call's duration follows the channel name"
    assert within(room_names, sub_row), "Names belong to #design's people line"
    assert abs(center(room_join)[1] - center(sub_row)[1]) <= 8, "Join shares #design's people line"
    assert bounds(room_names)[2] <= bounds(room_join)[0], "The people line reads names, then Join"
    # The card names people instead of a count or an expandable roster; quiet rows keep a
    # one-tap headphones join, always shown on touch.
    assert not any(
        re.search(r"\d+ in voice", node.get("text", "") + node.get("content-desc", "")) for node in nodes(live)
    ), "Live rows no longer count who is in voice"
    assert find(live, contains="Show who is in voice") is None, "Channel rows no longer expand a roster"
    assert sum(1 for node in nodes(live) if node.get("content-desc") == "Join voice in #design") == 1, (
        "A live card offers Join once, on its people line"
    )
    general_row = find(live, text="general")
    row_join = find(live, description="Join voice in #general")
    assert abs(center(row_join)[1] - center(general_row)[1]) <= 4, "The headphones join belongs to #general's row"
    left, top, right, bottom = bounds(row_join)
    # viewport() sets density 320: 44dp is 88 physical pixels.
    assert right - left >= 88 and bottom - top >= 88, "The row join must have a 44dp touch target"
    # The conversation header carries no voice (faces, Join, Switch, Leave); Pins and Members stay.
    pins = find(live, description="Pins")
    show_members = find(live, description="Show member list")
    assert pins is not None and show_members is not None, "The chat header must keep Pins and Members"
    assert center(pins)[0] < center(show_members)[0], "Members follows Pins"
    assert find(live, description="More channel options") is None, "Wide layouts keep Pins and Members as buttons"
    for retired in ("Join voice", "Switch here", "Leave voice"):
        assert find(live, description=retired) is None, f"The chat header must not offer {retired!r}"
    assert find(live, contains="are in voice") is None, "The chat header shows no voice faces"

    # Hide the list while reading a non-default channel: collapsing must not
    # silently select General, disconnect chat, or expose hidden row actions.
    tap(text="design")
    wait_for(contains="Message #design")
    tap(description="Channel options")
    options = capture("caper-android-channel-options", "Collapse channels")
    assert find(options, text="Create channel") is not None
    tap(text="Collapse channels")
    collapsed = capture("caper-android-channels-collapsed", "Expand channels")
    for hidden in ("general", "planning"):
        assert find(collapsed, text=hidden) is None
    assert find(collapsed, description="Join voice in #general") is None, "Collapsed rows take their joins with them"
    # Collapsing hides quiet rows only: #design's card stays listed, with its menu.
    assert find(collapsed, text="TEST FIXTURE Maya and TEST FIXTURE Alex") is not None, (
        "Collapsing Channels must keep live rooms"
    )
    assert find(collapsed, description="design channel menu") is not None, "A live room keeps its row's menu"
    assert find(collapsed, description="Join voice in #design") is not None
    assert find(collapsed, contains="Message #design") is not None
    assert find(collapsed, text="Create channel") is None, "The action must close its menu"
    tap(description="Channel options")
    tap(text="Expand channels")
    wait_for(text="planning")
    tap(description="Collapse channels")
    wait_for(description="Expand channels")
    tap(description="Expand channels")
    wait_for(text="general")
    tap(text="general")
    wait_for(contains="Message #general")

    tap(description="Create space")
    create_space = capture("caper-android-create-space", "Space name")
    assert find(create_space, contains="A space keeps") is None
    tap(text="Create space")
    wait_for(text="Enter a space name.")  # Web validates on submit and says why.
    tap(description="Close Create a space")
    tap(description="Create channel")
    create_channel = capture("caper-android-create-channel", "Channel name")
    assert find(create_channel, contains="Add a conversation") is None
    assert find(create_channel, text="Anyone in Fixture Studio can view or join this channel.") is not None
    tap(description="Close Create a channel")
    tap(description="Channel options")
    tap(text="Create channel")
    wait_for(text="Channel name")
    tap(description="Close Create a channel")
    assert find(hierarchy(), text="Collapse channels") is None, "Opening a dialog must close the menu"

    # Inspect prejoin audio controls without starting capture or playback.
    # The gear opens one Settings screen: its sections in order, then Log out.
    tap(description="User Settings")
    # The Account card (Edit profile, Typing status) leads; the rows below it scroll into view.
    settings = capture("caper-android-settings", "Voice & audio")
    for section in ("Account", "Edit profile", "Typing status", "Appearance", "Notifications", "Voice & audio"):
        assert find(settings, text=section) is not None, f"Missing Settings section: {section}"
    assert find(settings, text="Retry") is None, "Typing status loads without an error"
    lower = reveal("Log out", anchor="Appearance")
    for section in ("Privacy & blocked accounts", "About", "Log out"):
        assert find(lower, text=section) is not None, f"Missing Settings section: {section}"
    reveal("Notifications", anchor="Log out", up=True)
    tap(text="Notifications")
    notifications = capture("caper-android-settings-notifications", "Do Not Disturb")
    dnd = toggle(notifications, "Do Not Disturb")
    assert dnd is not None and dnd.get("checked") == "false", "Do Not Disturb is a switch that starts off"
    assert find(notifications, text="Until tomorrow morning") is not None, "Missing Do Not Disturb preset"
    voice_started = find(notifications, description="When a voice call starts in a space")
    assert voice_started is not None and voice_started.get("class") == "android.widget.CheckBox", "Checkbox is named"
    # Back from a page returns to Settings.
    adb("shell", "input", "keyevent", "KEYCODE_BACK")
    wait_for(text="Voice & audio")
    tap(text="Voice & audio")
    # Voice & audio is one page: device pickers, volumes and the microphone test, without a separate dialog.
    audio = capture("caper-android-audio-prejoin", "Only you can hear audio tests.")
    for label in ("Input volume", "Output volume"):
        assert find(audio, description=label) is not None, f"Missing labeled volume: {label}"
    assert find(audio, text="Sound check") is not None, "Missing audio test copy: Sound check"
    for removed in (
        "DPDFNet",
        "RNNoise",
        "voice EQ",
        "Android system settings",
        "communication routes",
        "Join voice",
        "Signed in as",
        "Mic Test",
    ):
        assert find(audio, contains=removed) is None, f"Unexpected explanatory copy: {removed}"
    # Compact pickers (#725): the current device beside each volume, never an expanded route list.
    for label in ("Microphone", "Audio output", "Uses the same device as audio output."):
        assert find(audio, text=label) is not None, f"Missing compact device picker copy: {label}"
    assert find(audio, text="Connection details") is None, "Connection details are only offered while connected"
    output = find(audio, description="Output volume")
    left, top, right, bottom = map(int, re.findall(r"\d+", output.attrib["bounds"]))
    # Compose's accessibility bounds include padding outside the touch track, and
    # one `input swipe` on a stalled emulator can stop sampling motion events short
    # of 0% (leaving e.g. 4%). Send separate motion events past the minimum with drag_until.
    drag_until(
        (left + right) // 2,
        max(0, left - (right - left) // 4),
        (top + bottom) // 2,
        text="0%",
    )
    # Test microphone and Test speakers sit side-by-side below the waveform.
    lower = reveal("Test microphone", anchor="Only you can hear audio tests.")
    assert find(lower, text="Test speakers") is not None, "Missing audio test copy: Test speakers"
    assert find(lower, description="Microphone level inactive") is not None, "Missing the microphone level meter"
    # Voice enhancement ends the page, below the microphone test and playback mode.
    enhancement = reveal(description="Voice processing", anchor="Test microphone")
    assert find(enhancement, text="Voice enhancement") is not None, "Missing audio test copy: Voice enhancement"
    assert find(enhancement, text="25%") is not None, "Voice enhancement starts at 25%"
    # Leaving and reopening Voice & audio keeps the saved output volume.
    tap(description="Back to Settings")
    tap(text="Voice & audio")
    capture("caper-android-audio-prejoin-zero-output", "0%")
    reveal("Test microphone", anchor="Only you can hear audio tests.")
    tap(description="Back to Settings")
    tap(description="Close Settings")

    # The account bar's profile button opens a status menu that ends with Edit profile.
    tap(description="Status and profile for Fixture Owner")
    tap(text="Edit profile…")
    enter_first_field("ab")
    invalid = hierarchy()
    # Compose exposes the label separately; disabled belongs to its action node.
    parents = {child: parent for parent in invalid.iter() for child in parent}
    submit = find(invalid, text="Save profile")
    while submit is not None and submit.get("clickable") != "true":
        submit = parents.get(submit)
    assert submit is not None and submit.get("enabled") == "false"
    # Save stays disabled until the draft differs from the saved profile.
    enter_first_field("fixture_owner_smoke")
    fixture(
        {
            "failure": {
                "path": "/api/account/profile",
                "method": "POST",
                "status": 503,
                "error": "TEST FIXTURE: profile save temporarily unavailable.",
            }
        }
    )
    tap(text="Save profile")
    profile_error = capture("caper-android-profile-error", "Your profile could not be saved. Please try again.")
    assert find(profile_error, text="fixture_owner_smoke") is not None, "Rejected save must retain the edit"
    assert find(profile_error, text="Save profile") is not None, "Rejected save must keep the form open"
    assert sum(1 for node in nodes(profile_error) if node.get("text") == "Edit profile") == 1
    tap(text="Save profile")
    wait_for(description="planning channel menu")

    tap(description="planning channel menu")
    channel_menu = capture("caper-android-per-channel-menu", "Channel settings")
    assert find(channel_menu, text="Channel settings") is not None
    assert find(channel_menu, contains="invite") is None
    tap(text="Channel settings")
    overview = capture("caper-android-channel-settings", "Private channel")
    for required in (
        "Private channel",
        "Only you and the people you add can view or join.",
        "Members",
        "Exact username",
        "Pending invitations",
        "Permissions",
    ):
        assert find(overview, contains=required) is not None, f"Channel overview is missing {required!r}"
    assert find(overview, text="Invite") is not None
    # The row is one switch stop, not a clickable row beside an unnamed switch.
    privacy = toggle(overview, "Private channel")
    assert privacy is not None and privacy.get("checked") == "true", "Private channel is a checked switch"
    assert privacy.get("clickable") == "true", "The switch is the named row"
    assert all(
        any(part.get("text") or part.get("content-desc") for part in (node, *node))
        for node in nodes(overview)
        if node.get("checkable") == "true"
    ), "No unnamed switch beside the row"
    for removed in ("Private channel access", "Existing username", "Grant"):
        assert find(overview, contains=removed) is None, f"Unexpected member-management copy: {removed}"
    # Delete channel closes the page, below the channel permissions.
    reveal("Delete channel", anchor="Private channel")
    tap(description="Close Channel settings")

    viewport(390, 844)
    launch()
    wait_for(text="Fixture Owner")
    narrow = capture("caper-android-narrow", "Back to Browse")
    assert find(narrow, text="caper") is None
    assert find(narrow, contains="Message #general") is not None
    back = find(narrow, description="Back to Browse")
    # Phones: the channel name opens the channel's menu, as in Slack.
    channel = find(narrow, description="#general options")
    assert back is not None and channel is not None, "Narrow navigation shows a back arrow and the channel name"
    assert center(back)[0] < center(channel)[0], "The back arrow must precede the channel name, as on the web"
    left, top, right, bottom = map(int, re.findall(r"\d+", channel.attrib["bounds"]))
    assert bottom - top >= 96, "The channel title must have a 48dp touch target"
    # An empty composer has nothing to send: Send is gone, not just disabled, so the field widens.
    assert find(narrow, description="Send") is None, "Empty composer must not send"
    # Phones fold Pins and Members into the title's menu; there is no separate More button.
    assert find(narrow, description="Pins") is None, "Phone header has no separate Pins button"
    assert find(narrow, description="Show member list") is None, "Phone header has no separate Members button"
    assert find(narrow, description="More channel options") is None, "The channel name is the phone menu trigger"
    # Below the header, phones show only the conversation; the account bar stays in Browse.
    for browse_only in ("User Settings", "Mute microphone", "Deafen audio"):
        assert find(narrow, description=browse_only) is None, f"{browse_only!r} belongs in Browse on phones"
    # Nobody is in #general's voice and you are not in a call: no strip under the header, no header voice.
    assert find(narrow, contains="talking") is None, "No voice strip while nobody is in voice here"
    assert find(narrow, contains="Join voice") is None, "The phone header carries no voice action"
    tap(description="#general options")
    menu = wait_for(text="Members")
    assert find(menu, text="Pins") is not None, "The title menu opens Pins"
    tap(text="Pins")
    wait_for(text="Close")
    tap(text="Close")
    wait_for(description="#general options")
    # Navigation starts inside the content, not at a screen edge. Drags travel past half the
    # width, so they commit without depending on fling speed.
    width, middle = 780, "844"
    adb("shell", "input", "swipe", str(width // 2), middle, str(width // 2), "600", "150")
    assert find(hierarchy(), description="Back to Browse") is not None, "Vertical scrolling stays in chat"
    time.sleep(1)  # Let the list's overscroll settle before the next touch.
    drag_until(width // 4, width - 10, int(middle), description="Close navigation")
    # The Channels/DMs divider is a vertical resize handle at mid-height that drawer swipes
    # deliberately ignore (#726), so close the drawer from just below it.
    divider = find(hierarchy(), description="Channels and direct messages divider")
    close_y = bounds(divider)[3] + 120 if divider is not None else int(middle)
    drag_until(width * 3 // 4, 10, close_y, description="Back to Browse")
    tap(description="#general options")
    tap(text="Members")
    wait_for(description="Close member list")
    members_open = capture("caper-android-narrow-members", "Members")
    title = find(members_open, description="#general options")
    close_members = find(members_open, description="Close member list")
    assert title is not None and close_members is not None
    assert center(title)[1] < center(close_members)[1], "Member overlay must leave the header exposed"

    def members_closed(message: str) -> None:
        deadline = time.monotonic() + 10
        while find(hierarchy(), text="Members") is not None:
            assert time.monotonic() < deadline, message
            time.sleep(0.5)

    tap(description="#general options")
    tap(text="Hide members")
    members_closed("Hide members must close the member overlay")
    # Like Browse, the member list follows a finger: left on the timeline opens it, right on the panel closes it.
    # The 390x844 viewport at DPR 2; mid-height is in the timeline and on the panel.
    drag_until(width // 2, 10, int(middle), text="Members")
    assert find(hierarchy(), description="Back to Browse") is not None, "A left swipe opens Members, not Browse"
    # The panel spans 103-383dp. Swipe past half its travel (280dp plus a 32dp margin): a shorter
    # swipe closes it only as a fling, which a busy emulator can report too slowly.
    drag(width * 2 // 5, width - 10, int(middle))
    members_closed("A right swipe on the member panel must close it")
    drag_until(width // 2, 10, int(middle), text="Members")
    drag(40, width - 10, int(middle))
    members_closed("A right swipe on the backdrop must close Members without opening Browse")
    assert find(hierarchy(), description="Back to Browse") is not None
    tap(description="Back to Browse")
    tap(description="Fixture Studio")
    wait_for(text="Fixture Studio")
    browse = capture("caper-android-browse", "Fixture Studio")
    assert find(browse, contains="Channels") is not None
    tap(description="Collapse channels")
    wait_for(description="Expand channels")
    tap(description="Close navigation")
    wait_for(contains="Message #general")
    tap(description="Back to Browse")
    collapsed_browse = capture("caper-android-browse-collapsed", "Expand channels")
    assert find(collapsed_browse, text="planning") is None, "Browse must retain the collapsed state"
    tap(description="Channel options")
    capture("caper-android-channel-options-narrow", "Expand channels")
    adb("shell", "input", "keyevent", "KEYCODE_BACK")
    assert find(hierarchy(), text="Expand channels") is None, "Back must dismiss the options menu"
    tap(description="Expand channels")
    wait_for(text="planning")
    tap(description="User Settings")
    tap(text="Voice & audio")
    audio_narrow = capture("caper-android-audio-prejoin-narrow", "Only you can hear audio tests.")
    assert find(audio_narrow, description="Input volume") is not None
    # Back from a page returns to Settings, and from Settings to the app.
    adb("shell", "input", "keyevent", "KEYCODE_BACK")
    wait_for(description="Close Settings")
    adb("shell", "input", "keyevent", "KEYCODE_BACK")

    # Spectator snapshots are fixture-only; the media join endpoint remains 503.
    # Read #general while #design has occupants, without granting microphone access.
    fixture(
        {
            "media": {
                "channelId": "chan00000002",
                "participants": [
                    {"id": f"spectator00{index}", "name": f"Fixture Voice {index}", "muted": False, "deafened": False}
                    for index in range(1, 5)
                ],
            }
        }
    )
    wait_for(description="Close navigation")  # Audio preferences closed back into Browse.
    names = "Fixture Voice 1, Fixture Voice 2 and 2 more"
    wait_for(text=names)
    # Join reads "Checking voice availability…" until the channel's media status answers.
    live_browse = capture("caper-android-voice-live-now", "Join voice in #design")
    room_names = find(live_browse, text=names)
    assert room_names is not None, "The voice card names who is in voice"
    # In Browse, #design's row becomes a card (the channel and its timer, then who is there and a
    # Join pill) under the Channels heading, with no "Live" label.
    assert find(live_browse, text="Live now") is None
    channels_heading = find(live_browse, text="Channels")
    design_row = find(live_browse, text="design")
    sub_row = find(live_browse, description="Voice in #design, 4 people")
    assert channels_heading is not None and design_row is not None
    assert sub_row is not None, "#design's card says how many people are in voice"
    assert center(channels_heading)[1] < center(design_row)[1] < center(sub_row)[1], (
        "#design's people line sits under its name"
    )
    browse_timer = find(live_browse, description="Call duration")
    assert browse_timer is not None and abs(center(browse_timer)[1] - center(design_row)[1]) <= 4, (
        "Everyone sees the call's duration on #design's line"
    )
    pill_join = find(live_browse, description="Join voice in #design")
    assert pill_join is not None and within(room_names, sub_row), "The people line names who is there"
    assert abs(center(pill_join)[1] - center(sub_row)[1]) <= 8 and bounds(room_names)[2] <= bounds(pill_join)[0], (
        "A live room offers Join on its people line, after the names"
    )
    left, top, right, bottom = bounds(pill_join)
    assert bottom - top >= 60, "The card's Join pill must be at least 30dp tall"
    assert not any(
        re.search(r"\d+ in voice", node.get("text", "") + node.get("content-desc", "")) for node in nodes(live_browse)
    ), "Browse rows no longer count who is in voice"
    # Rows no longer carry a roster; the card names occupants in one line.
    assert find(live_browse, text="Fixture Voice 1") is None, "Channel rows must not list who is in voice"
    assert find(live_browse, contains="Show who is in voice") is None
    assert find(live_browse, description="Audio controls for Fixture Voice 1") is None, (
        "Spectators must not get local audio controls"
    )
    assert find(live_browse, text="User volume") is None
    # Touch keeps a quiet row's headphones join in view; the live card offers Join once.
    general_join = find(live_browse, description="Join voice in #general")
    assert general_join is not None, "Quiet rows keep a headphones join on phones"
    left, top, right, bottom = bounds(general_join)
    assert right - left >= 88 and bottom - top >= 88, "The row join must have a 44dp touch target"
    assert sum(1 for node in nodes(live_browse) if node.get("content-desc") == "Join voice in #design") == 1
    assert find(live_browse, contains="Message #general") is None  # conversation is behind narrow navigation
    # A tap anywhere on the card but Join opens its chat (here, the names). Phones then show who is
    # talking, with Join, in a strip under the header; the title's subtitle still counts who is in voice.
    tap(text=names)
    wait_for(contains="Message #design")
    wait_for(text="4 talking")
    occupied = capture("caper-android-voice-strip-occupied", "Join voice in #design")
    title = find(occupied, description="#design options")
    subtitle = find(occupied, contains="4 in voice")
    # The subtitle is its own node inside the title's bounds, not the title's text.
    assert title is not None and subtitle is not None and within(subtitle, title), (
        "The phone title's subtitle counts who is in voice"
    )
    strip = find(occupied, text="4 talking")
    strip_join = find(occupied, description="Join voice in #design")
    assert strip is not None and strip_join is not None, "Phones show who is talking here, with Join"
    assert center(title)[1] < center(strip)[1], "The voice strip sits under the chat header"
    assert abs(center(strip)[1] - center(strip_join)[1]) <= 8, "Join belongs to the strip"
    left, top, right, bottom = bounds(strip_join)
    assert bottom - top >= 80, "The strip's Join must be at least 40dp tall"
    for retired in ("Leave voice", "Mute microphone", "Deafen audio"):
        assert find(occupied, description=retired) is None, f"{retired!r} must not show outside a call"
    tap(description="Back to Browse")
    tap(text="general")
    wait_for(contains="Message #general")
    assert find(hierarchy(), contains="talking") is None, "Quiet channels have no voice strip"
    tap(description="Back to Browse")
    wait_for(text=names)
    fixture({"mediaAccessDenied": {"channelId": "chan00000002"}})
    try:
        gone = hierarchy()
        for _ in range(25):
            gone = hierarchy()
            if find(gone, contains="Fixture Voice 1") is None:
                break
            time.sleep(0.2)
        assert find(gone, contains="Fixture Voice 1") is None, "Revoked spectators remained visible"
        assert find(gone, text=names) is None and find(gone, contains="Voice in #design") is None, (
            "#design's card goes away once no one is in voice"
        )
    finally:
        fixture({"mediaAccessDenied": {"channelId": "chan00000002", "denied": False}})
    tap(description="Close navigation")
    assert find(hierarchy(), contains="Message #general") is not None, "Spectator updates changed selected chat"
    tap(description="Back to Browse")

    # Run after parity captures so the stable seeded reference conversation is
    # unchanged. This crosses the real Compose input -> HTTP send -> gateway UI
    # path and independently checks fixture persistence.
    tap(text="general")
    wait_for(contains="Message #general")
    sent_text = "Android fixture send check"
    enter_first_field(sent_text)
    ready = capture("caper-android-send-ready", sent_text)
    send = find(ready, description="Send")
    assert send is not None and send.get("enabled") == "true", "Draft must enable the send button"
    # The composer is one pill holding attach, the text, emoji and Send; Send is its own button at
    # the trailing end, right of the typed text and the emoji button.
    composer = next(node for node in nodes(ready) if node.get("class") == "android.widget.EditText")
    text_area = next(
        node for node in nodes(ready) if node.get("class") == "android.widget.ScrollView" and within(node, composer)
    )
    emoji = find(ready, description="Emojis, GIFs and stickers")
    assert emoji is not None and within(send, composer), "Send sits inside the composer"
    assert bounds(text_area)[2] <= bounds(emoji)[0] and bounds(emoji)[2] <= bounds(send)[0], (
        "Send must be a separate button to the right of the text and emoji"
    )
    assert bounds(composer)[2] - bounds(send)[2] <= 8, "Send ends the composer"
    tap(description="Send")
    # Reaction controls make the seeded conversation taller than the narrow
    # viewport. Scroll the timeline instead of assuming every row fits on screen.
    after_send = hierarchy()
    if find(after_send, text=sent_text) is None:
        timeline = next(node for node in nodes(after_send) if node.get("scrollable") == "true")
        left, top, right, bottom = map(int, re.findall(r"\d+", timeline.attrib["bounds"]))
        x = str((left + right) // 2)
        adb("shell", "input", "swipe", x, str(top + (bottom - top) * 3 // 4), x, str(top + (bottom - top) // 4), "400")
    delivered = wait_for(text=sent_text)
    assert sum(1 for node in nodes(delivered) if node.get("text") == sent_text) == 1, (
        "Sent message rendered more than once"
    )
    composer = next((node for node in nodes(delivered) if node.get("class") == "android.widget.EditText"), None)
    assert composer is not None and composer.get("text", "") == "", "Composer did not clear after confirmed send"

    history_request = urllib.request.Request(
        "http://127.0.0.1:3001/api/chat/channels/chan00000001/messages",
        headers={"Authorization": "Bearer fixture-owner-token"},
    )
    with urllib.request.urlopen(history_request, timeout=5) as response:
        history = json.load(response)
    matching = [message for message in history["messages"] if message["content"]["text"] == sent_text]
    assert len(matching) == 1, "Fixture history did not contain exactly one sent message"
    assert matching[0]["author"] == {"id": "owner0000001", "name": "Fixture Owner", "isGuest": False, "avatarId": 0}
    assert matching[0]["channelId"] == "chan00000001" and matching[0]["content"]["version"] == 1

    # Exercise the actual default voice entry and Android permission controller.
    # Only notifications are pre-granted; microphone denial and approval happen
    # through the system UI. The loopback fixture rejects join, never fakes audio.
    # Phones join from a quiet row's headphones in Browse; the header carries no voice.
    join = "Join voice in #general"
    conversation = hierarchy()
    assert find(conversation, contains="Join voice") is None, "The phone header carries no voice action"
    assert find(conversation, contains="talking") is None, "No voice strip while nobody is in voice here"
    assert find(conversation, description="Mute microphone") is None, "Phones show Mute in the strip only during a call"
    tap(description="Back to Browse")
    voice_ready = capture("caper-android-voice-ready", join)
    action = find(voice_ready, description=join)
    left, top, right, bottom = bounds(action)
    # viewport() sets density 320: 44dp is 88 physical pixels.
    assert right - left >= 88 and bottom - top >= 88, "The row join must have a 44dp touch target"
    general_row = find(voice_ready, text="general")
    assert general_row is not None and abs(center(general_row)[1] - center(action)[1]) <= 4, (
        "The headphones join belongs to #general's row"
    )
    # Live rooms expose a count; joined calls expose Leave (join shortcuts match neither).
    live = re.compile(r"\d+ in voice|Leave voice")
    assert not any(live.search(node.get("text", "") + node.get("content-desc", "")) for node in nodes(voice_ready)), (
        "No room is live: no voice cards or counts"
    )
    # Phones keep mute and deafen in the call card, not the account bar (#730).
    for shortcut in ("Mute microphone", "Deafen audio"):
        assert find(voice_ready, description=shortcut) is None, f"{shortcut!r} is not an account-bar shortcut on phones"
    adb("shell", "pm", "grant", PACKAGE, "android.permission.POST_NOTIFICATIONS")
    tap(description=join)
    deny = "com.android.permissioncontroller:id/permission_deny_button"
    wait_for(resource_id=deny)
    capture("caper-android-voice-permission", "Caper")
    tap(resource_id=deny)
    denied = capture("caper-android-voice-permission-denied", "Microphone permission is required")
    assert find(denied, description=join) is not None and find(denied, description="Leave voice") is None
    # Joining leaves Browse open; it never changes what you were reading.
    assert find(denied, description="Close navigation") is not None, "Joining must not close Browse"
    tap(description=join)
    tap(resource_id="com.android.permissioncontroller:id/permission_allow_foreground_only_button")
    failed = capture("caper-android-voice-fixture-error", "TEST FIXTURE: no real media engine or SFU is connected.")
    assert find(failed, description=join) is not None and find(failed, description="Leave voice") is None
    assert find(failed, contains="Microphone permission is required") is None
    assert find(failed, description="Disconnect") is None, "A failed join leaves no call dock"
    # Browse keeps voice errors in the sidebar panel above the account bar, with a dismiss.
    assert find(failed, description="Dismiss voice error") is not None, "Browse can dismiss the voice error"
    # Phones also show the error in the conversation, above the composer, with its own dismiss.
    tap(description="Close navigation")
    inline = capture("caper-android-voice-fixture-error-inline", "Message #general")
    inline_error = find(inline, contains="TEST FIXTURE: no real media engine or SFU is connected.")
    composer = next((node for node in nodes(inline) if node.get("class") == "android.widget.EditText"), None)
    assert inline_error is not None and composer is not None, "The voice error must follow into the conversation"
    assert center(inline_error)[1] < center(composer)[1], "The voice error sits above the composer"
    assert find(inline, contains="talking") is None, "A failed join leaves no voice strip"
    assert find(inline, description="Dismiss voice error") is not None, "Phones can dismiss the voice error in place"
    tap(description="Dismiss voice error")
    assert find(hierarchy(), contains="TEST FIXTURE: no real media engine or SFU is connected.") is None
    tap(description="Back to Browse")
    wait_for(description=join)
    tap(description=join)
    retried = capture("caper-android-voice-fixture-retry", "TEST FIXTURE: no real media engine or SFU is connected.")
    assert find(retried, description=join) is not None, "A failed same-channel call must remain retryable"
    tap(description="Dismiss voice error")
    assert find(hierarchy(), contains="TEST FIXTURE: no real media engine or SFU is connected.") is None
    tap(description="Close navigation")
    wait_for(contains="Message #general")
    print(f"PASS: fixture parity captures and interactions written to {OUTPUT}")


if __name__ == "__main__":
    try:
        main()
    except BaseException as error:
        try:
            preserve_failure_artifacts(error)
        except Exception as artifact_error:
            print(f"WARNING: could not preserve all failure artifacts: {artifact_error}")
        raise
