import { useState } from "react";
import { Check, ChevronRight, Moon } from "lucide-react";
import { useDateFormat, useTimeFormat } from "../chat/dates.ts";
import type { PresenceStatus } from "../gateway/client";
import type { ChosenPresence, MutedUntil } from "../spaces/client.ts";
import {
  isMuted,
  pauseLabel,
  pausePresets,
  pauseUntil,
  setPausedUntil,
  setStatus,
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

/** Settings → Notifications: the toggle switch turns it on indefinitely or off; timed presets show only while off. */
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

export type OwnStatus = "online" | "idle" | "dnd" | "invisible";

/** The status you picked, as the account bar and its menu show it. Invisible wins over a pause set in
 * Settings, since everyone else sees you offline. Undefined until settings load. */
export function useOwnStatus(): OwnStatus | undefined {
  const settings = useNotificationSettings();
  const { on } = useDoNotDisturb();
  if (!settings.loaded) return undefined;
  if (settings.presence === "invisible") return "invisible";
  return on ? "dnd" : settings.presence;
}

/** Your own presence as everyone will see it once the server echoes your choice, so your own avatar and
 * member row follow the status you picked at once. Online keeps what the server says, except a Do Not
 * Disturb you just turned off, or Invisible's offline while you are `connected`. Undefined status
 * (settings not loaded) keeps the server's. */
export function ownPresence(
  status: OwnStatus | undefined,
  server: PresenceStatus | undefined,
  connected = false,
): PresenceStatus | undefined {
  if (status === "dnd") return "dnd";
  if (status === "invisible") return "offline";
  if (status === "idle") return "idle";
  if (status === "online" && (server === "dnd" || (connected && server === "offline"))) return "online";
  return server;
}

export const statusNames: Record<OwnStatus, string> = {
  online: "Online",
  idle: "Idle",
  dnd: "Do Not Disturb",
  invisible: "Invisible",
};

/** The account menu's status picker, like Discord's: one choice. Do Not Disturb folds its durations, like a
 * space's Mute space. The menu closes once a choice is saved. */
export function StatusMenu({ onDone }: { onDone: () => void }) {
  const settings = useNotificationSettings();
  const { until } = useDoNotDisturb();
  const current = useOwnStatus();
  const [error, setError] = useState<string>();
  const [saving, setSaving] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const choose = (presence: ChosenPresence, pausedUntil: MutedUntil = null) => {
    setSaving(true);
    setError(undefined);
    void setStatus(presence, pausedUntil).then(
      () => {
        setSaving(false);
        onDone();
      },
      () => {
        setSaving(false);
        setError("Couldn’t change your status. Try again.");
      },
    );
  };
  const disabled = !settings.loaded || saving;
  const row = (status: OwnStatus, detail?: string, onClick = () => choose(status as ChosenPresence)) => (
    <button
      type="button"
      aria-current={current === status ? "true" : undefined}
      className="status-menu-option"
      disabled={disabled}
      aria-expanded={status === "dnd" ? expanded : undefined}
      onClick={onClick}
    >
      <StatusIcon status={status} />
      <span className="status-menu-label">
        <span>{statusNames[status]}</span>
        {detail && <small>{detail}</small>}
      </span>
      {current === status && <Check className="status-menu-check" aria-hidden="true" />}
      {status === "dnd" && <ChevronRight className="status-menu-chevron" aria-hidden="true" />}
    </button>
  );
  return (
    <div className="status-menu" role="group" aria-label="Status" aria-busy={saving}>
      <strong>Status</strong>
      {row("online")}
      {row("idle")}
      {row("invisible", "Appear offline")}
      <div className="status-menu-divider" />
      {row("dnd", current === "dnd" ? until : "Pause notifications", () => setExpanded((open) => !open))}
      {expanded && (
        <div className="status-menu-choices" role="group" aria-label="Do Not Disturb for">
          {pausePresets.map((preset) => (
            <button
              key={preset.label}
              type="button"
              disabled={disabled}
              onClick={() => choose("online", pauseUntil(preset))}
            >
              {preset.label}
            </button>
          ))}
        </div>
      )}
      {error && (
        <p className="status-menu-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

/** The small mark beside each status: the same dot or moon other people see on your avatar. */
function StatusIcon({ status }: { status: OwnStatus }) {
  if (status === "dnd") return <Moon className="status-icon" data-status="dnd" aria-hidden="true" />;
  return <span className="status-icon" data-status={status} aria-hidden="true" />;
}
