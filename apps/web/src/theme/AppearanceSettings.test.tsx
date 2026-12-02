// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, test, vi } from "vitest";
import AppearanceSettings from "./AppearanceSettings";
import { DATE_FORMATS, localeDateOrder, localeTimeFormat, TIME_FORMATS } from "../chat/dates.ts";
import { OBSIDIAN_THEME, PAPER_THEME, THEME_STORAGE_KEY, loadSavedTheme } from "./themes";

afterEach(() => {
  localStorage.clear();
  document.documentElement.removeAttribute("data-appearance");
  document.documentElement.removeAttribute("data-theme-id");
});

test("renders only Obsidian and Paper clickable preset cards and switches themes live", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);

  try {
    await act(async () => {
      root.render(<AppearanceSettings />);
    });

    const buttons = [...host.querySelectorAll('[aria-label="Themes"] button.appearance-card')];
    expect(buttons).toHaveLength(2);
    expect(buttons[0].textContent).toContain("Obsidian");
    expect(buttons[0].getAttribute("aria-pressed")).toBe("true");
    expect(buttons[1].textContent).toContain("Paper");
    expect(buttons[1].getAttribute("aria-pressed")).toBe("false");
    expect(host.querySelector('input[type="color"]')).toBeNull();
    expect(host.querySelector("textarea")).toBeNull();
    expect(host.querySelector("select")).toBeNull();

    await act(async () => {
      (buttons[1] as HTMLButtonElement).click();
    });

    expect(buttons[0].getAttribute("aria-pressed")).toBe("false");
    expect(buttons[1].getAttribute("aria-pressed")).toBe("true");

    // Automatic already shows the locale's order and clock, so those options are hidden.
    const order = localeDateOrder();
    const dateLabels = DATE_FORMATS.filter((format) => format.id !== order).map((format) => format.label);
    const formats = () => [...host.querySelectorAll<HTMLButtonElement>('[aria-label="Date format"] button')];
    const label = (button: HTMLButtonElement) => button.querySelector("strong")?.textContent;
    expect(formats().map(label)).toEqual(dateLabels);
    expect(formats()[0].getAttribute("aria-pressed")).toBe("true");
    const other = order === "dmy" ? "ymd" : "dmy";
    await act(async () => {
      formats()
        .find((button) => label(button) === DATE_FORMATS.find((format) => format.id === other)?.label)
        ?.click();
    });
    expect(formats().map((button) => button.getAttribute("aria-pressed") === "true")).toEqual(
      dateLabels.map((name) => name === DATE_FORMATS.find((format) => format.id === other)?.label),
    );
    expect(window.localStorage.getItem("caper.dateFormat.v1")).toBe(other);

    const clock = localeTimeFormat();
    const clocks = () => [...host.querySelectorAll<HTMLButtonElement>('[aria-label="Time format"] button')];
    expect(clocks().map(label)).toEqual(
      TIME_FORMATS.filter((format) => format.id !== clock).map((format) => format.label),
    );
    expect(clocks()[0].getAttribute("aria-pressed")).toBe("true");
    const otherClock = clock === "24h" ? "12h" : "24h";
    expect(clocks()[1].querySelector(".appearance-date-sample")?.textContent).toBe(
      otherClock === "24h" ? "13:45" : "1:45 PM",
    );
    await act(async () => {
      clocks()[1].click();
    });
    expect(clocks()[1].getAttribute("aria-pressed")).toBe("true");
    expect(clocks()[0].getAttribute("aria-pressed")).toBe("false");
    expect(window.localStorage.getItem("caper.timeFormat.v1")).toBe(otherClock);
    expect(document.documentElement.dataset.themeId).toBe("paper");
    expect(document.documentElement.dataset.appearance).toBe("light");
    expect(loadSavedTheme().id).toBe(PAPER_THEME.id);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

test("keeps an option Automatic already uses visible while it is the saved choice", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  localStorage.setItem("caper.dateFormat.v1", localeDateOrder());
  localStorage.setItem("caper.timeFormat.v1", localeTimeFormat());
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<AppearanceSettings />));
    const pressed = (group: string) =>
      [...host.querySelectorAll(`[aria-label="${group}"] button`)].map((button) => button.getAttribute("aria-pressed"));
    expect(pressed("Date format")).toHaveLength(DATE_FORMATS.length);
    expect(pressed("Time format")).toHaveLength(TIME_FORMATS.length);
    expect(pressed("Date format").filter((value) => value === "true")).toHaveLength(1);
    expect(pressed("Date format")[0]).toBe("false");
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

test("normalizes legacy saved custom themes to Obsidian or Paper by appearance", () => {
  localStorage.setItem(
    THEME_STORAGE_KEY,
    JSON.stringify({
      custom: { ...OBSIDIAN_THEME, id: "asdsd", name: "asdsd", appearance: "dark" },
    }),
  );
  expect(loadSavedTheme().id).toBe(OBSIDIAN_THEME.id);

  localStorage.setItem(
    THEME_STORAGE_KEY,
    JSON.stringify({
      custom: { ...PAPER_THEME, id: "sunlight", name: "Sunlight", appearance: "light" },
    }),
  );
  expect(loadSavedTheme().id).toBe(PAPER_THEME.id);
});
