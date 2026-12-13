import { useEffect, useId, useRef, useState } from "react";
import type { NotificationLevel } from "../spaces/client.ts";
import {
  refreshNotificationSettings,
  setNotificationLevel,
  setVoiceStarted,
  useNotificationSettings,
} from "../spaces/notifications.ts";
import {
  browserNotificationPermission,
  browserNotificationsEnabled,
  setBrowserNotificationsEnabled,
  syncWebPush,
} from "./browser-notifications";
import { DoNotDisturbSettings, useDoNotDisturb } from "./DoNotDisturb";
import "./privacy.css";

const choices: Array<{ value: NotificationLevel; label: string }> = [
  { value: "all", label: "All messages" },
  { value: "mentions", label: "Only @mentions and DMs" },
  { value: "nothing", label: "Nothing" },
];

const pausedNote = "Paused while Do Not Disturb is on.";

/** Do Not Disturb and the account notification level. Saves as you choose; phone delivery settings live on phones. */
export default function NotificationSettings() {
  const settings = useNotificationSettings();
  const doNotDisturb = useDoNotDisturb();
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string>();
  const [permission, setPermission] = useState<NotificationPermission | "unsupported">("unsupported");
  const [browserEnabled, setBrowserEnabled] = useState(true);
  // Whether this browser is subscribed to Web Push, so alerts arrive with Caper closed.
  const [background, setBackground] = useState(false);
  const pushRequest = useRef(0);
  const syncPush = () => {
    const request = ++pushRequest.current;
    void syncWebPush()
      .catch(() => false)
      .then((subscribed) => {
        if (request === pushRequest.current) setBackground(subscribed);
      });
  };
  const name = useId();
  // Only the latest load (initial or a retry) may report an error; unmounting invalidates it.
  const loadRequest = useRef(0);

  const load = () => {
    const request = ++loadRequest.current;
    setError(undefined);
    void refreshNotificationSettings().catch(() => {
      if (request === loadRequest.current) setError("Couldn’t load notification settings.");
    });
  };

  useEffect(() => {
    load();
    const sync = () => {
      setPermission(browserNotificationPermission());
      setBrowserEnabled(browserNotificationsEnabled());
    };
    sync();
    syncPush();
    window.addEventListener("focus", sync);
    window.addEventListener("storage", sync);
    return () => {
      loadRequest.current++;
      pushRequest.current++;
      window.removeEventListener("focus", sync);
      window.removeEventListener("storage", sync);
    };
  }, []);

  const choose = (level: NotificationLevel) => {
    // A change during a save still applies: the store sends it once that save is done.
    if (level === settings.level) return;
    setSaving(true);
    setError(undefined);
    void setNotificationLevel(level)
      .catch(() => setError("Couldn’t save your changes. Try again."))
      .finally(() => setSaving(false));
  };

  return (
    <section className="privacy-settings notification-settings" aria-labelledby={`${name}-title`}>
      <h3 id={`${name}-title`}>Notifications</h3>
      <DoNotDisturbSettings />
      {/* Only while loading: disabling during a save would drop focus from the chosen radio. */}
      {/* Do Not Disturb overrides these while it's on; they still save for when it ends. */}
      <fieldset
        disabled={!settings.loaded}
        aria-busy={saving}
        aria-describedby={doNotDisturb.on ? `${name}-paused` : undefined}
      >
        <legend>Notify me about</legend>
        {doNotDisturb.on && <small id={`${name}-paused`}>{pausedNote}</small>}
        {choices.map((choice) => (
          <label key={choice.value}>
            <input
              type="radio"
              name={name}
              value={choice.value}
              checked={settings.loaded && settings.level === choice.value}
              onChange={() => choose(choice.value)}
            />
            <span>
              <strong>{choice.label}</strong>
            </span>
          </label>
        ))}
      </fieldset>
      <fieldset
        disabled={!settings.loaded}
        aria-busy={saving}
        aria-describedby={doNotDisturb.on ? `${name}-voice-paused` : undefined}
      >
        <legend>Voice</legend>
        {doNotDisturb.on && <small id={`${name}-voice-paused`}>{pausedNote}</small>}
        <label>
          <input
            type="checkbox"
            checked={settings.voiceStarted}
            onChange={(event) => {
              setSaving(true);
              setError(undefined);
              void setVoiceStarted(event.target.checked)
                .catch(() => setError("Couldn’t save your changes. Try again."))
                .finally(() => setSaving(false));
            }}
          />
          <span>
            <strong>When a voice call starts in a space</strong>
          </span>
        </label>
      </fieldset>
      <fieldset>
        <legend>Browser notifications</legend>
        {permission === "granted" ? (
          <label>
            <input
              type="checkbox"
              checked={browserEnabled}
              onChange={(event) => {
                setBrowserEnabled(event.target.checked);
                setBrowserNotificationsEnabled(event.target.checked);
                syncPush();
              }}
            />
            <span>
              <strong>Show desktop notifications</strong>
              <small>
                {background
                  ? "Get alerts from other channels, even when Caper is closed."
                  : "Get alerts from other channels while Caper is open."}
              </small>
            </span>
          </label>
        ) : permission === "default" ? (
          <button
            type="button"
            className="privacy-notification-enable"
            onClick={() => {
              void Notification.requestPermission()
                .then((value) => {
                  setPermission(value);
                  if (value === "granted") {
                    setBrowserEnabled(true);
                    setBrowserNotificationsEnabled(true);
                    syncPush();
                  }
                })
                .catch(() => setError("Couldn’t request notification permission."));
            }}
          >
            Enable browser notifications
          </button>
        ) : (
          <small>
            {permission === "denied"
              ? "Notifications are blocked. Allow them in your browser’s site settings to receive alerts."
              : "This browser doesn’t support desktop notifications."}
          </small>
        )}
      </fieldset>
      {error && (
        <p className="privacy-error" role="alert">
          {error}
          {!settings.loaded && (
            <button type="button" onClick={load}>
              Try again
            </button>
          )}
        </p>
      )}
    </section>
  );
}
