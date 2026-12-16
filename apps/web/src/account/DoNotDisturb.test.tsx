// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, test, vi } from "vitest";
import { DoNotDisturbSettings, StatusMenu } from "./DoNotDisturb";
import * as notifications from "../spaces/notifications.ts";

afterEach(() => {
  vi.restoreAllMocks();
  document.body.innerHTML = "";
});

function stubDnd(pausedUntil: "forever" | string | null, presence: "online" | "idle" | "invisible" = "online") {
  vi.spyOn(notifications, "useNotificationSettings").mockReturnValue({
    loaded: true,
    level: "all",
    mobile: "whenInactive",
    voiceStarted: true,
    pausedUntil,
    presence,
    overrides: new Map(),
  });
}

test("DoNotDisturbSettings shows toggle and timed presets while off, and only the toggle while on", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const save = vi.spyOn(notifications, "setPausedUntil").mockResolvedValue();
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);

  try {
    stubDnd(null);
    await act(async () => {
      root.render(<DoNotDisturbSettings />);
    });

    const toggle = host.querySelector<HTMLButtonElement>('button[role="switch"]');
    expect(toggle?.getAttribute("aria-checked")).toBe("false");
    const offLabels = [...host.querySelectorAll<HTMLButtonElement>(".dnd-presets button")].map((b) => b.textContent);
    expect(offLabels).toEqual(["30 minutes", "1 hour", "8 hours", "Until tomorrow morning"]);
    expect(offLabels).not.toContain("Until I turn it off");

    await act(async () => {
      toggle?.click();
    });
    expect(save).toHaveBeenCalledWith("forever");

    stubDnd("forever");
    await act(async () => {
      root.render(<DoNotDisturbSettings />);
    });

    const onToggle = host.querySelector<HTMLButtonElement>('button[role="switch"]');
    expect(onToggle?.getAttribute("aria-checked")).toBe("true");
    expect(host.querySelectorAll(".dnd-presets button")).toHaveLength(0);
    expect(host.textContent).toContain("Until you turn it off");
    // The switch is the only control while on.
    expect([...host.querySelectorAll("button")]).toEqual([onToggle]);

    await act(async () => {
      onToggle?.click();
    });
    expect(save).toHaveBeenLastCalledWith(null);
  } finally {
    await act(async () => {
      root.unmount();
    });
    host.remove();
  }
});

test("StatusMenu offers one status at a time, folds Do Not Disturb's durations, and marks the current one", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const save = vi.spyOn(notifications, "setStatus").mockResolvedValue();
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  const options = () => [...host.querySelectorAll<HTMLButtonElement>(".status-menu-option")];
  const current = () =>
    options()
      .filter((b) => b.getAttribute("aria-current") === "true")
      .map((b) => b.textContent);

  try {
    stubDnd(null);
    const done = vi.fn();
    await act(async () => {
      root.render(<StatusMenu onDone={done} />);
    });
    expect(options().map((b) => b.textContent)).toEqual([
      "Online",
      "Idle",
      "InvisibleAppear offline",
      "Do Not DisturbPause notifications",
    ]);
    // Pausing notifications sits apart, below the statuses.
    expect(options()[2]?.nextElementSibling?.className).toBe("status-menu-divider");
    expect(current()).toEqual(["Online"]);
    await act(async () => {
      options()[2]?.click();
    });
    expect(save).toHaveBeenLastCalledWith("invisible", null);
    expect(done).toHaveBeenCalled();

    // Do Not Disturb asks how long first, and shows as Online underneath.
    await act(async () => {
      options()[3]?.click();
    });
    const durations = [...host.querySelectorAll<HTMLButtonElement>(".status-menu-choices button")];
    expect(durations.map((b) => b.textContent)).toEqual([
      "30 minutes",
      "1 hour",
      "8 hours",
      "Until tomorrow morning",
      "Until I turn it off",
    ]);
    await act(async () => {
      durations[4]?.click();
    });
    expect(save).toHaveBeenLastCalledWith("online", "forever");

    stubDnd("forever");
    await act(async () => {
      root.render(<StatusMenu onDone={done} />);
    });
    expect(current()).toEqual(["Do Not DisturbUntil you turn it off"]);

    // Invisible wins over a pause set in Settings: everyone else sees you offline.
    stubDnd("forever", "invisible");
    await act(async () => {
      root.render(<StatusMenu onDone={done} />);
    });
    expect(current()).toEqual(["InvisibleAppear offline"]);
    await act(async () => {
      options()[0]?.click();
    });
    expect(save).toHaveBeenLastCalledWith("online", null);
  } finally {
    await act(async () => {
      root.unmount();
    });
    host.remove();
  }
});
