import { useState } from "react";
import { ChevronRight, Moon } from "lucide-react";
import { useDateFormat, useTimeFormat } from "../chat/dates.ts";
import type { MutedUntil } from "../spaces/client.ts";
import {
  isMuted,
  pauseLabel,
  pausePresets,
  pauseUntil,
  setPausedUntil,
  useNotificationSettings,
} from "../spaces/notifications.ts";

/** Do Not Disturb as the account bar and Settings show it. The store re-renders when it ends. */
export function useDoNotDisturb() {
  const settings = useNotificationSettings();
  const dateFormat = useDateFormat();
  const timeFormat = useTimeFormat();
  const on = settings.loaded && isMuted(settings.pausedUntil);
  return {
    loaded: settings.loaded,
    on,
    until: on ? pauseLabel(settings.pausedUntil, undefined, undefined, dateFormat, timeFormat) : undefined,
  };
}

function useSave(onSaved?: () => void) {
  const [error, setError] = useState<string>();
  const [saving, setSaving] = useState(false);
  const save = (pausedUntil: MutedUntil) => {
    setSaving(true);
    setError(undefined);
    void setPausedUntil(pausedUntil).then(
      () => {
        setSaving(false);
        onSaved?.();
      },
      () => {
        setSaving(false);
        setError("Couldn’t save your changes. Try again.");
      },
    );
  };
  return { error, saving, save };
}

/** The moon over your avatar while Do Not Disturb is on. */
export function DoNotDisturbBadge() {
  return (
    <span className="dnd-badge" aria-hidden="true">
      <Moon />
    </span>
  );
}

const timedPausePresets = pausePresets.filter((preset) => preset.minutes !== undefined || preset.morning);

/** Settings → Notifications: toggle switch, timed presets only while off, and Turn off while on. */
export function DoNotDisturbSettings() {
  const { loaded, on, until } = useDoNotDisturb();
  const { error, saving, save } = useSave();
  return (
    <fieldset className="dnd-settings" disabled={!loaded} aria-busy={saving}>
      <legend className="dnd-legend-sr">Do Not Disturb</legend>
      <div className="dnd-card">
        <div className="dnd-card-head">
          <div className="dnd-card-copy">
            <strong>Do Not Disturb</strong>
            <p className="dnd-status" role="status">
              {on ? (
                <>
                  <Moon aria-hidden="true" />
                  <span>
                    <strong>On</strong> · {until}
                  </span>
                </>
              ) : (
                <small>Pause notifications across all your devices. Unread counts still update.</small>
              )}
            </p>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={on}
            aria-label="Do Not Disturb"
            className="dnd-switch"
            disabled={!loaded || saving}
            onClick={() => save(on ? null : "forever")}
          >
            <span className="dnd-switch-thumb" aria-hidden="true" />
          </button>
        </div>
        <div className="dnd-card-body">
          {on ? (
            <div className="dnd-active-bar">
              <small>Notifications are paused across your devices.</small>
              <button type="button" className="dnd-turn-off" disabled={saving} onClick={() => save(null)}>
                Turn off
              </button>
            </div>
          ) : (
            <div className="dnd-presets" role="group" aria-label="Pause notifications for">
              {timedPausePresets.map((preset) => (
                <button
                  key={preset.label}
                  type="button"
                  disabled={!loaded || saving}
                  onClick={() => save(pauseUntil(preset))}
                >
                  {preset.label}
                </button>
              ))}
            </div>
          )}
        </div>
      </div>
      {error && (
        <p className="privacy-error" role="alert">
          {error}
        </p>
      )}
    </fieldset>
  );
}

/** The account menu's quick toggle: Pause notifications folds its durations, like a space's Mute space. The menu closes once a choice is saved. */
export function DoNotDisturbMenu({ onDone }: { onDone: () => void }) {
  const { loaded, on, until } = useDoNotDisturb();
  const { error, saving, save } = useSave(onDone);
  const [expanded, setExpanded] = useState(false);
  return (
    <div className="dnd-menu" role="group" aria-label="Do Not Disturb" aria-busy={saving}>
      {on ? (
        <>
          <strong>{`Do Not Disturb · ${until}`}</strong>
          <button type="button" disabled={saving} onClick={() => save(null)}>
            Turn off Do Not Disturb
          </button>
        </>
      ) : (
        <>
          <button
            type="button"
            className="dnd-menu-pause"
            disabled={!loaded || saving}
            aria-expanded={expanded}
            onClick={() => setExpanded((open) => !open)}
          >
            <Moon aria-hidden="true" />
            <span>Pause notifications</span>
            <ChevronRight className="dnd-menu-chevron" aria-hidden="true" />
          </button>
          {expanded && (
            <div className="dnd-menu-choices" role="group" aria-label="Pause notifications for">
              {pausePresets.map((preset) => (
                <button
                  key={preset.label}
                  type="button"
                  disabled={!loaded || saving}
                  onClick={() => save(pauseUntil(preset))}
                >
                  {preset.label}
                </button>
              ))}
            </div>
          )}
        </>
      )}
      {error && (
        <p className="dnd-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
