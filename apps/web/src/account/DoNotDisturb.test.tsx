// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, test, vi } from "vitest";
import { DoNotDisturbMenu, DoNotDisturbSettings } from "./DoNotDisturb";
import * as notifications from "../spaces/notifications.ts";

afterEach(() => {
  vi.restoreAllMocks();
  document.body.innerHTML = "";
});

function stubDnd(pausedUntil: "forever" | string | null) {
  vi.spyOn(notifications, "useNotificationSettings").mockReturnValue({
    loaded: true,
    level: "all",
    mobile: "whenInactive",
    voiceStarted: true,
    pausedUntil,
    overrides: new Map(),
  });
}

test("DoNotDisturbSettings shows toggle and timed presets while off, and hides all presets while on", async () => {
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
    expect(host.querySelector(".dnd-turn-off")).toBeNull();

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
    const turnOff = host.querySelector<HTMLButtonElement>(".dnd-turn-off");
    expect(turnOff?.textContent).toBe("Turn off");

    await act(async () => {
      turnOff?.click();
    });
    expect(save).toHaveBeenLastCalledWith(null);
  } finally {
    await act(async () => {
      root.unmount();
    });
    host.remove();
  }
});

test("DoNotDisturbMenu folds presets under Pause notifications while off and shows only Turn off Do Not Disturb while on", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.spyOn(notifications, "setPausedUntil").mockResolvedValue();
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);

  try {
    stubDnd(null);
    await act(async () => {
      root.render(<DoNotDisturbMenu onDone={() => {}} />);
    });
    expect([...host.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["Pause notifications"]);
    await act(async () => {
      host.querySelector<HTMLButtonElement>(".dnd-menu-pause")?.click();
    });
    expect([...host.querySelectorAll(".dnd-menu-choices button")].map((b) => b.textContent)).toEqual([
      "30 minutes",
      "1 hour",
      "8 hours",
      "Until tomorrow morning",
      "Until I turn it off",
    ]);

    stubDnd("forever");
    await act(async () => {
      root.render(<DoNotDisturbMenu onDone={() => {}} />);
    });
    expect([...host.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["Turn off Do Not Disturb"]);
  } finally {
    await act(async () => {
      root.unmount();
    });
    host.remove();
  }
});
