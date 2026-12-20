// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, test } from "vitest";
import { getPreferredSpeed, setPreferredSpeed, VoicePlayer } from "./VoiceMessage.tsx";

afterEach(() => {
  setPreferredSpeed(1);
});

test("clicking the voice speed pill opens a selector menu and chooses a speed directly across players", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);

  const noteA = { url: "https://cdn.test/a.m4a", durationMs: 7_000, waveform: "AQIDBA==" };
  const noteB = { url: "https://cdn.test/b.m4a", durationMs: 4_000, waveform: "BAUGBw==" };

  try {
    await act(async () => {
      root.render(
        <div>
          <VoicePlayer attachment={noteA} />
          <VoicePlayer attachment={noteB} />
        </div>,
      );
    });

    const triggers = [...container.querySelectorAll<HTMLButtonElement>(".chat-voice-speed")];
    expect(triggers).toHaveLength(2);
    expect(triggers[0].textContent).toBe("1×");
    expect(triggers[0].getAttribute("aria-haspopup")).toBe("menu");
    expect(triggers[0].getAttribute("aria-expanded")).toBe("false");
    expect(document.querySelector('[role="menu"]')).toBeNull();

    // Clicking opens the selector menu without changing the speed on click.
    await act(async () => {
      triggers[0].click();
    });

    expect(getPreferredSpeed()).toBe(1);
    expect(triggers[0].textContent).toBe("1×");
    expect(triggers[0].getAttribute("aria-expanded")).toBe("true");

    const options = [...document.querySelectorAll<HTMLButtonElement>('.chat-voice-speed-menu [role="menuitemradio"]')];
    expect(options.map((item) => item.textContent?.trim())).toEqual(["0.5×", "0.75×", "1×", "1.5×", "2×"]);
    expect(options.map((item) => item.getAttribute("aria-checked"))).toEqual([
      "false",
      "false",
      "true",
      "false",
      "false",
    ]);

    // Picking 2× updates every voice player and closes the menu.
    await act(async () => {
      options[4].click();
    });

    expect(getPreferredSpeed()).toBe(2);
    expect(triggers.map((btn) => btn.textContent)).toEqual(["2×", "2×"]);
    expect(triggers[0].getAttribute("aria-expanded")).toBe("false");
    expect(document.querySelector('[role="menu"]')).toBeNull();
  } finally {
    await act(async () => {
      root.unmount();
    });
    container.remove();
  }
});
