import { useEffect, useState, useSyncExternalStore } from "react";
import { BUILTIN_THEMES, loadSavedTheme, selectPresetTheme, subscribeTheme, type CaperThemeDocument } from "./themes";
import {
  DATE_FORMATS,
  dateFormatSample,
  dateFormatter,
  localeDateOrder,
  localeTimeFormat,
  saveDateFormat,
  saveTimeFormat,
  TIME_FORMATS,
  timeFormatSample,
  useDateFormat,
  useTimeFormat,
} from "../chat/dates.ts";
import "./appearance.css";

const noSubscription = () => () => {};

export default function AppearanceSettings({ compact = false }: { compact?: boolean }) {
  const [active, setActive] = useState<CaperThemeDocument>(() => loadSavedTheme());

  useEffect(() => {
    const sync = () => setActive(loadSavedTheme());
    sync();
    return subscribeTheme(sync);
  }, []);

  const activePresetId = active.id === "paper" ? "paper" : "obsidian";
  const dateFormat = useDateFormat();
  const sample = dateFormatSample();
  // The locale is the browser's: the server renders every option, then the browser hides the one Automatic
  // already uses, unless it is the saved choice.
  const automaticOrder = useSyncExternalStore(
    noSubscription,
    () => localeDateOrder(),
    () => undefined,
  );
  const automatic = DATE_FORMATS.find((format) => format.id === automaticOrder)?.label;
  const dateFormats = DATE_FORMATS.filter((format) => format.id !== automaticOrder || format.id === dateFormat);
  const timeFormat = useTimeFormat();
  const timeSample = timeFormatSample();
  const automaticTimeFormat = useSyncExternalStore(
    noSubscription,
    () => localeTimeFormat(),
    () => undefined,
  );
  const automaticClock = TIME_FORMATS.find((format) => format.id === automaticTimeFormat)?.label;
  const timeFormats = TIME_FORMATS.filter((format) => format.id !== automaticTimeFormat || format.id === timeFormat);

  return (
    <section className="appearance-settings" data-compact={compact ? "" : undefined} aria-label="Appearance">
      {!compact && <p className="appearance-eyebrow">Appearance</p>}
      <h2 className="appearance-heading">Theme</h2>
      <p className="appearance-copy">Choose between Obsidian Dark and Paper Light.</p>

      <div className="appearance-presets" role="group" aria-label="Themes">
        {BUILTIN_THEMES.map((preset) => {
          const selected = activePresetId === preset.id;
          return (
            <button
              key={preset.id}
              type="button"
              className="appearance-card"
              aria-pressed={selected}
              onClick={() => selectPresetTheme(preset.id as "obsidian" | "paper")}
            >
              <div className="appearance-swatch" style={{ background: preset.surfaces.frame }} aria-hidden="true">
                <div className="appearance-swatch-sidebar" style={{ background: preset.surfaces.sidebar }}>
                  <span className="appearance-swatch-bar" style={{ background: preset.brand.caper, width: "75%" }} />
                  <span className="appearance-swatch-bar" style={{ background: preset.text.muted, width: "55%" }} />
                  <span className="appearance-swatch-bar" style={{ background: preset.text.muted, width: "65%" }} />
                </div>
                <div className="appearance-swatch-canvas" style={{ background: preset.surfaces.conversation }}>
                  <div className="appearance-swatch-lines">
                    <span className="appearance-swatch-bar" style={{ background: preset.text.primary, width: "68%" }} />
                    <span className="appearance-swatch-bar" style={{ background: preset.text.muted, width: "48%" }} />
                  </div>
                  <span className="appearance-swatch-pill" style={{ background: preset.action.primary }} />
                </div>
              </div>
              <div className="appearance-card-meta">
                <strong>{preset.name}</strong>
                <span>{preset.appearance === "dark" ? "Dark" : "Light"}</span>
              </div>
            </button>
          );
        })}
      </div>

      <h4 className="appearance-label">Date format</h4>
      <p className="appearance-copy">How dates read in messages, notifications and history on this device.</p>
      <div className="appearance-presets" role="group" aria-label="Date format">
        {dateFormats.map((format) => (
          <button
            key={format.id}
            type="button"
            className="appearance-card appearance-date-card"
            aria-pressed={dateFormat === format.id}
            onClick={() => saveDateFormat(format.id)}
          >
            <span className="appearance-card-meta">
              <strong>{format.label}</strong>
              {format.id === "auto" && (
                <span className="appearance-date-style" suppressHydrationWarning>
                  Using {automatic}
                </span>
              )}
              <span className="appearance-date-sample" suppressHydrationWarning>
                {dateFormatter({ dateStyle: "short" }, format.id).format(sample)}
              </span>
              {format.id === "auto" && (
                <span className="appearance-date-note">From your browser’s language and region settings.</span>
              )}
            </span>
          </button>
        ))}
      </div>

      <h4 className="appearance-label">Time format</h4>
      <p className="appearance-copy">How times read in messages, notifications and schedules on this device.</p>
      <div className="appearance-presets" role="group" aria-label="Time format">
        {timeFormats.map((format) => (
          <button
            key={format.id}
            type="button"
            className="appearance-card appearance-date-card"
            aria-pressed={timeFormat === format.id}
            onClick={() => saveTimeFormat(format.id)}
          >
            <span className="appearance-card-meta">
              <strong>{format.label}</strong>
              {format.id === "auto" && (
                <span className="appearance-date-style" suppressHydrationWarning>
                  Using {automaticClock}
                </span>
              )}
              <span className="appearance-date-sample" suppressHydrationWarning>
                {dateFormatter({ timeStyle: "short" }, "auto", undefined, format.id).format(timeSample)}
              </span>
              {format.id === "auto" && (
                <span className="appearance-date-note">From your browser’s language and region settings.</span>
              )}
            </span>
          </button>
        ))}
      </div>
    </section>
  );
}
