import { useEffect, useState, type ReactNode } from "react";
import { Bell, ChevronLeft, ChevronRight, ExternalLink, Info, LogOut, Mic, Palette, Shield, User } from "lucide-react";
import Avatar from "../components/Avatar";
import { CLICKER_UNLOCKED_KEY } from "../pages/caper-clicker-engine";
import AppearanceSettings from "../theme/AppearanceSettings";
import { sourceRevisionValid } from "../updates/whats-new";
import { logout, type Account } from "./client";
import NotificationSettings from "./NotificationSettings";
import PrivacySettings from "./PrivacySettings";
import TypingStatusSettings from "./TypingStatusSettings";
import "./privacy.css";

export type SettingsTab = "account" | "appearance" | "notifications" | "voice" | "privacy" | "about";

interface TabDef {
  id: SettingsTab;
  label: string;
  icon: typeof User;
}

/** The unified Settings surface: a two-column sidebar on desktop, and a vertical
 * drill-down menu on narrow screens. Voice & audio holds devices, levels, and
 * the unified microphone studio directly in one place. */
export default function Settings({
  account,
  identityName,
  identityReady,
  activeTab,
  onTabChange,
  voice,
  onEditProfile,
  onWhatsNew,
}: {
  account?: Account;
  identityName: string;
  identityReady: boolean;
  activeTab?: SettingsTab;
  onTabChange?: (tab: SettingsTab) => void;
  /** The complete Voice & audio pane (devices, levels, unified mic studio). */
  voice: ReactNode;
  onEditProfile: () => void;
  onWhatsNew?: () => void;
}) {
  const member = !!account?.username;
  const tabs: TabDef[] = member
    ? [
        { id: "account", label: "Account", icon: User },
        { id: "appearance", label: "Appearance", icon: Palette },
        { id: "notifications", label: "Notifications", icon: Bell },
        { id: "voice", label: "Voice & audio", icon: Mic },
        { id: "privacy", label: "Privacy", icon: Shield },
        { id: "about", label: "About", icon: Info },
      ]
    : account
      ? [
          { id: "account", label: "Account", icon: User },
          { id: "voice", label: "Voice & audio", icon: Mic },
          { id: "about", label: "About", icon: Info },
        ]
      : [{ id: "voice", label: "Voice & audio", icon: Mic }];

  const defaultTab: SettingsTab = member || account ? "account" : "voice";
  const [internalTab, setInternalTab] = useState<SettingsTab>(activeTab ?? defaultTab);
  const [mobileDetail, setMobileDetail] = useState(tabs.length <= 1);
  const currentTab = tabs.some((t) => t.id === (activeTab ?? internalTab)) ? (activeTab ?? internalTab) : tabs[0].id;

  const selectTab = (tab: SettingsTab) => {
    setInternalTab(tab);
    setMobileDetail(true);
    onTabChange?.(tab);
  };

  const [loggingOut, setLoggingOut] = useState(false);
  const [logoutError, setLogoutError] = useState<string>();
  const [secretTaps, setSecretTaps] = useState(0);
  const [clickerUnlocked, setClickerUnlocked] = useState(false);
  const revision = __SOURCE_REVISION__;

  useEffect(() => {
    try {
      if (window.localStorage.getItem(CLICKER_UNLOCKED_KEY) === "1") {
        setClickerUnlocked(true);
      }
    } catch {
      // Ignore storage access errors.
    }
  }, []);

  const handleSecretTap = () => {
    if (clickerUnlocked) {
      window.location.assign("/clicker");
      return;
    }
    const next = secretTaps + 1;
    if (next >= 3) {
      try {
        window.localStorage.setItem(CLICKER_UNLOCKED_KEY, "1");
      } catch {
        // Ignore storage access errors.
      }
      setClickerUnlocked(true);
      window.location.assign("/clicker");
      return;
    }
    setSecretTaps(next);
  };

  const secretWhisper = clickerUnlocked
    ? "Caper Clicker"
    : secretTaps === 1
      ? "psst…"
      : secretTaps === 2
        ? "one more…"
        : null;

  const handleLogout = () => {
    setLoggingOut(true);
    setLogoutError(undefined);
    logout().then(
      () => window.location.assign("/"),
      () => {
        setLoggingOut(false);
        setLogoutError("Couldn’t log out. Check your connection and try again.");
      },
    );
  };

  return (
    <div className={`settings-shell${mobileDetail ? " is-mobile-detail" : ""}`}>
      <nav className="settings-nav" aria-label="Settings sections">
        <div className="settings-nav-list" role="tablist" aria-orientation="vertical">
          {tabs.map((tab) => {
            const Icon = tab.icon;
            const selected = currentTab === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                role="tab"
                id={`settings-tab-${tab.id}`}
                aria-selected={selected}
                aria-controls={`settings-panel-${tab.id}`}
                className={`settings-nav-item${selected ? " is-active" : ""}`}
                onClick={() => selectTab(tab.id)}
              >
                <Icon size={16} aria-hidden="true" />
                <span className="settings-nav-label">{tab.label}</span>
                <ChevronRight size={15} className="settings-nav-chevron" aria-hidden="true" />
              </button>
            );
          })}
        </div>

        {identityReady && (
          <div className="settings-nav-footer">
            {account ? (
              <button
                type="button"
                className="settings-nav-item settings-nav-logout"
                disabled={loggingOut}
                onClick={handleLogout}
              >
                <LogOut size={16} aria-hidden="true" />
                <span className="settings-nav-label">{loggingOut ? "Logging out…" : "Log out"}</span>
              </button>
            ) : (
              <a className="settings-nav-item" href="/login">
                <User size={16} aria-hidden="true" />
                <span className="settings-nav-label">Sign in</span>
              </a>
            )}
          </div>
        )}
      </nav>

      <div
        className="settings-content"
        role="tabpanel"
        id={`settings-panel-${currentTab}`}
        aria-labelledby={`settings-tab-${currentTab}`}
      >
        {tabs.length > 1 && (
          <button type="button" className="settings-mobile-back" onClick={() => setMobileDetail(false)}>
            <ChevronLeft size={16} aria-hidden="true" />
            <span>Settings</span>
          </button>
        )}
        {currentTab === "account" && (
          <div className="settings-pane">
            {account && (
              <section className="privacy-settings settings-profile" aria-labelledby="settings-profile">
                <h3 id="settings-profile">Profile</h3>
                <div className="settings-profile-card">
                  <span className="privacy-avatar settings-profile-avatar">
                    <Avatar person={account} name={identityName} />
                  </span>
                  <span className="settings-profile-name">
                    <strong>{identityName}</strong>
                    {account.username && <small>@{account.username}</small>}
                  </span>
                  <button type="button" className="privacy-notification-enable" onClick={onEditProfile}>
                    Edit profile
                  </button>
                </div>
              </section>
            )}
            {member && <TypingStatusSettings name={identityName} />}
            {logoutError && (
              <p className="privacy-error" role="alert">
                {logoutError}
              </p>
            )}
          </div>
        )}

        {currentTab === "appearance" && member && (
          <div className="settings-pane">
            <section className="privacy-settings" aria-labelledby="settings-appearance">
              <h3 id="settings-appearance">Appearance</h3>
              <AppearanceSettings compact />
            </section>
          </div>
        )}

        {currentTab === "notifications" && member && (
          <div className="settings-pane">
            <NotificationSettings />
          </div>
        )}

        {currentTab === "voice" && (
          <div className="settings-pane">
            <section className="privacy-settings settings-voice" aria-labelledby="settings-voice">
              <h3 id="settings-voice">Voice &amp; audio</h3>
              {voice}
            </section>
          </div>
        )}

        {currentTab === "privacy" && member && (
          <div className="settings-pane">
            <PrivacySettings />
          </div>
        )}

        {currentTab === "about" && account && (
          <div className="settings-pane">
            <section className="privacy-settings" aria-labelledby="settings-about">
              <div className="settings-about-head">
                <h3 id="settings-about">About</h3>
                <button
                  type="button"
                  className={`settings-caper-secret${clickerUnlocked ? " is-unlocked" : ""}`}
                  title={clickerUnlocked ? "Open Caper Clicker" : "psst…"}
                  aria-label={clickerUnlocked ? "Open Caper Clicker" : "Hidden Caper"}
                  onClick={handleSecretTap}
                >
                  {secretWhisper && <span className="settings-caper-whisper">{secretWhisper}</span>}
                  <img src="/caper-face.svg" alt="" width={16} height={16} />
                </button>
              </div>
              <p className="settings-version">
                {sourceRevisionValid(revision) ? (
                  <a href={`https://github.com/joswayski/caper/commit/${revision}`} target="_blank" rel="noreferrer">
                    Web build {revision.slice(0, 7)}
                    <ExternalLink size={12} aria-hidden="true" />
                  </a>
                ) : (
                  "Development build"
                )}
              </p>
              {onWhatsNew && (
                <div className="settings-actions">
                  <button type="button" className="privacy-notification-enable" onClick={onWhatsNew}>
                    What’s new
                  </button>
                </div>
              )}
            </section>
          </div>
        )}
      </div>
    </div>
  );
}
