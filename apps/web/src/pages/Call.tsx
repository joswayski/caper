import { keyLabel, primaryModifier } from "../spaces/shortcuts";
import {
  Fragment,
  lazy,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
  type RefObject,
} from "react";
import {
  ArrowLeft,
  AudioLines,
  ChevronDown,
  Copy,
  Ear,
  EyeOff,
  Hash,
  LockKeyhole,
  HeadphoneOff,
  Headphones,
  Mic,
  MicOff,
  Maximize,
  Minimize,
  Phone,
  PhoneOff,
  ScreenShare,
  ScreenShareOff,
  Search,
  Settings,
  User,
  Users,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import type { ProfileFormHandle } from "../account/ProfileForm";
import { hostProfileEditor } from "../account/profile-editor";
import {
  DoNotDisturbBadge,
  ownPresence,
  StatusMenu,
  statusNames,
  useDoNotDisturb,
  useOwnStatus,
} from "../account/DoNotDisturb";
import WhatsNew from "../updates/WhatsNew";
import { LazyBoundary } from "../components/LazyBoundary";

// The profile and Settings dialogs' editors (pictures, crop editor, GIF
// shrinking, themes, privacy) load when they first open, not with every conversation.
const ProfileForm = lazy(() => import("../account/ProfileForm"));
import type { SettingsTab } from "../account/Settings";
const SettingsSections = lazy(() => import("../account/Settings"));
import { getAccount, getRememberedAccount, subscribeAccount, type Account } from "../account/client";
import { withPicture } from "../account/pictures";
import { routeOutput } from "../audio/output";
import Chat, { type FocusTarget, type MessageAccess } from "../chat/Chat";
import type { ChatAuthor, GeneralChatHistory } from "../chat/types";
import { getVoiceSendOnStop, setVoiceSendOnStop, subscribeVoiceSendOnStop } from "../chat/voice.ts";
import type { MentionCandidate } from "../chat/mentions";
import type { Space } from "../spaces/client";
import VolumeBar from "../components/VolumeBar";
import PresenceDot from "../components/PresenceDot";
import Avatar, { type AvatarPerson } from "../components/Avatar";
import Tooltip from "../components/Tooltip";
import Wordmark from "../components/Wordmark";
import { useBackdropDismiss } from "../components/dialogBackdrop";
import { dialogKeyDown } from "../components/dialogKeyboard";
import { watchPresence as watchAccountPresence, type PresenceStatus } from "../gateway/client";
import { acquireAudioContext, releaseAudioContext, setPlaybackBlocked } from "../media/audio-context";
import { PublicCallClient, prepareVoiceJoin } from "../media/client";
import { appleMobileWebKit } from "../media/microphone";
import { hasWarmVoice, keepVoiceWarm, stopVoiceWarm } from "../media/warm";
import { watchPresence } from "../media/presence";
import { sessionDuration } from "../media/session-duration";
import { playVoiceSound, startVoiceRing, voiceSoundFor, type VoiceSoundState } from "../media/voice-sounds";
import type { CallViewState, Participant } from "../media/types";
import { DEFAULT_VOICE_PROCESSING_STRENGTH } from "../media/voice-processing";
const MicPlayback = lazy(() => import("./MicPlayback"));
const AudioDiagnostics = lazy(() => import("./AudioDiagnostics"));
import AudioDevicePicker from "./AudioDevicePicker";
import VoiceActivity from "./VoiceActivity";
import { Speaking, SpeakingStore } from "./speaking";
import ChannelSidebar from "./ChannelSidebar";
import RoomResize from "./RoomResize";
import { TAP, useBrowseSwipe } from "../spaces/browseTransition";
import { haptics } from "../haptics.ts";
import { useMembersDrawer } from "../spaces/membersDrawer";
import { RING_MS } from "../spaces/IncomingCall";
import { STRIP_FACES, callCardFaces, liveNames } from "../media/live-now";
import "./call.css";

const initialState: CallViewState = {
  phase: "idle",
  muted: false,
  deafened: false,
  inputVolume: 100,
  voiceProcessingStrength: DEFAULT_VOICE_PROCESSING_STRENGTH,
  monitoring: false,
  participants: [],
  remoteMedia: [],
};
type PublicPresence = { participants: Array<Omit<Participant, "tracks">>; sessionStartedAt?: number | null };
const MAX_WATCHED_CHANNELS = 24;
const ANOTHER_DEVICE = "In this call on another device";
const EMPTY_PUBLIC_PRESENCE: PublicPresence = { participants: [] };

function samePublicPresence(previous: PublicPresence | undefined, next: PublicPresence): boolean {
  if (previous === next) return true;
  if ((previous?.sessionStartedAt ?? null) !== (next.sessionStartedAt ?? null)) return false;
  const prevList = previous?.participants ?? EMPTY_PUBLIC_PRESENCE.participants;
  const nextList = next.participants;
  if (prevList.length !== nextList.length) return false;
  for (let i = 0; i < prevList.length; i += 1) {
    const a = prevList[i]!;
    const b = nextList[i]!;
    if (
      a.id !== b.id ||
      a.name !== b.name ||
      a.muted !== b.muted ||
      a.deafened !== b.deafened ||
      Boolean(a.listening) !== Boolean(b.listening) ||
      Boolean(a.sharing) !== Boolean(b.sharing) ||
      (a.avatarId ?? null) !== (b.avatarId ?? null) ||
      a.avatarAsset !== b.avatarAsset ||
      a.avatarUrl !== b.avatarUrl
    ) {
      return false;
    }
  }
  return true;
}

function withPublicPresence(
  previous: Record<string, PublicPresence>,
  key: string,
  next: PublicPresence,
): Record<string, PublicPresence> {
  if (samePublicPresence(previous[key], next)) return previous;
  return {
    ...previous,
    [key]: next.participants.length === 0 && !next.sessionStartedAt ? EMPTY_PUBLIC_PRESENCE : next,
  };
}

let sessionClockNow = Date.now();
const sessionClockListeners = new Set<() => void>();
let sessionClockTimer: number | undefined;
let sessionClockVisibilityBound = false;

function notifySessionClock() {
  sessionClockNow = Date.now();
  for (const listener of sessionClockListeners) listener();
}

function startSessionClock() {
  if (sessionClockTimer !== undefined || typeof window === "undefined" || document.hidden) return;
  sessionClockTimer = window.setInterval(notifySessionClock, 1_000);
}

function stopSessionClock() {
  if (sessionClockTimer === undefined) return;
  window.clearInterval(sessionClockTimer);
  sessionClockTimer = undefined;
}

function onSessionClockVisibility() {
  if (document.hidden) stopSessionClock();
  else {
    notifySessionClock();
    if (sessionClockListeners.size > 0) startSessionClock();
  }
}

function subscribeSessionClock(listener: () => void) {
  if (sessionClockListeners.size === 0) sessionClockNow = Date.now();
  sessionClockListeners.add(listener);
  if (typeof document !== "undefined" && !sessionClockVisibilityBound) {
    sessionClockVisibilityBound = true;
    document.addEventListener("visibilitychange", onSessionClockVisibility);
  }
  startSessionClock();
  return () => {
    sessionClockListeners.delete(listener);
    if (sessionClockListeners.size === 0) {
      stopSessionClock();
      if (typeof document !== "undefined" && sessionClockVisibilityBound) {
        sessionClockVisibilityBound = false;
        document.removeEventListener("visibilitychange", onSessionClockVisibility);
      }
    }
  };
}

function getSessionClockSnapshot() {
  return sessionClockNow;
}

function VoiceSessionTimer({ startedAt, muted }: { startedAt: number; muted?: boolean }) {
  const now = useSyncExternalStore(subscribeSessionClock, getSessionClockSnapshot, getSessionClockSnapshot);
  return (
    <span
      className="voice-session-timer"
      data-muted={muted ? "" : undefined}
      role="timer"
      aria-live="off"
      aria-label="Voice session duration"
      title="How long this voice session has been active"
    >
      {sessionDuration(startedAt, now)}
    </span>
  );
}

/** How close (px) the pointer must come to a Join button to start preparing the join. */
const JOIN_PREPARE_RADIUS = 120;

function formatBytes(bytes: number) {
  return `${(bytes / 1e6).toFixed(2)} MB`;
}

function formatBitrate(bitsPerSecond: number) {
  return `${Math.round(bitsPerSecond / 1_000)} kbps`;
}

function ConnectionDiagnostics({ diagnostics }: { diagnostics: NonNullable<CallViewState["diagnostics"]> }) {
  const [copyStatus, setCopyStatus] = useState("");
  const values = [
    ["Joined", diagnostics.join],
    [
      "Microphone",
      `${Math.round(diagnostics.microphoneMs)} ms${diagnostics.microphoneDetail ? ` (${diagnostics.microphoneDetail})` : ""}`,
    ],
    ["Session + publish", `${Math.round(diagnostics.sessionMs)} ms`],
    ["Signaling + live updates", `${Math.round(diagnostics.signalingMs)} ms`],
    [
      "Transport + state",
      `${Math.round(diagnostics.transportMs)} ms${diagnostics.iceMs === undefined ? "" : ` (ICE ${Math.round(diagnostics.iceMs)} ms)`}`,
    ],
    ["Connectivity checks", diagnostics.checks ?? "Not observed yet"],
    ["Roster", `${Math.round(diagnostics.rosterMs)} ms`],
    ...(diagnostics.hearingMs === undefined
      ? []
      : [["Hearing others", `${Math.round(diagnostics.hearingMs)} ms from Join`]]),
    ["Received", formatBytes(diagnostics.receivedBytes)],
    ["Live receive", formatBitrate(diagnostics.receiveBitrate)],
    ["Sent", formatBytes(diagnostics.sentBytes)],
    ["Live send", formatBitrate(diagnostics.sendBitrate)],
    ["Packets lost", String(diagnostics.packetsLost)],
    ["Max jitter", `${Math.round(diagnostics.maxJitterMs)} ms`],
    ["RTT", `${Math.round(diagnostics.roundTripMs)} ms`],
    [
      "Route",
      diagnostics.route === "relay" ? "TURN relay" : diagnostics.route === "direct" ? "Direct" : "Not observed yet",
    ],
  ];
  return (
    <section className="call-diagnostics" aria-label="Connection statistics">
      <dl>
        {values.map(([label, value]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      <p>Counters reset on reconnect.</p>
      <button
        type="button"
        className="voice-button"
        onClick={() =>
          void navigator.clipboard.writeText(JSON.stringify(diagnostics, null, 2)).then(
            () => setCopyStatus("Copied connection details"),
            () => setCopyStatus("Copy failed; try again."),
          )
        }
      >
        <Copy aria-hidden="true" />
        Copy connection details
      </button>
      <span role="status">{copyStatus}</span>
    </section>
  );
}

/** Someone's shared screen (or your own local preview), played muted: its sound plays with the call's audio. */
function ScreenView({
  stream,
  name,
  self,
  audio,
  onHidePreview,
  onClose,
}: Readonly<{
  stream?: MediaStream;
  name: string;
  self?: boolean;
  audio?: boolean;
  onHidePreview?: () => void;
  onClose: () => void;
}>) {
  const video = useRef<HTMLVideoElement>(null);
  const frame = useRef<HTMLElement>(null);
  const [fullscreen, setFullscreen] = useState(false);
  const [nativeZoom, setNativeZoom] = useState(false);
  const [resolution, setResolution] = useState<string>("");

  useEffect(() => {
    const el = video.current;
    if (!el) return;
    el.srcObject = stream ?? null;
    if (!stream) setResolution("");
    return () => {
      el.srcObject = null;
    };
  }, [stream]);

  useEffect(() => {
    const onFsChange = () => setFullscreen(document.fullscreenElement === frame.current);
    document.addEventListener("fullscreenchange", onFsChange);
    return () => document.removeEventListener("fullscreenchange", onFsChange);
  }, []);

  const updateResolution = () => {
    const el = video.current;
    if (el && el.videoWidth > 0 && el.videoHeight > 0) {
      setResolution(`${el.videoWidth}×${el.videoHeight}`);
    }
  };

  const toggleFullscreen = () => {
    if (document.fullscreenElement === frame.current) {
      void document.exitFullscreen();
    } else {
      void frame.current?.requestFullscreen();
    }
  };

  return (
    <figure
      ref={frame}
      className={`screen-view${nativeZoom ? " native-zoom" : ""}${!stream ? " waiting" : ""}`}
      aria-label={self ? "Your shared screen preview" : `${name}’s screen`}
    >
      <div className="screen-view-stage" onDoubleClick={toggleFullscreen}>
        <video ref={video} autoPlay playsInline muted onLoadedMetadata={updateResolution} onResize={updateResolution} />
      </div>
      {!stream && (
        <div className="screen-view-waiting">
          <span className="screen-view-waiting-icon" aria-hidden="true">
            <ScreenShare />
          </span>
          <p>{self ? "Starting your screen preview…" : `Connecting to ${name}’s screen…`}</p>
        </div>
      )}
      <figcaption className="screen-view-dock">
        <span className="live-dot" aria-hidden="true" />
        <strong>{self ? "Your screen" : name}</strong>
        {resolution && <span className="screen-dock-res">{resolution}</span>}
        <span className="screen-dock-divider" aria-hidden="true" />
        {self && (
          <Tooltip content={audio ? "Sharing audio" : "Audio off"}>
            <span
              className={`screen-dock-status${audio ? " active" : ""}`}
              aria-label={audio ? "Sharing audio" : "Audio off"}
            >
              {audio ? <Volume2 aria-hidden="true" /> : <VolumeX aria-hidden="true" />}
            </span>
          </Tooltip>
        )}
        <Tooltip content={nativeZoom ? "Fit to frame" : "Actual size (1:1)"}>
          <button
            type="button"
            className={`screen-dock-pill${nativeZoom ? " active" : ""}`}
            aria-pressed={nativeZoom}
            aria-label={nativeZoom ? "Fit shared screen to frame" : "Show shared screen at actual size"}
            onClick={() => setNativeZoom((value) => !value)}
          >
            {nativeZoom ? "1:1" : "Fit"}
          </button>
        </Tooltip>
        {self && onHidePreview && (
          <Tooltip content="Hide preview">
            <button
              type="button"
              className="voice-icon-button"
              aria-label="Hide screen share preview"
              onClick={onHidePreview}
            >
              <EyeOff aria-hidden="true" />
            </button>
          </Tooltip>
        )}
        <Tooltip content={fullscreen ? "Exit full screen" : "Full screen"}>
          <button
            type="button"
            className="voice-icon-button"
            aria-label={
              fullscreen
                ? "Exit full screen"
                : self
                  ? "Show your screen preview full screen"
                  : `Show ${name}’s screen full screen`
            }
            onClick={toggleFullscreen}
          >
            {fullscreen ? <Minimize aria-hidden="true" /> : <Maximize aria-hidden="true" />}
          </button>
        </Tooltip>
        {self ? (
          <button type="button" className="screen-dock-stop" onClick={onClose}>
            <ScreenShareOff aria-hidden="true" />
            <span>Stop sharing</span>
          </button>
        ) : (
          <Tooltip content="Stop watching">
            <button
              type="button"
              className="voice-icon-button screen-dock-close"
              aria-label={`Stop watching ${name}’s screen`}
              onClick={onClose}
            >
              <X aria-hidden="true" />
            </button>
          </Tooltip>
        )}
      </figcaption>
    </figure>
  );
}

/** "Still sharing?": answer within the time left, or the share stops. */
function ShareCheck({
  deadline,
  onKeep,
  onStop,
}: Readonly<{ deadline: number; onKeep: () => void; onStop: () => void }>) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    let timer: number | undefined;
    const tick = () => {
      if (!document.hidden) setNow(Date.now());
    };
    const sync = () => {
      if (document.hidden) {
        if (timer !== undefined) {
          window.clearInterval(timer);
          timer = undefined;
        }
      } else {
        tick();
        timer ??= window.setInterval(tick, 1_000);
      }
    };
    sync();
    document.addEventListener("visibilitychange", sync);
    return () => {
      if (timer !== undefined) window.clearInterval(timer);
      document.removeEventListener("visibilitychange", sync);
    };
  }, []);
  const seconds = Math.max(0, Math.ceil((deadline - now) / 1_000));
  return (
    <div
      className="share-check"
      role="alertdialog"
      aria-labelledby="share-check-title"
      aria-describedby="share-check-detail"
    >
      <strong id="share-check-title">Still sharing your screen?</strong>
      <span id="share-check-detail">
        Your share stops in {seconds} {seconds === 1 ? "second" : "seconds"} unless you keep it going.
      </span>
      <div className="share-check-actions">
        <button type="button" className="secondary" onClick={onStop}>
          Stop sharing
        </button>
        <button type="button" className="primary" autoFocus onClick={onKeep}>
          Keep sharing
        </button>
      </div>
    </div>
  );
}

function AudioMenu({
  label,
  settings,
  icon,
  tooltip,
  className,
  triggerClassName,
  trigger,
  open,
  onOpenChange,
  menuRef,
  children,
}: {
  label: string;
  settings?: boolean;
  /** Replaces the trigger's chevron (or gear, for `settings`). */
  icon?: ReactNode;
  /** The trigger's tooltip, when it should say more than its label (or nothing). */
  tooltip?: ReactNode;
  className?: string;
  triggerClassName?: string;
  /** Optional custom trigger element (used by the bottom profile/status button). */
  trigger?: (props: { open: boolean; panelId: string; toggle: () => void }) => ReactNode;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  menuRef?: RefObject<HTMLDivElement | null>;
  children: ReactNode;
}) {
  const panelId = useId();
  const panelRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const panel = panelRef.current;
    const anchor = panel?.closest(".voice-panel") ?? panel?.closest(".call-account");
    if (!open || !panel || !anchor) return;
    panel.showPopover();
    // Keep the side chosen on opening. Scrolling/browser chrome must not flip
    // the menu around the account bar while a finger is aiming at an action.
    let down: boolean | undefined;
    const position = () => {
      const viewport = window.visualViewport;
      const x = viewport?.offsetLeft ?? 0;
      const y = viewport?.offsetTop ?? 0;
      const width = viewport?.width ?? window.innerWidth;
      const height = viewport?.height ?? window.innerHeight;
      const bounds = anchor.getBoundingClientRect();
      const edge = 8;
      const panelWidth = Math.min(settings ? bounds.width : 280, width - edge * 2);
      panel.style.width = `${panelWidth}px`;
      const above = Math.max(0, bounds.top - y - edge * 2);
      const below = Math.max(0, y + height - bounds.bottom - edge * 2);
      down ??= panel.scrollHeight + 2 > above && below > above;
      // On phones the account bar is at the bottom; keep the menu above it.
      // If the viewport shrinks, clamp/scroll the panel, never stretch its rows.
      const narrow = window.matchMedia("(max-width: 760px)").matches;
      const available = narrow ? Math.max(0, Math.min(bounds.top, y + height) - y - edge * 2) : down ? below : above;
      panel.style.maxHeight = `${Math.min(height - edge * 2, Math.max(44, available))}px`;
      // offsetHeight excludes the entrance animation's translate.
      const panelHeight = panel.offsetHeight;
      panel.style.left = `${Math.max(x + edge, Math.min(settings ? bounds.left : bounds.right - panelWidth, x + width - panelWidth - edge))}px`;
      panel.style.top = `${Math.max(y + edge, Math.min(!narrow && down ? bounds.bottom + edge : bounds.top - panelHeight - edge, y + height - panelHeight - edge))}px`;
    };
    let frame = 0;
    const schedule = () => {
      if (!frame) {
        frame = requestAnimationFrame(() => {
          frame = 0;
          position();
        });
      }
    };
    position();
    const observer = new ResizeObserver(schedule);
    observer.observe(panel);
    observer.observe(anchor);
    window.addEventListener("resize", schedule);
    window.addEventListener("scroll", schedule, { capture: true, passive: true });
    window.visualViewport?.addEventListener("resize", schedule);
    window.visualViewport?.addEventListener("scroll", schedule);
    return () => {
      if (frame) cancelAnimationFrame(frame);
      observer.disconnect();
      window.removeEventListener("resize", schedule);
      window.removeEventListener("scroll", schedule, true);
      window.visualViewport?.removeEventListener("resize", schedule);
      window.visualViewport?.removeEventListener("scroll", schedule);
    };
  }, [open, settings]);
  return (
    <div
      ref={menuRef}
      className={`call-settings ${settings ? "" : "device-menu"} ${className ?? ""}`}
      onKeyDown={(event) => {
        // Let native device pickers handle Escape without also removing their panel.
        if (event.target instanceof HTMLSelectElement) return;
        if (event.key === "Escape" && open && !event.defaultPrevented) {
          // Handled: an open thread beneath must not also close on this Escape.
          event.preventDefault();
          onOpenChange(false);
          event.currentTarget.querySelector<HTMLButtonElement>(".call-settings-trigger, .account-profile")?.focus();
        }
      }}
    >
      {trigger ? (
        trigger({ open, panelId, toggle: () => onOpenChange(!open) })
      ) : (
        /* The same styled tooltip as Mute/Deafen beside it, not the slower native title. */
        <Tooltip content={open ? undefined : icon ? tooltip : label}>
          <button
            type="button"
            className={`call-settings-trigger ${triggerClassName ?? ""}`}
            aria-label={label}
            aria-expanded={open}
            aria-controls={open ? panelId : undefined}
            onClick={() => onOpenChange(!open)}
          >
            {icon ?? (settings ? <Settings aria-hidden="true" /> : <ChevronDown aria-hidden="true" />)}
          </button>
        </Tooltip>
      )}
      {open && (
        <div
          ref={panelRef}
          id={panelId}
          className="call-settings-panel"
          popover="manual"
          role="group"
          aria-label={`${label} panel`}
          tabIndex={-1}
        >
          {children}
        </div>
      )}
    </div>
  );
}

function AudioOutput({
  stream,
  muted,
  name,
  output,
  volume,
}: {
  stream: MediaStream;
  muted: boolean;
  name: string;
  output: string;
  volume: number;
}) {
  const ref = useRef<HTMLAudioElement>(null);
  const gainRef = useRef<GainNode | null>(null);
  const contextRef = useRef<AudioContext | null>(null);
  const volumeRef = useRef(volume);
  volumeRef.current = volume;
  // Direct <audio srcObject> playback avoids an extra 48 kHz Web Audio graph and
  // dummy sink element for every remote speaker at <= 100% volume on desktop.
  // Only engage GainNode when boosting above 100% or adjusting volume on iOS
  // WebKit where HTMLAudioElement.volume is read-only.
  const needsWebAudio = volume > 100 || (appleMobileWebKit() && volume !== 100);
  const [blocked, setBlocked] = useState(false);
  const [deviceError, setDeviceError] = useState(false);
  useEffect(() => {
    const key = {};
    setPlaybackBlocked(key, blocked);
    return () => setPlaybackBlocked(key, false);
  }, [blocked]);
  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    let cancelled = false;
    const currentVolume = volumeRef.current;
    if (!needsWebAudio) {
      element.srcObject = stream;
      element.volume = Math.min(currentVolume / 100, 1);
      void element
        .play()
        .then(() => {
          if (!cancelled) setBlocked(false);
        })
        .catch((error: unknown) => {
          if (cancelled || (error instanceof DOMException && error.name === "AbortError")) return;
          setBlocked(true);
        });
      return () => {
        cancelled = true;
        element.srcObject = null;
      };
    }
    // Chromium delivers silence from a remote WebRTC stream into Web Audio unless
    // that stream is also attached to a media element. This muted sink never plays.
    const sink = new Audio();
    sink.muted = true;
    sink.srcObject = stream;
    void sink.play().catch(() => undefined);
    let context: AudioContext | undefined;
    let source: MediaStreamAudioSourceNode | undefined;
    let gain: GainNode | undefined;
    let destination: MediaStreamAudioDestinationNode | undefined;
    try {
      context = acquireAudioContext();
      source = context.createMediaStreamSource(stream);
      gain = context.createGain();
      destination = context.createMediaStreamDestination();
      source.connect(gain).connect(destination);
      gain.gain.value = currentVolume / 100;
      gainRef.current = gain;
      contextRef.current = context;
      element.srcObject = destination.stream;
      void Promise.all([context.resume(), element.play()])
        .then(() => {
          if (!cancelled) setBlocked(false);
        })
        .catch((error: unknown) => {
          if (cancelled || (error instanceof DOMException && error.name === "AbortError")) return;
          setBlocked(true);
        });
    } catch {
      source?.disconnect();
      gain?.disconnect();
      destination?.stream.getTracks().forEach((track) => track.stop());
      if (context) releaseAudioContext(context);
      context = undefined;
      element.srcObject = stream;
      element.volume = Math.min(currentVolume / 100, 1);
      void element
        .play()
        .then(() => {
          if (!cancelled) setBlocked(false);
        })
        .catch((error: unknown) => {
          if (cancelled || (error instanceof DOMException && error.name === "AbortError")) return;
          setBlocked(true);
        });
    }
    return () => {
      cancelled = true;
      element.srcObject = null;
      sink.pause();
      sink.srcObject = null;
      source?.disconnect();
      gain?.disconnect();
      destination?.stream.getTracks().forEach((track) => track.stop());
      gainRef.current = null;
      contextRef.current = null;
      if (context) releaseAudioContext(context);
    };
  }, [stream, needsWebAudio]);
  useEffect(() => {
    const gain = gainRef.current;
    if (gain) gain.gain.setValueAtTime(volume / 100, gain.context.currentTime);
    else if (ref.current) ref.current.volume = Math.min(volume / 100, 1);
  }, [volume]);
  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    let current = true;
    void routeOutput(element, output).then((routed) => {
      if (current) setDeviceError(!routed);
    });
    return () => {
      current = false;
    };
  }, [output]);
  return (
    <>
      <audio ref={ref} autoPlay muted={muted} />
      {blocked && (
        <button
          type="button"
          className="voice-button audio-unblock"
          onClick={() =>
            void Promise.all([contextRef.current?.resume(), ref.current?.play()])
              .then(() => setBlocked(false))
              .catch(() => setBlocked(true))
          }
        >
          <Volume2 aria-hidden="true" />
          Play {name} audio
        </button>
      )}
      {deviceError && (
        <p className="call-error" role="alert">
          Audio output unavailable; choose another device.
        </p>
      )}
    </>
  );
}

/**
 * Voice for one channel row: a quiet "N in voice" mark while people talk there,
 * and the one-click join button (revealed on hover for fine pointers, always shown
 * on quiet rows for touch). A live row grows into a card around its line: your
 * call (faces, mute, deafen and Leave) or another room (faces, names and Join).
 */
export interface VoiceSlot {
  live: ReactNode;
  join: ReactNode;
  /** Set while the row is a card: your call, or a room with people in voice. */
  card?: "call" | "room";
  /** Wraps the row's line, always in the same element so the line survives becoming a card. */
  frame: (line: ReactNode) => ReactNode;
}

interface CallProps {
  channel?: {
    id: string;
    name: string;
    spaceName: string;
    spaceId?: string;
    demo?: boolean;
    direct?: boolean;
    directPeerId?: string;
    directPeer?: AvatarPerson & {
      id?: string;
      username?: string;
      displayName?: string;
      admin?: boolean;
      team?: boolean;
    };
    /** A group DM's members, for its header picture. */
    directGroup?: { members: (AvatarPerson & { id: string; displayName: string })[] };
    /** A DM with the Caper account: messages go to the feedback team. */
    team?: boolean;
    /** A DM that can hold a call: accepted, not your notes, and not blocked. */
    callable?: boolean;
    joined?: boolean;
    /** A feedback team member taking part without having joined. */
    visitor?: boolean;
    /** The viewer's channel permissions for messages; absent allows everything. */
    access?: MessageAccess;
  };
  /**
   * Shown in place of the conversation when no channel is open (a space with no
   * joined channel). The room stays mounted, so voice in another channel keeps
   * playing with its dock; like a DM, this view has no voice of its own.
   */
  stage?: ReactNode;
  /** The space being viewed when `stage` replaces its conversation. */
  space?: { id: string; name: string; demo?: boolean };
  initialDirectUnread?: { readSeq: string; lastSeq: string };
  onReadCursor?: (seq: string) => void;
  onMarkUnread?: (seq: string) => Promise<void>;
  channelActions?: ReactNode;
  /** Extra items for the phone header menu, where wide-header actions move. */
  headerMenuItems?: ReactNode;
  /** Opens message/media search from the channel header bar. */
  onOpenSearch?: () => void;
  /** Preloads the search dialog chunk on hover/focus of the search trigger. */
  onPrefetchSearch?: () => void;
  searchOpen?: boolean;
  /** Opens a group DM's settings from the wide header; phones use `headerMenuItems`. */
  onGroupSettings?: () => void;
  membersPanel?: (onClose: () => void) => ReactNode;
  spaceRail?: ReactNode | ((connectedSpaceId: string | undefined) => ReactNode);
  /** Account-wide entries (Notifications, Feedback) atop the account bar, which grows upward. */
  accountShortcuts?: ReactNode;
  /** Channels in the current space, whose voice shows on their rows. */
  voiceChannels?: Array<{
    id: string;
    name: string;
    private?: boolean;
    /** False without the Connect permission: its Join is disabled. */
    connect?: boolean;
    /** False without the Speak permission: the call stays muted. */
    speak?: boolean;
    /** False without the Stream permission: no Share screen. */
    stream?: boolean;
  }>;
  /**
   * Channel list. As a function it receives voiceFor, for each row's voice mark, join
   * button and live card, and the cards for voice without a row here (your call in
   * another space, a visited room) to place above the channels.
   */
  channelNavigation?:
    | ReactNode
    | ((voiceFor: (channelId: string) => VoiceSlot | null, liveNow: ReactNode) => ReactNode);
  /** Opens a channel's conversation from its live card, in any space. */
  onOpenChannel?: (spaceId: string | undefined, channelId: string) => void;
  navigationOpen?: boolean;
  onNavigationToggle?: () => void;
  /** Sets Browse at once; swipes on phones animate it themselves. */
  onNavigationChange?: (open: boolean) => void;
  initialAccount?: Account;
  initialHistory?: GeneralChatHistory;
  initialHistoryError?: string;
  onHistoryChange?: (history: GeneralChatHistory) => void;
  /** Rendered inside another page (the homepage window) rather than as the page itself. */
  embedded?: boolean;
  /**
   * False until the visitor engages with an embedded room. Until then the room
   * stays read-only: no guest chat session, microphone model downloads, or sounds.
   */
  engaged?: boolean;
  /** A covering inbox must not mark the conversation underneath as read. */
  chatReadActive?: boolean;
  onChatOnlineChange?: (online: boolean) => void;
  /** People the composer's `@` can suggest; undefined until loaded. */
  mentionMembers?: MentionCandidate[];
  /** Profile-card lookup for mention pills, most specific first. */
  mentionDirectory?: MentionCandidate[];
  /** Opens (or starts) a DM from a mention's profile card. */
  onMessagePerson?: (username: string) => Promise<void>;
  profileSpaces?: (personId: string) => Space[];
  onOpenForward?: (message: GeneralChatHistory["messages"][number]) => Promise<boolean>;
  focusMessage?: FocusTarget;
  /** Also open the focused message's own thread (a feedback report's replies live there). */
  focusThread?: boolean;
  /** After the viewer's message is accepted. */
  onSent?: () => void;
  /** A notice above the composer, such as a DM request still waiting. */
  composerBanner?: ReactNode;
  /** Offers "Block" in message actions; the caller confirms. */
  onBlockAuthor?: (author: ChatAuthor) => void;
  /** An answered incoming call: joins this DM's call once it is the open conversation. */
  answerCall?: { id: string; at: number };
  /** The conversation your call is in, as it changes, and its space; undefined when not in one. */
  onCallChange?: (channelId: string | undefined, spaceId: string | undefined) => void;
  /** Shown in a solo space's empty channel so creators can invite friends in one click. */
  onInvitePeople?: () => void;
}

export default function Call({
  channel,
  stage,
  space,
  initialDirectUnread,
  onReadCursor,
  onMarkUnread,
  channelActions,
  headerMenuItems,
  onOpenSearch,
  onPrefetchSearch,
  searchOpen,
  onGroupSettings,
  voiceChannels,
  spaceRail,
  accountShortcuts,
  channelNavigation,
  onOpenChannel,
  membersPanel,
  navigationOpen = false,
  onNavigationToggle,
  onNavigationChange,
  initialAccount,
  initialHistory,
  initialHistoryError,
  onHistoryChange,
  embedded = false,
  engaged = true,
  chatReadActive = true,
  onChatOnlineChange,
  mentionMembers,
  mentionDirectory,
  onMessagePerson,
  profileSpaces,
  onOpenForward,
  focusMessage,
  focusThread,
  onSent,
  composerBanner,
  onBlockAuthor,
  answerCall,
  onCallChange,
  onInvitePeople,
}: CallProps = {}) {
  const voiceSendOnStop = useSyncExternalStore(subscribeVoiceSendOnStop, getVoiceSendOnStop, () => false);
  const [state, setState] = useState(initialState);
  const [name, setName] = useState(initialAccount?.displayName ?? "");
  const [loadedAccount, setAccount] = useState<Account | null>(initialAccount ?? null);
  const rememberedAccount = useSyncExternalStore(subscribeAccount, getRememberedAccount, () => undefined);
  const account = rememberedAccount ?? loadedAccount;
  // A display name saved elsewhere (another device, via a live profile update) renames you here too.
  useEffect(() => {
    if (rememberedAccount?.displayName) setName(rememberedAccount.displayName);
  }, [rememberedAccount?.displayName]);
  const [chatAuthor, setChatAuthor] = useState<ChatAuthor>();
  const [identityReady, setIdentityReady] = useState(!!initialAccount);
  const [availability, setAvailability] = useState<Record<string, boolean>>({});
  const [audioPanel, setAudioPanel] = useState<"connection">();
  const [audioMenu, setAudioMenu] = useState<"input" | "output" | "profile">();
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("account");
  const settingsDialog = useRef<HTMLDialogElement>(null);
  const stopVoiceMonitor = () => {
    ++actionGeneration.current;
    setActionPending(false);
    setActionError(undefined);
    clientRef.current?.stopLocalMicTest();
    if (state.monitoring) void act(() => clientRef.current!.setMonitoring(false));
  };
  const closeSettings = () => {
    if (state.monitorStream || state.monitoring) stopVoiceMonitor();
    setSettingsOpen(false);
  };
  const settingsBackdrop = useBackdropDismiss(closeSettings);
  const doNotDisturb = useDoNotDisturb();
  const ownStatus = useOwnStatus();
  const [whatsNewOpen, setWhatsNewOpen] = useState(false);
  const audioMenuRef = useRef<HTMLDivElement>(null);
  const audioDialog = useRef<HTMLDialogElement>(null);
  const audioReturnFocus = useRef<HTMLElement | null>(null);
  const [profileOpen, setProfileOpen] = useState(false);
  const profileDialog = useRef<HTMLDialogElement>(null);
  const profileForm = useRef<ProfileFormHandle>(null);
  // Before the form's code arrives there is nothing unsaved to confirm.
  const closeProfile = () =>
    profileForm.current ? profileForm.current.requestClose(() => setProfileOpen(false)) : setProfileOpen(false);
  const profileBackdrop = useBackdropDismiss(closeProfile);
  // Your own profile card in chat or the member list opens this dialog too.
  useEffect(() => (account ? hostProfileEditor(() => setProfileOpen(true)) : undefined), [!!account]);
  const [devices, setDevices] = useState<MediaDeviceInfo[]>([]);
  const [deviceId, setDeviceId] = useState("");
  // In a call the client decides: it falls back to the system default when its input is lost.
  useEffect(() => {
    if (state.phase === "connected") setDeviceId(state.microphoneDeviceId ?? "");
  }, [state.phase, state.microphoneDeviceId]);
  const [output, setOutput] = useState("");
  const [outputVolume, setOutputVolume] = useState(100);
  // Browser capability, so it is read after hydration to match server markup.
  const [outputSelectable, setOutputSelectable] = useState(false);
  useEffect(
    () => setOutputSelectable(typeof HTMLMediaElement !== "undefined" && "setSinkId" in HTMLMediaElement.prototype),
    [],
  );
  const initialNarrow =
    typeof window !== "undefined" && typeof window.matchMedia === "function"
      ? window.matchMedia("(max-width: 760px)").matches
      : false;
  const [membersVisible, setMembersVisible] = useState(!initialNarrow);
  const wideMembersVisible = useRef(true);
  const [narrow, setNarrow] = useState(initialNarrow);
  // A thread takes the member column's place: opening one hides the member list, and
  // closing it brings the list back unless the reader showed or hid it meanwhile.
  const membersForThread = useRef({ narrow, visible: membersVisible, hidden: false });
  membersForThread.current.narrow = narrow;
  membersForThread.current.visible = membersVisible;
  const threadChange = useCallback((open: boolean) => {
    const current = membersForThread.current;
    if (open && !current.narrow && current.visible) {
      current.hidden = true;
      setMembersVisible(false);
    } else if (!open && current.hidden) {
      current.hidden = false;
      if (!current.narrow) setMembersVisible(wideMembersVisible.current);
    }
  }, []);
  useEffect(() => {
    const media = window.matchMedia("(max-width: 760px)");
    // Phone layouts start, and narrowing windows return, with the conversation instead of
    // the wide member column reappearing as a drawer over it; widening restores the column.
    const update = () => {
      setNarrow(media.matches);
      setMembersVisible(media.matches || membersForThread.current.hidden ? false : wideMembersVisible.current);
      if (media.matches) setAudioMenu((menu) => (menu === "profile" ? menu : undefined));
    };
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
  // Phones show the conversation without the sidebar, so voice errors move into it.
  // A phone showing the conversation, with Browse hidden behind it.
  const phoneReading = narrow && !navigationOpen && !!onNavigationToggle;
  const inlineVoiceError = phoneReading;
  const roomRef = useRef<HTMLElement>(null);
  const browsing = narrow && navigationOpen && !!onNavigationToggle;
  const members = useMembersDrawer(roomRef, narrow && !navigationOpen && !!membersPanel, membersVisible, (open) => {
    if (!narrow) wideMembersVisible.current = open;
    membersForThread.current.hidden = false;
    setMembersVisible(open);
  });
  // Like desktop: Members sit beside the conversation while it keeps 320px,
  // otherwise they float over its right edge below the header.
  const [membersBeside, setMembersBeside] = useState<boolean>();
  const [hideOwnSharePreview, setHideOwnSharePreview] = useState(false);
  // Wider layouts slide the member column in from the room's right edge with the
  // phone drawer's timing: a negative right margin hides it, so the conversation
  // narrows as it arrives instead of jumping, and the list never squeezes.
  // Closing slides it back out before it unmounts.
  const [membersLeaving, setMembersLeaving] = useState(false);
  const [membersBefore, setMembersBefore] = useState(membersVisible);
  if (membersBefore !== membersVisible) {
    setMembersBefore(membersVisible);
    setMembersLeaving(
      !membersVisible && !narrow && !!membersPanel && !matchMedia("(prefers-reduced-motion: reduce)").matches,
    );
  }
  const membersSlide = useRef<Animation>(undefined);
  const membersSlid = useRef(membersVisible);
  useLayoutEffect(() => {
    if (membersSlid.current === membersVisible) return;
    membersSlid.current = membersVisible;
    const panel = roomRef.current?.querySelector<HTMLElement>(":scope > .space-member-presence");
    const running = membersSlide.current;
    membersSlide.current = undefined;
    if (!panel || narrow || matchMedia("(prefers-reduced-motion: reduce)").matches) return running?.cancel();
    const hidden = -panel.offsetWidth;
    // A reversal carries on from where the running slide has got to.
    const from = running ? parseFloat(getComputedStyle(panel).marginRight) : membersVisible ? hidden : 0;
    running?.cancel();
    const to = membersVisible ? 0 : hidden;
    panel.inert = !membersVisible;
    const slide = panel.animate([{ marginRight: `${from}px` }, { marginRight: `${to}px` }], {
      ...TAP,
      duration: Math.max(160, (TAP.duration * Math.abs(to - from)) / -hidden),
      fill: "forwards",
    });
    membersSlide.current = slide;
    slide.finished.then(
      () => {
        if (membersSlide.current !== slide) return;
        membersSlide.current = undefined;
        if (membersVisible) slide.cancel();
        else setMembersLeaving(false);
      },
      () => {},
    );
  }, [membersVisible]);
  const membersShown = (membersVisible || members.closing || membersLeaving) && !!membersPanel;
  useLayoutEffect(() => {
    const room = roomRef.current;
    if (!room || !membersShown || narrow) return setMembersBeside(undefined);
    const measure = () => {
      const stage = room.querySelector(":scope > .stage");
      // From the stage's left edge, so the members column never changes the answer.
      if (stage) setMembersBeside(room.getBoundingClientRect().right - stage.getBoundingClientRect().left >= 540);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(room);
    const sidebar = room.querySelector(":scope > .people-panel");
    if (sidebar) observer.observe(sidebar);
    return () => observer.disconnect();
  }, [membersShown, narrow]);
  // Like the other overlays, Escape closes the phone member drawer and returns
  // focus to the conversation title that opens it.
  const closeMembers = useRef(members.change);
  closeMembers.current = members.change;
  const handleCloseMembers = useCallback(() => closeMembers.current(false), []);
  useEffect(() => {
    if (!narrow || !membersVisible) return;
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      // A profile card or dialog opened from the list closes first.
      if (event.target instanceof Element && event.target.closest('dialog, [role="dialog"]')) return;
      event.preventDefault();
      closeMembers.current(false);
      roomRef.current?.querySelector<HTMLElement>(".chat-title-menu > summary")?.focus();
    };
    document.addEventListener("keydown", escape);
    return () => document.removeEventListener("keydown", escape);
  }, [narrow, membersVisible]);
  // The drawer owns touches until it has fully slid away.
  const navigationSwipe = useBrowseSwipe(
    narrow && !membersVisible && !members.closing,
    navigationOpen,
    onNavigationChange,
  );
  const [selfPresence, setSelfPresence] = useState<PresenceStatus>();
  const [localPresence, setLocalPresence] = useState<PresenceStatus>("offline");
  const [presenceLive, setPresenceLive] = useState(false);
  const [actionError, setActionError] = useState<string>();
  const [actionPending, setActionPending] = useState(false);
  const actionGeneration = useRef(0);
  const [speakingStore] = useState(() => new SpeakingStore());
  const [participantVolumes, setParticipantVolumes] = useState<Record<string, number>>({});
  const [mutedParticipants, setMutedParticipants] = useState<Set<string>>(() => new Set());
  const [volumeParticipant, setVolumeParticipant] = useState<string>();
  const volumeMenuRef = useRef<HTMLLIElement>(null);
  // Your call card's full list of people (with per-person audio), opened by a
  // right-click or long press on its faces; a plain press opens the call's chat.
  const [everyoneOpen, setEveryoneOpen] = useState(false);
  // Your call's card lists everyone inline, each with their volume under their name.
  const [cardExpanded, setCardExpanded] = useState(false);
  const everyoneRef = useRef<HTMLDivElement>(null);
  const [publicParticipants, setPublicParticipants] = useState<Record<string, PublicPresence>>({});
  const [channelRosters, setChannelRosters] = useState<Record<string, PublicPresence>>({});
  const [voiceChannel, setVoiceChannel] = useState(channel);
  const clientRef = useRef<PublicCallClient | undefined>(undefined);
  const spaceId = channel?.spaceId ?? space?.id;
  const demo = channel?.demo ?? space?.demo;
  // A DM's voice is its call. Other DMs (requests, notes, blocked) and a space
  // without a joined channel have no voice of their own; the space's joined
  // channels still do.
  const voiceless = (!!channel?.direct && !channel.callable) || stage !== undefined;
  const mediaChannelId = voiceless ? voiceChannels?.[0]?.id : channel?.id;
  const mediaRoot =
    mediaChannelId && !demo ? `/api/channels/${encodeURIComponent(mediaChannelId)}/media` : "/api/media";
  const channelJoined = channel?.joined !== false;
  const voiceJoined = voiceless ? !!voiceChannels?.length : channelJoined;
  const [accountVoiceEnabled, setAccountVoiceEnabled] = useState<{ accountId: string; enabled: boolean }>();
  const knownVoice =
    !demo && account?.id && accountVoiceEnabled?.accountId === account.id ? accountVoiceEnabled.enabled : undefined;
  const available = voiceJoined ? (availability[mediaRoot] ?? knownVoice) : false;
  const clientRoot = useRef(mediaRoot);
  const rootFor = (channelId?: string) =>
    !channelId || demo ? "/api/media" : `/api/channels/${encodeURIComponent(channelId)}/media`;
  const createClient = (root = mediaRoot) => {
    const client = new PublicCallClient((next) => {
      if (clientRef.current === client) setState(next);
    }, root);
    clientRef.current = client;
    clientRoot.current = root;
    return client;
  };
  if (!clientRef.current && typeof window !== "undefined") createClient();
  const connected = state.phase === "connected";
  // Live transport rates re-render the call each second only while shown.
  const diagnosticsShown = audioPanel === "connection";
  useEffect(() => {
    const client = clientRef.current;
    if (!diagnosticsShown || !client) return;
    client.watchDiagnostics(true);
    return () => client.watchDiagnostics(false);
  }, [diagnosticsShown, connected]);
  // Ctrl/Cmd+Shift+M mutes and Ctrl/Cmd+Shift+D deafens while in a call, from
  // anywhere on the page, as the buttons do. Set below once they are defined.
  const callKeys = useRef<{ mute: () => void; deafen: () => void }>(undefined);
  useEffect(() => {
    if (!connected) return;
    const keydown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || event.repeat || event.altKey || !event.shiftKey) return;
      if (!primaryModifier(event)) return;
      const key = event.code === "KeyM" ? "m" : event.code === "KeyD" ? "d" : event.key.toLowerCase();
      if (key !== "m" && key !== "d") return;
      event.preventDefault();
      if (key === "m") callKeys.current?.mute();
      else callKeys.current?.deafen();
    };
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  }, [connected]);
  const idle = state.phase === "idle" || state.phase === "failed" || state.phase === "leaving";
  // Closing or reloading the tab ends the call, so the browser asks first.
  useEffect(() => {
    if (idle) return;
    const warn = (event: BeforeUnloadEvent) => {
      event.preventDefault();
      // Browsers from before preventDefault counted (Chrome 118, Safari 16).
      event.returnValue = true;
    };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [idle]);
  const joinUnavailable = available !== true;
  const controlsDisabled = (!idle && !connected) || actionPending;
  // Keep the public roster until our own call reports its participants, so
  // joining (or failing to join) never empties the list for a moment.
  const publicRoster = idle || (state.phase === "joining" && !state.participants.length);
  const roster = publicRoster
    ? ((mediaChannelId ? channelRosters[mediaChannelId]?.participants : undefined) ??
      publicParticipants[mediaRoot]?.participants ??
      [])
    : state.participants;
  const identityName = account?.displayName || chatAuthor?.name || name;
  const accountPresence = !!account && !!spaceId && !demo;
  const focusedJoin = useRef<HTMLButtonElement | null>(null);
  useLayoutEffect(() => {
    if (
      connected &&
      focusedJoin.current &&
      !focusedJoin.current.isConnected &&
      document.activeElement === document.body
    ) {
      // The Join that was pressed is gone; Leave on your call card takes its place,
      // or on a phone reading the conversation (Browse hidden), the call's strip.
      const strip = phoneReading && document.querySelector<HTMLButtonElement>(".voice-strip button.voice-strip-open");
      (
        strip ||
        document.querySelector<HTMLButtonElement>(
          ".voice-drawer :is(.voice-leave, .voice-hangup), .live-call .voice-hangup",
        )
      )?.focus();
      focusedJoin.current = null;
    }
  }, [connected, voiceChannel?.id, phoneReading]);
  // The client reports an error only on the update where it happens, so keep
  // it until the next voice action or until it is dismissed.
  const [voiceError, setVoiceError] = useState<string>();
  useEffect(() => {
    if (state.error) setVoiceError(state.error);
  }, [state.error]);
  // Joining without a microphone explains itself until one opens.
  const listeningReason = useRef<string>(undefined);
  useEffect(() => {
    const previous = listeningReason.current;
    listeningReason.current = state.listeningReason;
    if (state.listeningReason) setVoiceError(state.listeningReason);
    else if (previous) setVoiceError((current) => (current === previous ? undefined : current));
  }, [state.listeningReason]);
  // Show "Connecting…" only if joining takes a moment; an immediate failure
  // (such as a denied microphone) should not flash it.
  const [joiningShown, setJoiningShown] = useState(false);
  useEffect(() => {
    if (state.phase !== "joining") {
      setJoiningShown(false);
      return;
    }
    const timer = setTimeout(() => setJoiningShown(true), 200);
    return () => clearTimeout(timer);
  }, [state.phase]);
  const pendingJoin = state.phase === "joining" && !joiningShown;
  // Chime as you join or leave, and as others come and go while you are in.
  const soundState = useRef<VoiceSoundState>(state);
  useEffect(() => {
    const sound = voiceSoundFor(soundState.current, state);
    soundState.current = state;
    if (sound) playVoiceSound(sound, output, outputVolume);
  }, [state, output, outputVolume]);
  const Root = embedded ? "div" : "main";

  const presenceAccount = useRef(account?.id);
  useEffect(() => {
    const accountChanged = presenceAccount.current !== account?.id;
    presenceAccount.current = account?.id;
    if (!account || !spaceId || demo) {
      setSelfPresence(undefined);
      setPresenceLive(false);
      return;
    }
    if (accountChanged) {
      setSelfPresence(undefined);
      setPresenceLive(false);
    }
    return watchAccountPresence(
      spaceId,
      [account.id],
      (members) => {
        setSelfPresence(members.find((member) => member.userId === account.id)?.status);
      },
      setPresenceLive,
    );
  }, [account?.id, spaceId, demo]);

  // The full list closes on Escape or an outside press, and whenever the call ends.
  useEffect(() => {
    if (!everyoneOpen) return;
    const dismiss = (event: PointerEvent) => {
      const target = event.target as Node;
      const panel = everyoneRef.current;
      // A press on the phone sheet's backdrop reaches the sheet itself, above its top edge.
      if (panel && target === panel && event.clientY < panel.getBoundingClientRect().top) {
        setEveryoneOpen(false);
        return;
      }
      if (panel?.contains(target)) return;
      setEveryoneOpen(false);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || volumeParticipant) return;
      event.preventDefault();
      setEveryoneOpen(false);
      document
        .querySelector<HTMLButtonElement>(
          ".voice-drawer :is(.voice-drawer-others, .voice-drawer-target), .live-call :is(.channel-select, .live-channel)",
        )
        ?.focus();
    };
    document.addEventListener("pointerdown", dismiss);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", dismiss);
      document.removeEventListener("keydown", escape);
    };
  }, [everyoneOpen, volumeParticipant]);
  useEffect(() => {
    if (idle) {
      setEveryoneOpen(false);
      setCardExpanded(false);
    }
  }, [idle]);

  useEffect(() => {
    if (!volumeParticipant) return;
    const dismiss = (event: PointerEvent | FocusEvent) => {
      if (!volumeMenuRef.current?.contains(event.target as Node)) setVolumeParticipant(undefined);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      volumeMenuRef.current?.querySelector<HTMLButtonElement>(".participant-menu-button")?.focus();
      setVolumeParticipant(undefined);
    };
    document.addEventListener("pointerdown", dismiss);
    document.addEventListener("focusin", dismiss);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", dismiss);
      document.removeEventListener("focusin", dismiss);
      document.removeEventListener("keydown", escape);
    };
  }, [volumeParticipant]);

  // Participant audio menus sit in the top layer beside their row, like the
  // footer's audio menus. Positioned inside the channel list, a menu near its
  // bottom was clipped (Mute cut off) with no way to scroll to it. A callback
  // ref, so a row that remounts (inline to pinned) places its new menu too.
  const placeVolumeMenu = useCallback((panel: HTMLDivElement | null) => {
    const anchor = panel?.parentElement;
    if (!panel || !anchor) return;
    if (typeof panel.showPopover === "function" && !panel.matches(":popover-open")) panel.showPopover();
    const position = () => {
      const viewport = window.visualViewport;
      const x = viewport?.offsetLeft ?? 0;
      const y = viewport?.offsetTop ?? 0;
      const width = viewport?.width ?? window.innerWidth;
      const height = viewport?.height ?? window.innerHeight;
      const edge = 8;
      const bounds = anchor.getBoundingClientRect();
      const box = panel.getBoundingClientRect();
      const below = y + height - bounds.bottom - edge;
      const above = bounds.top - y - edge;
      const up = box.height + 4 > below && above > below;
      panel.style.left = `${Math.max(x + edge, Math.min(bounds.right - 8 - box.width, x + width - box.width - edge))}px`;
      panel.style.top = `${Math.max(y + edge, Math.min(up ? bounds.top - 4 - box.height : bounds.bottom + 4, y + height - box.height - edge))}px`;
    };
    let frame = 0;
    const schedule = () => {
      if (!frame) {
        frame = requestAnimationFrame(() => {
          frame = 0;
          position();
        });
      }
    };
    position();
    const observer = new ResizeObserver(schedule);
    observer.observe(panel);
    observer.observe(anchor);
    window.addEventListener("resize", schedule);
    window.addEventListener("scroll", schedule, { capture: true, passive: true });
    window.visualViewport?.addEventListener("resize", schedule);
    window.visualViewport?.addEventListener("scroll", schedule);
    return () => {
      if (frame) cancelAnimationFrame(frame);
      observer.disconnect();
      window.removeEventListener("resize", schedule);
      window.removeEventListener("scroll", schedule, true);
      window.visualViewport?.removeEventListener("resize", schedule);
      window.visualViewport?.removeEventListener("scroll", schedule);
    };
  }, []);

  // Your call's full list opens beside the sidebar, level with the card, in the
  // top layer so the channel list never clips it. Phones show it as a bottom
  // sheet instead (CSS), so only wide layouts are positioned here.
  const placeEveryone = useCallback((panel: HTMLDivElement | null) => {
    everyoneRef.current = panel;
    const anchor = panel?.closest<HTMLElement>(".voice-drawer, .live-call");
    if (!panel || !anchor) return;
    if (typeof panel.showPopover === "function" && !panel.matches(":popover-open")) {
      panel.showPopover();
      // A person's audio menu opened with the list was shown first; lift it back above.
      panel.querySelectorAll<HTMLElement>(".participant-volume:popover-open").forEach((menu) => {
        menu.hidePopover();
        menu.showPopover();
      });
      // The list is a dialog: focus moves into it, onto that person's volume when a face
      // chose one (a frame later: the slider's thumb is hidden on its first commit).
      requestAnimationFrame(() => {
        if (!panel.isConnected || panel.contains(document.activeElement)) return;
        (
          panel.querySelector<HTMLElement>('.participant-volume [role="slider"]') ??
          panel.querySelector<HTMLElement>(".live-everyone-heading button")
        )?.focus({ preventScroll: true });
      });
    }
    const position = () => {
      if (window.matchMedia("(max-width: 760px)").matches) {
        panel.style.left = "";
        panel.style.top = "";
        return;
      }
      const edge = 8;
      const bounds = anchor.getBoundingClientRect();
      const box = panel.getBoundingClientRect();
      const sidebar = anchor.closest(".people-panel")?.getBoundingClientRect() ?? bounds;
      panel.style.left = `${Math.max(edge, Math.min(sidebar.right + edge, window.innerWidth - box.width - edge))}px`;
      panel.style.top = `${Math.max(edge, Math.min(bounds.top, window.innerHeight - box.height - edge))}px`;
    };
    let frame = 0;
    const schedule = () => {
      if (!frame) {
        frame = requestAnimationFrame(() => {
          frame = 0;
          position();
        });
      }
    };
    position();
    const observer = new ResizeObserver(schedule);
    observer.observe(panel);
    observer.observe(anchor);
    window.addEventListener("resize", schedule);
    window.addEventListener("scroll", schedule, { capture: true, passive: true });
    return () => {
      if (frame) cancelAnimationFrame(frame);
      observer.disconnect();
      window.removeEventListener("resize", schedule);
      window.removeEventListener("scroll", schedule, true);
    };
  }, []);

  useEffect(() => {
    let current = true;
    if (!initialAccount) {
      void import("unique-names-generator")
        .then(({ animals, colors, uniqueNamesGenerator }) => {
          if (current) {
            setName(
              (existing) =>
                existing || uniqueNamesGenerator({ dictionaries: [colors, animals], separator: " ", style: "capital" }),
            );
          }
        })
        .catch(() => undefined);
    }
    void (initialAccount ? Promise.resolve(initialAccount) : getAccount())
      .then((account) => {
        if (!current) return;
        setAccount(account);
        if (account?.displayName) setName(account.displayName);
      })
      .catch(() => undefined)
      .finally(() => {
        if (current) setIdentityReady(true);
      });
    const unload = () => clientRef.current?.leaveImmediately();
    window.addEventListener("pagehide", unload);
    return () => {
      current = false;
      window.removeEventListener("pagehide", unload);
      clientRef.current?.destroy();
    };
  }, []);

  // Server-side account flags such as debugEnabled can change while a tab stays
  // open. Re-read them when the visitor returns or opens User Settings, rather
  // than requiring a reload or a new login.
  const signedIn = !!account;
  useEffect(() => {
    if (!signedIn) return;
    let current = true;
    const refresh = () => {
      if (document.visibilityState !== "visible") return;
      void getAccount()
        .then((next) => {
          if (current && next) {
            setAccount((prev) => (prev && JSON.stringify(prev) === JSON.stringify(next) ? prev : next));
          }
        })
        .catch(() => undefined);
    };
    if (settingsOpen) refresh();
    document.addEventListener("visibilitychange", refresh);
    return () => {
      current = false;
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [signedIn, settingsOpen]);

  const availabilityRef = useRef(availability);
  availabilityRef.current = availability;
  useEffect(() => {
    if (!voiceJoined) return;
    if (availabilityRef.current[mediaRoot] === true) return;
    const controller = new AbortController();
    const accountId = account?.id;
    fetch(`${mediaRoot}/status`, {
      credentials: "same-origin",
      signal: AbortSignal.any([controller.signal, AbortSignal.timeout(10_000)]),
    })
      .then(async (response) => {
        if (!response.ok) return undefined;
        return (await response.json()) as { enabled: boolean };
      })
      .then((result) => {
        if (controller.signal.aborted || !result) return;
        setAvailability((previous) =>
          previous[mediaRoot] === result.enabled ? previous : { ...previous, [mediaRoot]: result.enabled },
        );
        if (!demo && accountId && result.enabled)
          setAccountVoiceEnabled((previous) =>
            previous?.accountId === accountId && previous.enabled ? previous : { accountId, enabled: true },
          );
      })
      .catch(() => {
        // Leave availability unchanged on transient network/deploy errors so
        // an existing known-enabled account is not locked out of voice.
      });
    return () => controller.abort();
  }, [mediaRoot, voiceJoined, demo, account?.id]);

  useEffect(() => {
    if (
      voiceChannel?.id &&
      voiceChannels &&
      !channel?.direct &&
      !voiceChannel.direct &&
      voiceChannel.spaceId === spaceId &&
      !voiceChannels.some((item) => item.id === voiceChannel.id)
    ) {
      // leave() also publishes the idle state; leaveImmediately() alone left the
      // dock showing "Voice connected" with a hang-up button that did nothing.
      void clientRef.current?.leave();
    }
  }, [voiceChannel?.id, voiceChannel?.spaceId, voiceChannels, spaceId, channel?.direct]);

  useEffect(
    () =>
      onCallChange?.(
        idle ? undefined : voiceChannel?.id,
        idle || voiceChannel?.direct ? undefined : voiceChannel?.spaceId,
      ),
    [onCallChange, idle, voiceChannel?.id, voiceChannel?.direct, voiceChannel?.spaceId],
  );

  useEffect(() => {
    // Download only; the model initializes when someone reaches for Join
    // (prepareJoin). Deferred for embedded rooms so homepage visitors who only
    // look do not fetch noise models.
    if (available === true && engaged) clientRef.current?.prefetchMicrophone();
  }, [available, engaged, mediaRoot]);

  const recentlyLeftRef = useRef<{ channelId: string; mediaRoot: string; selfIds: Set<string>; until: number } | null>(
    null,
  );
  const filterRecentlyLeft = (
    channelId: string | undefined,
    root: string | undefined,
    snapshot: PublicPresence,
  ): PublicPresence => {
    const left = recentlyLeftRef.current;
    if (!left) return snapshot;
    if (Date.now() >= left.until) {
      recentlyLeftRef.current = null;
      return snapshot;
    }
    const matchesChannel = (channelId && channelId === left.channelId) || (root && root === left.mediaRoot);
    if (!matchesChannel) return snapshot;
    const hasSelf = snapshot.participants.some((p) => left.selfIds.has(p.id));
    if (!hasSelf) {
      recentlyLeftRef.current = null;
      return snapshot;
    }
    const participants = snapshot.participants.filter((p) => !left.selfIds.has(p.id));
    return participants.length === 0 ? { participants: [] } : { ...snapshot, participants };
  };

  // Who is in voice in each of the space's channels, so people can see where
  // others are and join them. One spectator subscription per channel, capped
  // to stay within the gateway's per-connection subscription limit.
  const watchedChannels = demo
    ? ""
    : (voiceChannels ?? [])
        .slice(0, MAX_WATCHED_CHANNELS)
        .map((item) => item.id)
        .join(",");
  const watchedActiveChannel = !!mediaChannelId && !demo && watchedChannels.split(",").includes(mediaChannelId);
  useEffect(() => {
    setPublicParticipants((previous) => {
      const keys = Object.keys(previous);
      if (keys.length <= 1 && (keys.length === 0 || keys[0] === mediaRoot)) return previous;
      return mediaRoot in previous ? { [mediaRoot]: previous[mediaRoot] } : {};
    });
    if (!idle || available !== true || watchedActiveChannel) return;
    return watchPresence(
      (snapshot) =>
        setPublicParticipants((previous) =>
          withPublicPresence(previous, mediaRoot, filterRecentlyLeft(channel?.id, mediaRoot, snapshot)),
        ),
      (online) => {
        if (!online)
          setPublicParticipants((previous) => withPublicPresence(previous, mediaRoot, EMPTY_PUBLIC_PRESENCE));
      },
      mediaRoot,
    );
  }, [idle, available, mediaRoot, channel?.id, watchedActiveChannel]);

  const mediaChannelIdRef = useRef(mediaChannelId);
  mediaChannelIdRef.current = mediaChannelId;

  useEffect(() => {
    if (!watchedChannels || available !== true) return;
    const watchedList = watchedChannels.split(",");
    const watchedSet = new Set(watchedList);
    const activeMediaId = mediaChannelIdRef.current;
    setChannelRosters((previous) => {
      let pruned = false;
      for (const key of Object.keys(previous)) {
        if (!watchedSet.has(key) && key !== activeMediaId) {
          pruned = true;
          break;
        }
      }
      if (!pruned) return previous;
      const next: Record<string, PublicPresence> = {};
      for (const [key, value] of Object.entries(previous)) {
        if (watchedSet.has(key) || key === activeMediaId) next[key] = value;
      }
      return next;
    });
    const stops = watchedList.map((id) =>
      watchPresence(
        (snapshot) =>
          setChannelRosters((previous) =>
            withPublicPresence(
              previous,
              id,
              filterRecentlyLeft(id, `/api/channels/${encodeURIComponent(id)}/media`, snapshot),
            ),
          ),
        (online) => {
          if (!online) setChannelRosters((previous) => withPublicPresence(previous, id, EMPTY_PUBLIC_PRESENCE));
        },
        `/api/channels/${encodeURIComponent(id)}/media`,
      ),
    );
    return () => stops.forEach((stop) => stop());
  }, [watchedChannels, available]);

  useEffect(() => {
    if (!navigator.mediaDevices) return;
    const update = () =>
      void navigator.mediaDevices
        .enumerateDevices()
        .then((next) => {
          setDevices(next);
          // A device the Default row stands for is still plugged in and pinnable.
          const ids = (kind: MediaDeviceKind) => ["", ...next.filter((d) => d.kind === kind).map((d) => d.deviceId)];
          const inputs = ids("audioinput");
          const outputs = ids("audiooutput");
          setDeviceId((current) => (inputs.includes(current) ? current : ""));
          // The client must stop asking for an unplugged input by its exact ID.
          clientRef.current?.microphoneDevicesChanged(inputs);
          setOutput((current) => (outputs.includes(current) ? current : ""));
        })
        .catch(() => setActionError("Device list unavailable. Use system settings."));
    update();
    navigator.mediaDevices.addEventListener("devicechange", update);
    return () => navigator.mediaDevices.removeEventListener("devicechange", update);
  }, [connected, state.monitorStream]);

  useEffect(() => {
    if (!audioMenu) return;
    const dismiss = (event: PointerEvent | FocusEvent) => {
      if (!audioMenuRef.current?.contains(event.target as Node)) setAudioMenu(undefined);
    };
    // A mouse-opened menu may not hold focus (Safari, Firefox on macOS), so its
    // own Escape handler never runs; close it from anywhere instead.
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || event.target instanceof HTMLSelectElement) return;
      event.preventDefault();
      setAudioMenu(undefined);
      audioMenuRef.current?.querySelector<HTMLButtonElement>(".call-settings-trigger, .account-profile")?.focus();
    };
    document.addEventListener("pointerdown", dismiss);
    document.addEventListener("focusin", dismiss);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", dismiss);
      document.removeEventListener("focusin", dismiss);
      document.removeEventListener("keydown", escape);
    };
  }, [audioMenu]);

  useEffect(() => {
    if (audioPanel) {
      // The menu item becomes hidden when the dialog takes focus. Return to
      // its visible disclosure, rather than the browser's hidden opener. Audio
      // test disables its own item as it starts, which already moved focus to
      // the body, so fall back to the menu that is still open.
      audioReturnFocus.current =
        (document.activeElement?.closest(".call-settings") ?? audioMenuRef.current)?.querySelector<HTMLElement>(
          ".call-settings-trigger",
        ) ?? null;
      audioDialog.current?.showModal();
    } else {
      audioDialog.current?.close();
      audioReturnFocus.current?.focus();
      audioReturnFocus.current = null;
    }
  }, [audioPanel]);

  const act = async (operation: () => Promise<unknown>, success?: () => void) => {
    const generation = ++actionGeneration.current;
    setActionError(undefined);
    setActionPending(true);
    try {
      await operation();
      if (generation === actionGeneration.current) success?.();
    } catch (error) {
      if (generation === actionGeneration.current)
        setActionError(error instanceof Error ? error.message : "That action did not work.");
    } finally {
      if (generation === actionGeneration.current) setActionPending(false);
    }
  };
  const leave = () => {
    haptics.tap();
    setVoiceError(undefined);
    const leavingChannelId = voiceChannel?.id ?? channel?.id;
    const leavingRoot = voiceChannel?.id ? `/api/channels/${encodeURIComponent(voiceChannel.id)}/media` : mediaRoot;
    const selfIds = new Set([state.selfId, account?.id].filter((id): id is string => Boolean(id)));
    if (leavingChannelId && selfIds.size > 0) {
      recentlyLeftRef.current = {
        channelId: leavingChannelId,
        mediaRoot: leavingRoot,
        selfIds,
        until: Date.now() + 2500,
      };
      setChannelRosters((previous) => {
        const current = previous[leavingChannelId];
        if (!current) return previous;
        const participants = current.participants.filter((p) => !selfIds.has(p.id));
        if (participants.length === current.participants.length) return previous;
        return {
          ...previous,
          [leavingChannelId]: participants.length === 0 ? EMPTY_PUBLIC_PRESENCE : { ...current, participants },
        };
      });
      setPublicParticipants((previous) => {
        const current = previous[leavingRoot];
        if (!current) return previous;
        const participants = current.participants.filter((p) => !selfIds.has(p.id));
        if (participants.length === current.participants.length) return previous;
        return {
          ...previous,
          [leavingRoot]: participants.length === 0 ? EMPTY_PUBLIC_PRESENCE : { ...current, participants },
        };
      });
    }
    void act(() => clientRef.current!.leave());
  };
  // Without Speak in your call's channel, you stay muted.
  const speakDenied = !idle && voiceChannels?.find((item) => item.id === voiceChannel?.id)?.speak === false;
  const muteLocked = state.monitoring || (speakDenied && state.muted);
  const muteTooltip = state.monitoring
    ? "Stop mic test to change mute"
    : speakDenied && state.muted
      ? "You don’t have permission to speak in this channel"
      : state.listening
        ? "Listening only · Unmute to use your microphone"
        : state.muted
          ? "Unmute"
          : "Mute";
  // Speak revoked mid-call (or undeafening restoring a talking state) mutes again.
  useEffect(() => {
    if (speakDenied && connected && !state.muted) void clientRef.current?.setMuted(true).catch(() => undefined);
  }, [speakDenied, connected, state.muted]);
  const toggleMute = () => {
    if (muteLocked) return;
    haptics.tap();
    const muted = !state.muted;
    setActionError(undefined);
    void clientRef
      .current!.setMuted(muted)
      .catch((error) => setActionError(error instanceof Error ? error.message : "Mute state could not be shared."));
  };
  const toggleDeafen = () => {
    if (state.monitoring) return;
    haptics.tap();
    const deafened = !state.deafened;
    setActionError(undefined);
    void clientRef
      .current!.setDeafened(deafened)
      .catch((error) => setActionError(error instanceof Error ? error.message : "Deafen state could not be shared."));
  };
  callKeys.current = { mute: toggleMute, deafen: toggleDeafen };
  const closeAudioPanel = () => {
    setAudioPanel(undefined);
  };
  const joinBlocked = !identityReady || state.phase === "leaving" || available !== true || actionPending;
  /** Connect is a channel permission; channels this view doesn't list are allowed. */
  const canConnect = (channelId?: string) => voiceChannels?.find((item) => item.id === channelId)?.connect !== false;
  /** Join (or switch voice to) any listed channel without leaving the one being read. */
  const joinChannel = (channelId?: string) => {
    if (voiceless && (!channelId || channelId === channel?.id)) return;
    const voiceName = voiceChannels?.find((item) => item.id === channelId)?.name ?? "voice";
    const target =
      channelId === channel?.id
        ? channel
        : channel && channelId
          ? { ...channel, id: channelId, name: voiceName, direct: false }
          : space && channelId
            ? { id: channelId, name: voiceName, spaceName: space.name, spaceId: space.id, demo: space.demo }
            : channel;
    const root = channelId === channel?.id ? mediaRoot : rootFor(channelId);
    if (joinBlocked || !canConnect(channelId) || (!idle && clientRoot.current === root)) return;
    haptics.tap();
    setActionError(undefined);
    setVoiceError(undefined);
    if (clientRoot.current !== root || !idle) {
      const previous = clientRef.current!;
      const preparedNoise = previous.detachPreparedNoise();
      previous.destroy();
      const client = createClient(root);
      client.copyAudioPreferencesFrom(previous);
      client.adoptPreparedNoise(preparedNoise);
    }
    setVoiceChannel(target);
    // Without Speak, join muted rather than opening and then muting the microphone.
    if (voiceChannels?.find((item) => item.id === channelId)?.speak === false)
      void clientRef.current!.setMuted(true).catch(() => undefined);
    const startedAt =
      (channelId ? channelRosters[channelId]?.sessionStartedAt : undefined) ??
      publicParticipants[root]?.sessionStartedAt;
    void clientRef.current!.join(identityName.trim(), deviceId, startedAt);
  };
  /** Signed-in members: create the provider session as the pointer or focus reaches Join. */
  const prepareChannel = (channelId?: string) => {
    const root = channelId === channel?.id ? mediaRoot : rootFor(channelId);
    if (!signedIn || demo || !idle || available !== true || joinBlocked || (!idle && clientRoot.current === root))
      return;
    if (hasWarmVoice()) return; // Join will use the connected pair instead.
    prepareVoiceJoin(root);
  };
  // Signed-in members keep a connected session pair ready while voice is idle,
  // including in the live demo. Anonymous visitors do not provision sessions.
  const keepWarm = signedIn && identityReady && available === true && idle;
  useEffect(() => {
    if (!keepWarm) {
      stopVoiceWarm();
      return;
    }
    keepVoiceWarm(mediaRoot);
  }, [keepWarm, mediaRoot]);
  useEffect(() => () => stopVoiceWarm(), []);
  /** The pointer or focus is on Join itself: also initialize the noise model.
   * It holds about 60 MB, so it is not kept while nobody is joining. */
  const prepareJoin = (channelId?: string) => {
    if (available === true && engaged) clientRef.current?.prepareMicrophone();
    prepareChannel(channelId);
  };
  const prepareRef = useRef(prepareChannel);
  prepareRef.current = prepareChannel;
  // Start preparing as the pointer approaches a Join button, not only on hover.
  // One listener, at most one geometry check per frame, and only while signed in and idle.
  useEffect(() => {
    if (!signedIn || demo || !idle || available !== true) return;
    let frame = 0,
      timer = 0,
      lastCheck = 0,
      x = 0,
      y = 0,
      panelLeft = 0,
      panelRight = 0,
      hasPanel = false;
    const panel = document.querySelector<HTMLElement>(".people-panel");
    const measurePanel = () => {
      if (!panel) {
        hasPanel = false;
        return;
      }
      const box = panel.getBoundingClientRect();
      hasPanel = box.width > 0 && box.height > 0;
      panelLeft = box.left;
      panelRight = box.right;
    };
    measurePanel();
    const observer = panel && typeof ResizeObserver !== "undefined" ? new ResizeObserver(measurePanel) : null;
    observer?.observe(panel!);
    const check = () => {
      frame = 0;
      lastCheck = performance.now();
      if (hasWarmVoice()) return;
      for (const button of document.querySelectorAll<HTMLElement>(
        '.channel-join[data-channel][aria-disabled="false"]:not([data-connected])',
      )) {
        const box = button.getBoundingClientRect();
        if (!box.width || !box.height) continue;
        const dx = Math.max(box.left - x, 0, x - box.right);
        const dy = Math.max(box.top - y, 0, y - box.bottom);
        if (dx * dx + dy * dy <= JOIN_PREPARE_RADIUS * JOIN_PREPARE_RADIUS)
          prepareRef.current(button.dataset.channel || undefined);
      }
    };
    const move = (event: PointerEvent) => {
      if (event.pointerType === "touch" || hasWarmVoice()) return; // Touch has no approach; warm voice needs no prepare.
      x = event.clientX;
      y = event.clientY;
      // Skip DOM queries and layout reads while moving across the chat timeline/composer.
      if (hasPanel && (x < panelLeft - JOIN_PREPARE_RADIUS || x > panelRight + JOIN_PREPARE_RADIUS)) return;
      if (frame || timer) return;
      const elapsed = performance.now() - lastCheck;
      if (elapsed >= 100) {
        frame = requestAnimationFrame(check);
      } else {
        timer = window.setTimeout(() => {
          timer = 0;
          frame ||= requestAnimationFrame(check);
        }, 100 - elapsed);
      }
    };
    document.addEventListener("pointermove", move, { passive: true });
    window.addEventListener("resize", measurePanel, { passive: true });
    return () => {
      observer?.disconnect();
      document.removeEventListener("pointermove", move);
      window.removeEventListener("resize", measurePanel);
      cancelAnimationFrame(frame);
      if (timer) window.clearTimeout(timer);
    };
  }, [signedIn, demo, idle, available]);
  // Touch has no approach, and pointerdown lands too close to the tap to help. On a
  // touch screen, prepare the viewed channel once when its Join button is shown;
  // Cloudflare keeps an unused session for 10-15 s, so this covers a prompt tap.
  const viewedJoin = useCallback(
    (button: HTMLButtonElement | null) => {
      if (
        !button ||
        typeof IntersectionObserver === "undefined" ||
        typeof matchMedia === "undefined" ||
        !matchMedia("(pointer: coarse)").matches
      )
        return;
      const observer = new IntersectionObserver((entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        observer.disconnect();
        prepareRef.current(button.dataset.channel || undefined);
      });
      observer.observe(button);
      return () => observer.disconnect();
      // A new identity re-attaches (and observes again) when the viewed channel
      // changes with React reusing the button, or when Join becomes possible after
      // the button was already shown: preparation is skipped while it is blocked.
    },
    [channel?.id, joinBlocked],
  );
  const startVoiceMonitor = () => {
    setVoiceError(undefined);
    void act(() =>
      connected ? clientRef.current!.setMonitoring(true) : clientRef.current!.startLocalMicTest(deviceId),
    );
  };

  useEffect(() => {
    if (profileOpen) profileDialog.current?.showModal();
    else profileDialog.current?.close();
  }, [profileOpen]);
  useEffect(() => {
    if (settingsOpen) settingsDialog.current?.showModal();
    else settingsDialog.current?.close();
  }, [settingsOpen]);

  // Your own voice tile shows the picture you just saved, like your name.
  const voicePicture = <T extends Pick<Participant, "id" | "avatarId" | "avatarAsset" | "avatarUrl">>(
    participant: T,
  ) => (participant.id === state.selfId && account ? withPicture(participant, account) : participant);
  const audible = (participant: { id: string; muted: boolean }) => ({
    id: participant.id,
    muted: participant.id === state.selfId ? state.muted : participant.muted,
  });
  const isSharing = (person: { id: string; sharing?: boolean; tracks?: Participant["tracks"] }) =>
    person.id === state.selfId
      ? !!state.screenShare?.published
      : !!person.sharing || !!person.tracks?.some((track) => track.kind === "screen");
  const renderRoster = (people: typeof roster, own: boolean, label: string, inline = false) => (
    <ul
      className={
        [inline && "channel-people", own && volumeParticipant && "volume-menu-open"].filter(Boolean).join(" ") ||
        undefined
      }
      aria-label={`People in voice in ${label}`}
    >
      {people.map((participant) => {
        const self = participant.id === state.selfId;
        const participantName = self ? (account?.displayName ?? participant.name) : participant.name;
        const participantMuted = self ? state.muted : participant.muted;
        const participantDeafened = self ? state.deafened : participant.deafened;
        // Listening: joined without a microphone, so muted until one opens.
        const participantListening = self ? !!state.listening : !!participant.listening;
        const participantStatus = participantDeafened
          ? participantListening
            ? "Deafened, listening only"
            : "Deafened"
          : participantListening
            ? "Listening only"
            : participantMuted
              ? "Muted"
              : undefined;
        const voice = [audible(participant)];
        return (
          <li
            ref={own && volumeParticipant === participant.id ? volumeMenuRef : undefined}
            className={`participant ${volumeParticipant === participant.id ? "volume-open" : ""}`}
            key={participant.id}
            onContextMenu={
              !own
                ? undefined
                : (event) => {
                    event.preventDefault();
                    setVolumeParticipant(participant.id);
                  }
            }
          >
            <span className="participant-avatar">
              <Speaking store={speakingStore} people={voice}>
                {(speaking) => (
                  <span className={`avatar ${speaking ? "speaking" : "quiet"}`}>
                    <Avatar person={voicePicture(participant)} name={participantName} />
                  </span>
                )}
              </Speaking>
            </span>
            <Speaking store={speakingStore} people={voice}>
              {(speaking) => (
                <span className="participant-name" data-speaking={speaking ? "" : undefined}>
                  <strong>
                    {participantName}
                    {self ? " (you)" : ""}
                  </strong>
                  {isSharing(participant) && (
                    <span className="participant-status participant-sharing" title="Sharing their screen">
                      <ScreenShare aria-hidden="true" />
                      <span className="sr-only">Sharing their screen</span>
                    </span>
                  )}
                  {participantStatus && (
                    <span className="participant-status" title={participantStatus}>
                      {participantListening ? (
                        <Ear aria-hidden="true" />
                      ) : (
                        participantMuted && <MicOff aria-hidden="true" />
                      )}
                      {participantDeafened && <HeadphoneOff aria-hidden="true" />}
                      <span className="sr-only">{participantStatus}</span>
                    </span>
                  )}
                  {!self && mutedParticipants.has(participant.id) && (
                    <span className="participant-local-muted">
                      <VolumeX aria-hidden="true" />
                      You muted {participant.name}
                    </span>
                  )}
                </span>
              )}
            </Speaking>
            {own && (
              <button
                className="participant-menu-button"
                type="button"
                aria-label={self ? "Your audio controls" : `Audio controls for ${participant.name}`}
                aria-expanded={volumeParticipant === participant.id}
                onClick={() =>
                  setVolumeParticipant((current) => (current === participant.id ? undefined : participant.id))
                }
              >
                Audio
                <ChevronDown aria-hidden="true" />
              </button>
            )}
            {own && self && volumeParticipant === participant.id && (
              <div
                ref={inline ? undefined : placeVolumeMenu}
                className={`participant-volume${inline ? " participant-volume-inline" : ""}`}
                popover={inline ? undefined : "manual"}
                role="group"
                aria-label="Your audio settings"
              >
                <VolumeBar
                  label="Input"
                  name="Input volume"
                  value={state.inputVolume}
                  onChange={(value) => clientRef.current?.setInputVolume(value)}
                />
                <VolumeBar label="Output" name="Output volume" value={outputVolume} onChange={setOutputVolume} />
              </div>
            )}
            {own && !self && volumeParticipant === participant.id && (
              <div
                ref={inline ? undefined : placeVolumeMenu}
                className={`participant-volume${inline ? " participant-volume-inline" : ""}`}
                popover={inline ? undefined : "manual"}
                role="group"
                aria-label={`${participant.name} local audio settings`}
              >
                <VolumeBar
                  label="Volume"
                  name={`${participant.name} volume`}
                  value={participantVolumes[participant.id] ?? 100}
                  onChange={(value) => setParticipantVolumes((current) => ({ ...current, [participant.id]: value }))}
                />
                <label className="participant-mute">
                  <span>Mute</span>
                  <input
                    type="checkbox"
                    checked={mutedParticipants.has(participant.id)}
                    onChange={(event) => {
                      setMutedParticipants((current) => {
                        const next = new Set(current);
                        event.target.checked ? next.add(participant.id) : next.delete(participant.id);
                        return next;
                      });
                    }}
                  />
                </label>
                <small>Only changes what you hear.</small>
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
  /** Who is in voice in a channel; your own call's roster (with controls) when you are in it. */
  const rosterFor = (channelId?: string) => {
    const watched = channelId ? channelRosters[channelId] : undefined;
    const snapshot = watched ?? (channelId === channel?.id ? publicParticipants[mediaRoot] : undefined);
    if (!idle && voiceChannel?.id === channelId)
      return {
        people: publicRoster ? (snapshot?.participants ?? []) : state.participants,
        startedAt: publicRoster ? (snapshot?.sessionStartedAt ?? state.sessionStartedAt) : state.sessionStartedAt,
        own: !publicRoster,
      };
    return { people: snapshot?.participants ?? [], startedAt: snapshot?.sessionStartedAt, own: false };
  };
  /** Whether a room is the open DM's call rather than a channel's voice. */
  const isCall = (channelId?: string) => !!channel?.direct && channelId === channel.id;
  const channelLabel = (channelId?: string) =>
    channelId === channel?.id || !channelId
      ? (channel?.name ?? "general")
      : (voiceChannels?.find((item) => item.id === channelId)?.name ?? "voice");
  // The call's channel and space as they are named now: renames here, or live
  // from elsewhere, reach your call card as they reach the channel list.
  const voiceHere = !!voiceChannel && voiceChannel.spaceId === spaceId;
  const voiceChannelName =
    (voiceHere && voiceChannels?.find((item) => item.id === voiceChannel.id)?.name) || voiceChannel?.name;
  const voiceSpaceName = (voiceHere && space?.name) || voiceChannel?.spaceName;
  // Accepting an incoming call opens its DM; join once that DM is open here.
  const answered = useRef<number | undefined>(undefined);
  useEffect(() => {
    if (!answerCall || !channel || answered.current === answerCall.at || channel.id !== answerCall.id) return;
    if (voiceless || joinBlocked) return;
    answered.current = answerCall.at;
    if (idle || voiceChannel?.id !== channel.id) joinChannel(channel.id);
  });
  // Your call card appears once joining takes a moment, like the old dock did.
  const inCall = !idle && !pendingJoin;
  const personName = (person: { id: string; name: string }) =>
    person.id === state.selfId ? (account?.displayName ?? person.name) : person.name;
  const voiceFor = (channelId?: string): VoiceSlot | null => {
    if ((voiceless && (!channelId || channelId === channel?.id)) || (channelId === channel?.id && !channelJoined))
      return null;
    const isOwnCall = inCall && voiceChannel?.id === channelId;
    const { people, startedAt } = isOwnCall ? callPeople() : rosterFor(channelId);
    const activeHere = !idle && voiceChannel?.id === channelId;
    const item = voiceChannels?.find((entry) => entry.id === channelId) ?? {
      id: channelId,
      name: channelLabel(channelId),
    };
    const joiningHere = isOwnCall && state.phase === "joining";
    const timer = joiningHere
      ? connectingSignal
      : startedAt != null && <VoiceSessionTimer startedAt={startedAt} muted={!isOwnCall} />;
    if (isOwnCall) {
      return {
        live: timer,
        join: null,
        card: "call",
        frame: (line: ReactNode) => channelSubRow(item, people, startedAt, true, line),
      };
    }
    if (people.length > 0) {
      return {
        live: timer,
        join: null,
        card: "room",
        frame: (line: ReactNode) => channelSubRow(item, people, startedAt, false, line),
      };
    }
    return {
      live: null,
      join: activeHere ? (
        <span className="channel-quick-join" data-placeholder="" aria-hidden="true" />
      ) : (
        voiceAction(channelId, "row", false)
      ),
      frame: (line: ReactNode) => <div className="channel-card">{line}</div>,
    };
  };
  /**
   * Join or switch voice for a channel in one click. Rows carry an icon button
   * (revealed on hover for fine pointers, always shown on quiet rows for touch);
   * live room cards and the phone strip carry a labelled one. Leaving lives on your
   * call card.
   */
  const voiceAction = (channelId: string | undefined, placement: "row" | "card" | "strip", occupied = false) => {
    const label = channelLabel(channelId);
    // A DM's voice is a call with the people in it, not a #channel.
    const call = isCall(channelId) ? `the call with ${label}` : undefined;
    const activeHere = !idle && voiceChannel?.id === channelId;
    const joiningHere = activeHere && state.phase === "joining";
    const leavingHere = state.phase === "leaving" && voiceChannel?.id === channelId;
    const switching = !idle && !activeHere;
    if (activeHere && (connected || state.phase === "reconnecting")) return null;
    const denied = !activeHere && !canConnect(channelId);
    const blocked = joiningHere || leavingHere || actionPending || (!activeHere && joinBlocked) || denied;
    const actionLabel = leavingHere ? "Leaving…" : joiningHere ? "Joining…" : switching ? "Switch" : "Join";
    const actionName = leavingHere
      ? call
        ? `Leaving ${call}`
        : `Leaving voice in #${label}`
      : joiningHere
        ? call
          ? `Joining ${call}`
          : `Joining voice in #${label}`
        : switching
          ? call
            ? `Switch to ${call}`
            : `Switch voice to #${label}`
          : call
            ? `Join ${call}`
            : `Join voice in #${label}`;
    const row = placement === "row";
    return (
      <Tooltip
        content={
          joiningHere
            ? `Connecting to ${call ?? `#${label}`}…`
            : denied
              ? `You don’t have permission to join voice in #${label}`
              : joinUnavailable
                ? available === false
                  ? "Voice isn’t available right now."
                  : "Checking voice availability…"
                : switching
                  ? `Leave your current voice channel and join ${call ?? `#${label}`}`
                  : call
                    ? `Join ${call}`
                    : `Join voice in #${label}`
        }
        placement="top"
      >
        <button
          ref={placement === "strip" && !activeHere ? viewedJoin : undefined}
          className={`channel-join ${row ? "channel-quick-join" : `live-join${switching ? " live-switch" : ""}`}`}
          data-occupied={row && occupied ? "" : undefined}
          type="button"
          data-channel={channelId ?? ""}
          data-connected={activeHere ? "" : undefined}
          aria-label={actionName}
          aria-disabled={blocked}
          aria-busy={joiningHere || leavingHere}
          onPointerEnter={() => {
            if (!activeHere) prepareJoin(channelId);
          }}
          onPointerDown={() => {
            if (!activeHere) prepareJoin(channelId);
          }}
          onFocus={(event) => {
            focusedJoin.current = event.currentTarget;
            if (!activeHere) prepareJoin(channelId);
          }}
          onClick={() => {
            if (!blocked) joinChannel(channelId);
          }}
        >
          {row ? <Headphones aria-hidden="true" /> : <span className="channel-join-label">{actionLabel}</span>}
        </button>
      </Tooltip>
    );
  };
  const muteToggle = (
    <Tooltip content={muteTooltip}>
      <button
        type="button"
        className={`voice-icon-button live-toggle${state.muted ? " active" : ""}`}
        aria-disabled={muteLocked}
        aria-label={state.muted ? "Unmute microphone" : "Mute microphone"}
        aria-pressed={state.muted}
        onClick={toggleMute}
      >
        {state.muted ? <MicOff aria-hidden="true" /> : <Mic aria-hidden="true" />}
      </button>
    </Tooltip>
  );
  const deafenToggle = (
    <Tooltip content={state.monitoring ? "Stop mic test to change deafen" : state.deafened ? "Undeafen" : "Deafen"}>
      <button
        type="button"
        className={`voice-icon-button live-toggle${state.deafened ? " active" : ""}`}
        aria-disabled={state.monitoring}
        aria-label={state.deafened ? "Undeafen audio" : "Deafen audio"}
        aria-pressed={state.deafened}
        onClick={toggleDeafen}
      >
        {state.deafened ? <VolumeX aria-hidden="true" /> : <Headphones aria-hidden="true" />}
      </button>
    </Tooltip>
  );
  const cardLeaveControl = (
    <Tooltip content={state.phase === "joining" ? "Cancel join" : "Disconnect"}>
      <button
        type="button"
        className={`voice-hangup voice-leave${state.phase === "joining" ? " live-leave-cancel" : ""}`}
        aria-label="Disconnect"
        onClick={leave}
      >
        <PhoneOff aria-hidden="true" />
        {state.phase === "joining" && <span>Cancel</span>}
      </button>
    </Tooltip>
  );
  // Screen sharing: browsers that can capture (not phones) share; everyone in the call can watch.
  const shareSettings = state.screenShareSettings;
  const canShareScreen =
    connected &&
    !!shareSettings?.maxShares &&
    voiceChannels?.find((item) => item.id === voiceChannel?.id)?.stream !== false &&
    typeof navigator !== "undefined" &&
    !!navigator.mediaDevices?.getDisplayMedia;
  const sharers = connected
    ? state.participants.filter((person) => person.tracks.some((track) => track.kind === "screen"))
    : [];
  // Shares show above the voice channel's conversation; leaving it stops watching.
  const screensHere =
    connected && !!voiceChannel && voiceChannel.id === channel?.id && (sharers.length > 0 || !!state.screenShareNotice);
  const watchingKey = (state.watching ?? []).join();
  useEffect(() => {
    if (screensHere || !watchingKey) return;
    for (const id of watchingKey.split(",")) void clientRef.current?.unwatchScreen(id).catch(() => undefined);
  }, [screensHere, watchingKey]);
  const sharingScreen = !!state.screenShare;
  const sharesFull = !sharingScreen && sharers.length >= (shareSettings?.maxShares ?? 0);
  const toggleScreenShare = () => {
    if (sharesFull) return;
    haptics.tap();
    void act(() => (sharingScreen ? clientRef.current!.stopScreenShare() : clientRef.current!.startScreenShare()));
  };
  const shareToggle = canShareScreen && (
    <Tooltip
      content={
        sharingScreen
          ? "Stop sharing"
          : sharesFull
            ? shareSettings.maxShares === 1
              ? "Someone is already sharing"
              : `${shareSettings.maxShares} people are already sharing`
            : "Share your screen"
      }
    >
      <button
        type="button"
        className={`voice-icon-button live-toggle${sharingScreen ? " live-sharing" : ""}`}
        aria-disabled={sharesFull}
        aria-label={sharingScreen ? "Stop sharing your screen" : "Share your screen"}
        aria-pressed={sharingScreen}
        onClick={toggleScreenShare}
      >
        {sharingScreen ? <ScreenShareOff aria-hidden="true" /> : <ScreenShare aria-hidden="true" />}
      </button>
    </Tooltip>
  );
  const liveAvatar = (participant: (typeof roster)[number], speaking: boolean) => (
    <span
      className="live-avatar"
      key={participant.id}
      data-person={participant.id}
      data-speaking={speaking ? "" : undefined}
    >
      <Avatar person={voicePicture(participant)} name={personName(participant)} />
    </span>
  );
  const liveFace = (participant: (typeof roster)[number]) => (
    <Speaking key={participant.id} store={speakingStore} people={[audible(participant)]}>
      {(speaking) => liveAvatar(participant, speaking)}
    </Speaking>
  );
  // Your call's faces keep a stable order: you, then everyone else as they joined.
  const callPeople = () => {
    const { people, ...rest } = rosterFor(voiceChannel?.id);
    const self = people.filter((person) => person.id === state.selfId);
    return { people: [...self, ...people.filter((person) => person.id !== state.selfId)], ...rest };
  };
  // Starting a DM call rings everyone else. Until someone joins, your call says
  // "Calling…", then "No answer" once the ring gives up; hang up or keep waiting.
  // Joining a call someone is already in rings nobody.
  const [ring, setRing] = useState<{ id: string; at: number; over: boolean }>();
  const ringKey = useRef<string | undefined>(undefined);
  const ringPeople = connected && voiceChannel?.direct ? callPeople().people : [];
  // Decide once your own roster has arrived, so an existing call never flashes "Calling…".
  const ringRosterReady = ringPeople.some((person) => person.id === state.selfId);
  const ringOthers = ringPeople.length - 1;
  useEffect(() => {
    const id = connected && voiceChannel?.direct ? voiceChannel.id : undefined;
    if (!id) {
      // Reconnecting keeps the ring; leaving ends it.
      if (idle) {
        ringKey.current = undefined;
        setRing(undefined);
      }
      return;
    }
    if (!ringRosterReady) return;
    if (ringKey.current !== id) {
      ringKey.current = id;
      setRing(ringOthers === 0 ? { id, at: Date.now(), over: false } : undefined);
    } else if (ringOthers > 0) setRing(undefined);
  }, [connected, idle, voiceChannel?.id, voiceChannel?.direct, ringRosterReady, ringOthers]);
  useEffect(() => {
    if (!ring || ring.over) return;
    const timer = window.setTimeout(
      () => setRing((current) => (current === ring ? { ...ring, over: true } : current)),
      Math.max(0, ring.at + RING_MS - Date.now()),
    );
    return () => window.clearTimeout(timer);
  }, [ring]);
  const prevRingRef = useRef(ring);
  useEffect(() => {
    const previous = prevRingRef.current;
    prevRingRef.current = ring;
    if (previous && !previous.over && ring && ring.id === previous.id && ring.over && !state.deafened) {
      playVoiceSound("no-answer", output, outputVolume);
    }
  }, [ring, state.deafened, output, outputVolume]);
  useEffect(() => {
    if (!connected || state.deafened || !ring || ring.over || ring.id !== voiceChannel?.id) return;
    return startVoiceRing({
      output,
      volume: Math.round(outputVolume * 0.75),
      initialDelayMs: 1_000,
      intervalMs: 3_200,
    });
  }, [connected, state.deafened, ring, voiceChannel?.id, output, outputVolume]);
  const ringText = ring && ring.id === voiceChannel?.id ? (ring.over ? "No answer" : "Calling…") : undefined;
  const callStatusText = () =>
    connected
      ? (ringText ?? (state.listening ? "Listening only" : null))
      : state.phase === "joining"
        ? "Connecting…"
        : state.phase === "reconnecting"
          ? "Reconnecting…"
          : "Leaving…";
  const connectingSignal = (
    <span className="live-signal" aria-hidden="true">
      <i />
      <i />
      <i />
    </span>
  );
  // Presses that open a card's chat skip its controls, menus and popovers.
  const cardControl = (target: EventTarget) =>
    !!(target as Element).closest("button, a, input, label, details, [popover]");
  const openCallChat = () => {
    if (voiceChannel) onOpenChannel?.(voiceChannel.spaceId, voiceChannel.id);
  };
  const openEveryone = (personId?: string) => {
    const { own } = callPeople();
    if (!own) return;
    setCardExpanded(false);
    setEveryoneOpen(true);
    setVolumeParticipant(personId);
  };
  // Wide sidebars expand your call's card in place; phones keep the sheet.
  const expandCard = (personId?: string) => {
    if (narrow) return openEveryone(personId);
    const { own } = callPeople();
    if (!own) return;
    setEveryoneOpen(false);
    setCardExpanded(true);
    setVolumeParticipant(personId);
  };
  /**
   * B1 nested presence sub-row directly beneath a live channel line. Keeping
   * avatars out of the channel line guarantees hovering `#general` never shifts
   * them sideways.
   */
  /** Your account is in this room from another device (joining here is still allowed). */
  const onAnotherDevice = (people: Array<{ id: string; own?: boolean }>) =>
    people.some((person) => person.own && person.id !== state.selfId);
  const channelSubRow = (
    item: { id?: string; name: string; private?: boolean },
    people: typeof roster,
    startedAt?: number | null,
    isOwn = false,
    line?: ReactNode,
  ) => {
    const ownPending = isOwn && (state.phase === "joining" || state.phase === "reconnecting");
    const names = people.map((person) => (isOwn && person.id === state.selfId ? "You" : personName(person)));
    const summary =
      isOwn && people.length <= 1
        ? state.phase === "joining"
          ? "Connecting…"
          : "Just you"
        : !isOwn && onAnotherDevice(people)
          ? ANOTHER_DEVICE
          : liveNames(names);
    const expanded = isOwn && cardExpanded && !narrow && !ownPending;
    return (
      <div className={`channel-card${isOwn ? " channel-card-own" : " channel-card-live"}`}>
        {line ?? (
          <div className="live-card-heading">
            {item.private ? <LockKeyhole aria-hidden="true" /> : <Hash aria-hidden="true" />}
            <button
              type="button"
              className="live-channel"
              disabled={!onOpenChannel}
              onClick={() => item.id && item.id !== channel?.id && onOpenChannel?.(spaceId, item.id)}
            >
              <span>{item.name}</span>
            </button>
            {startedAt != null && <VoiceSessionTimer startedAt={startedAt} muted={!isOwn} />}
          </div>
        )}
        {expanded ? (
          <div className="channel-people-wrap">
            {renderRoster(people, true, `#${item.name}`, true)}
            <button
              type="button"
              className="channel-people-hide"
              onClick={() => {
                setCardExpanded(false);
                setVolumeParticipant(undefined);
              }}
            >
              Hide
            </button>
          </div>
        ) : (
          <div
            role="group"
            className="channel-voice-sub"
            data-own={isOwn ? "" : undefined}
            data-pending={ownPending ? "" : undefined}
            aria-label={`Voice in #${item.name}, ${people.length} in voice${isOwn ? ". Open volume controls" : ""}`}
            onClick={(event) => {
              if (cardControl(event.target)) return;
              // In your call, a face opens that person's volume (yours: your input and output);
              // the rest of the row lists everyone, or opens the only other person's, or yours alone.
              if (isOwn) {
                const face = (event.target as Element).closest<HTMLElement>("[data-person]")?.dataset.person;
                expandCard(face);
              } else if (item.id && item.id !== channel?.id) onOpenChannel?.(spaceId, item.id);
            }}
            onContextMenu={(event) => {
              if (!isOwn) return;
              event.preventDefault();
              openEveryone();
            }}
          >
            <span className="live-stack" aria-hidden="true">
              {people.slice(0, 3).map(liveFace)}
              {people.length > 3 && <span className="live-chip">+{people.length - 3}</span>}
            </span>
            <span className="channel-voice-sub-label">
              <span className="channel-voice-sub-names" data-wrap={summary === ANOTHER_DEVICE ? "" : undefined}>
                {summary}
              </span>
            </span>
            {!isOwn && voiceAction(item.id, "card")}
          </div>
        )}
      </div>
    );
  };
  /**
   * A2 attached voice drawer inside the top of `.voice-panel`: neutral surface
   * matching the user row below, fixed two-line header (`#channel` over status,
   * timer, and cross-space name), flat Share + soft red-wash Disconnect, and
   * an others-only participant strip.
   */
  const voiceDrawer = (() => {
    if (!inCall) return null;
    const { people, startedAt, own } = callPeople();
    const otherPeople = people.filter((person) => person.id !== state.selfId);
    const name = voiceChannelName ?? "general";
    const place = voiceChannel?.direct ? name : `#${name}`;
    const elsewhere = !!voiceChannel?.spaceId && !voiceHere;
    const joining = state.phase === "joining";
    const leaving = state.phase === "leaving";
    const statusText = callStatusText();
    // While your call's card is listed above, it carries the timer and the people;
    // the dock keeps only the channel, Share and Leave.
    const cardShown =
      voiceHere && !voiceChannel?.direct && !narrow && !!voiceChannels?.some((item) => item.id === voiceChannel?.id);
    const showTimer = !cardShown && !joining && !leaving && startedAt != null;
    const quietStatus = leaving || statusText === "No answer";
    const liveStatus = statusText === "Calling…" || statusText === "Listening only";
    return (
      <div
        role="group"
        className="voice-drawer"
        data-phase={state.phase}
        data-compact={cardShown ? "" : undefined}
        data-quiet={quietStatus ? "" : undefined}
        aria-label={`Your call in ${place}`}
        onContextMenu={(event) => {
          if (!own || (event.target as Element).closest("details, [popover], input")) return;
          event.preventDefault();
          openEveryone();
        }}
      >
        <div className="voice-drawer-head">
          <button
            type="button"
            className="voice-drawer-target"
            disabled={!onOpenChannel || !voiceChannel}
            onClick={openCallChat}
          >
            <span className="voice-drawer-title">
              {cardShown && <span className="voice-drawer-dot" aria-hidden="true" />}
              <strong>{place}</strong>
            </span>
            {!cardShown && (
              <span className="voice-drawer-meta">
                <span className="voice-drawer-dot" aria-hidden="true" />
                {statusText ? (
                  <span
                    className="live-status"
                    data-quiet={quietStatus ? "" : undefined}
                    data-live={liveStatus ? "" : undefined}
                  >
                    {statusText}
                  </span>
                ) : (
                  !showTimer && (
                    <span className="live-status" data-live="">
                      In voice
                    </span>
                  )
                )}
                {showTimer && (
                  <>
                    {statusText && (
                      <span className="voice-drawer-sep" aria-hidden="true">
                        ·
                      </span>
                    )}
                    <VoiceSessionTimer startedAt={startedAt} />
                  </>
                )}
                {elsewhere && voiceSpaceName && (
                  <>
                    <span className="voice-drawer-sep" aria-hidden="true">
                      ·
                    </span>
                    <small className="voice-drawer-space">{voiceSpaceName}</small>
                  </>
                )}
              </span>
            )}
          </button>
          <div className="voice-drawer-actions">
            {narrow && muteToggle}
            {narrow && deafenToggle}
            {shareToggle}
            {cardLeaveControl}
          </div>
        </div>
        {!cardShown && !joining && otherPeople.length > 0 && (
          <button
            type="button"
            className="voice-drawer-others"
            aria-label={`Others in ${place}: ${liveNames(otherPeople.map(personName))}. Open volume controls`}
            aria-haspopup="dialog"
            aria-expanded={everyoneOpen}
            onClick={() => openEveryone()}
          >
            <span className="live-stack" aria-hidden="true">
              {otherPeople.slice(0, 4).map(liveFace)}
              {otherPeople.length > 4 && <span className="live-chip">+{otherPeople.length - 4}</span>}
            </span>
            <span className="voice-drawer-others-names">{liveNames(otherPeople.map(personName))}</span>
            <span className="voice-drawer-others-cue" aria-hidden="true">
              Volume
              <ChevronDown />
            </span>
          </button>
        )}
        <span className="live-people-count sr-only">
          {people.length} {people.length === 1 ? "person" : "people"}
        </span>
        {everyoneOpen && own && (
          <div
            ref={placeEveryone}
            className="live-everyone"
            popover="manual"
            role="dialog"
            aria-label={`Everyone in voice in ${place}`}
          >
            <div className="live-everyone-heading">
              <p>
                <strong>In {place}</strong>
                <span>
                  {people.length} {people.length === 1 ? "person" : "people"}
                </span>
              </p>
              <button
                type="button"
                className="voice-icon-button"
                aria-label="Close"
                title="Close"
                onClick={() => {
                  setEveryoneOpen(false);
                  setVolumeParticipant(undefined);
                  document.querySelector<HTMLButtonElement>(".voice-drawer-others, .voice-drawer-target")?.focus();
                }}
              >
                <X aria-hidden="true" />
              </button>
            </div>
            {renderRoster(people, own, place)}
          </div>
        )}
      </div>
    );
  })();
  // A visited channel (feedback visit) with people in voice, which has no row in this space.
  const visitedRooms =
    channel?.visitor && !channel.direct && !voiceChannels?.some((item) => item.id === channel.id)
      ? [{ item: { id: channel.id, name: channel.name }, ...rosterFor(channel.id) }].filter(
          (room) => room.people.length > 0 && !(inCall && voiceChannel?.id === room.item.id),
        )
      : [];
  const liveNow = visitedRooms.length > 0 && (
    <section className="live-now" aria-label="Live now">
      {visitedRooms.map(({ item, people, startedAt }) => (
        <Fragment key={item.id}>{channelSubRow(item, people, startedAt, false)}</Fragment>
      ))}
    </section>
  );
  /**
   * Phones show the conversation without the sidebar, so a strip under its header
   * carries voice. Your call reads like the account card's call drawer: the room and
   * its time, everyone in it, and Mute, Deafen and End call in place; tapping it
   * opens Browse. Otherwise it shows the open channel's live room with Join.
   */
  const voiceStripHelpersRef = useRef({
    callPeople,
    rosterFor,
    callStatusText,
    onAnotherDevice,
    liveFace,
    voiceAction,
    personName,
    muteToggle,
    deafenToggle,
    cardLeaveControl,
    connectingSignal,
  });
  voiceStripHelpersRef.current = {
    callPeople,
    rosterFor,
    callStatusText,
    onAnotherDevice,
    liveFace,
    voiceAction,
    personName,
    muteToggle,
    deafenToggle,
    cardLeaveControl,
    connectingSignal,
  };
  const voiceChannelRoster = voiceChannel?.id ? channelRosters[voiceChannel.id] : undefined;
  const openChannelRoster = channel?.id ? channelRosters[channel.id] : undefined;
  const openPublicRoster = publicParticipants[mediaRoot];
  const voiceStrip = useMemo(() => {
    if (!narrow || !onNavigationToggle) return null;
    const helpers = voiceStripHelpersRef.current;
    if (inCall) {
      const { people, startedAt } = helpers.callPeople();
      const name = voiceChannelName ?? "general";
      const place = voiceChannel?.direct ? name : `#${name}`;
      const { shown, hidden } = callCardFaces(people, STRIP_FACES);
      const joining = state.phase === "joining";
      const names = people.map((person) => (person.id === state.selfId ? "You" : helpers.personName(person)));
      const detail = helpers.callStatusText() ?? (people.length <= 1 ? "Just you" : liveNames(names));
      return (
        // Keyed apart from the Join strip, so its Join never becomes these controls (keeping focus).
        <div key="call" className="voice-strip voice-strip-call" data-phase={state.phase}>
          <button
            type="button"
            className="voice-strip-open"
            aria-label={`Your call in ${place}, ${people.length} ${people.length === 1 ? "person" : "people"}. Open channels.`}
            onClick={onNavigationToggle}
          >
            <span className="voice-strip-title">
              <span className="live-dot" aria-hidden="true" />
              <strong>{place}</strong>
              {joining ? helpers.connectingSignal : startedAt != null && <VoiceSessionTimer startedAt={startedAt} />}
            </span>
            <span className="voice-strip-people">
              <span className="live-stack" aria-hidden="true">
                {shown.map(helpers.liveFace)}
                {hidden.length > 0 && <span className="live-chip">+{hidden.length}</span>}
              </span>
              <span className="voice-strip-detail">{detail}</span>
            </span>
          </button>
          <div className="voice-strip-actions">
            {helpers.muteToggle}
            {helpers.deafenToggle}
            {helpers.cardLeaveControl}
          </div>
        </div>
      );
    }
    if (voiceless || !channelJoined) return null;
    const { people, startedAt } = helpers.rosterFor(channel?.id);
    if (!people.length) return null;
    const elsewhere = helpers.onAnotherDevice(people);
    return (
      <div key="room" className="voice-strip">
        <p className="voice-strip-open">
          <AudioLines className="live-wave" aria-hidden="true" />
          {/* Your other device's call: the message replaces the count and names. */}
          {!elsewhere && <strong>{people.length} talking</strong>}
          {startedAt != null && <VoiceSessionTimer startedAt={startedAt} muted />}
          <span className="live-stack" aria-hidden="true">
            {people.slice(0, 3).map(helpers.liveFace)}
          </span>
          <span className="voice-strip-detail" data-wrap={elsewhere ? "" : undefined}>
            {elsewhere ? ANOTHER_DEVICE : liveNames(people.map((person) => person.name))}
          </span>
        </p>
        {helpers.voiceAction(channel?.id, "strip")}
      </div>
    );
  }, [
    narrow,
    onNavigationToggle,
    inCall,
    voiceChannelName,
    voiceChannel?.id,
    voiceChannel?.direct,
    state.phase,
    state.selfId,
    state.participants,
    state.sessionStartedAt,
    state.listening,
    state.muted,
    state.deafened,
    state.monitoring,
    muteTooltip,
    muteLocked,
    ringText,
    publicRoster,
    voiceChannelRoster,
    openChannelRoster,
    openPublicRoster,
    voiceless,
    channelJoined,
    channel?.id,
    channel?.name,
    channel?.direct,
    idle,
    actionPending,
    joinBlocked,
    joinUnavailable,
    available,
    voiceChannels,
    account,
    deviceId,
    identityName,
    mediaRoot,
    space?.id,
    space?.name,
    engaged,
    signedIn,
    demo,
  ]);
  const { participantById, remoteMicStreamByParticipant, remoteScreenStreamByParticipant } = useMemo(() => {
    const byId = new Map<string, (typeof state.participants)[number]>();
    for (const participant of state.participants) byId.set(participant.id, participant);
    const micStreams = new Map<string, MediaStream>();
    const screenStreams = new Map<string, MediaStream>();
    for (const media of state.remoteMedia) {
      if (media.kind === "microphone" && !micStreams.has(media.participantId))
        micStreams.set(media.participantId, media.stream);
      else if (media.kind === "screen" && !screenStreams.has(media.participantId))
        screenStreams.set(media.participantId, media.stream);
    }
    return {
      participantById: byId,
      remoteMicStreamByParticipant: micStreams,
      remoteScreenStreamByParticipant: screenStreams,
    };
  }, [state.participants, state.remoteMedia]);
  // Speaking is detected from your call's audio, for its card, list and strip.
  const voiceActivity =
    !publicRoster &&
    state.participants.map((participant) => {
      const self = participant.id === state.selfId;
      return (
        <VoiceActivity
          key={participant.id}
          stream={self ? state.localMedia : remoteMicStreamByParticipant.get(participant.id)}
          muted={self ? state.muted : participant.muted}
          onActivityChange={(active) => speakingStore.set(participant.id, active)}
        />
      );
    });
  const memberCount = membersPanel && channelJoined ? mentionMembers?.length : undefined;
  const inVoiceHere = voiceless || !channelJoined ? 0 : rosterFor(channel?.id).people.length;
  const headerSubtitle =
    [
      memberCount != null && `${memberCount} ${memberCount === 1 ? "member" : "members"}`,
      // Ringing replaces "1 in call" (only you) in the DM's own header.
      (voiceChannel?.id === channel?.id && ringText) ||
        (inVoiceHere > 0 && `${inVoiceHere} in ${channel?.direct ? "call" : "voice"}`),
    ]
      .filter(Boolean)
      .join(" · ") || undefined;
  // A DM that can hold a call offers it from its header: start or join it there,
  // or hang up while you are in it.
  const inThisCall = !!channel && !idle && voiceChannel?.id === channel.id;
  const callActionsRef = useRef({ prepareJoin, leave, joinChannel, changeMembers: members.change });
  callActionsRef.current = { prepareJoin, leave, joinChannel, changeMembers: members.change };
  const channelIdForCall = channel?.id;
  const isDirectChannel = !!channel?.direct;
  const headerChannelCanConnect = isDirectChannel || canConnect(channelIdForCall);
  const showHeaderVoiceButton = !voiceless && !!channelIdForCall && (isDirectChannel || (channelJoined && !demo));
  const callButton = useMemo(
    () =>
      showHeaderVoiceButton && channelIdForCall ? (
        <Tooltip
          content={
            inThisCall
              ? isDirectChannel
                ? "Leave call"
                : "Leave voice"
              : !headerChannelCanConnect
                ? `You don’t have permission to join voice in #${channel?.name ?? "channel"}`
                : joinUnavailable
                  ? available === false
                    ? isDirectChannel
                      ? "Calls aren’t available right now."
                      : "Voice isn’t available right now."
                    : isDirectChannel
                      ? "Checking call availability…"
                      : "Checking voice availability…"
                  : isDirectChannel
                    ? inVoiceHere > 0
                      ? "Join the call"
                      : "Start a call"
                    : inVoiceHere > 0
                      ? `Join voice (${inVoiceHere} in voice)`
                      : "Join voice"
          }
        >
          <button
            type="button"
            className="member-list-toggle call-toggle"
            data-active={inThisCall ? "" : undefined}
            aria-label={
              inThisCall
                ? isDirectChannel
                  ? "Leave call"
                  : "Leave voice"
                : isDirectChannel
                  ? inVoiceHere > 0
                    ? "Join the call"
                    : "Start a call"
                  : `Join voice in #${channel?.name ?? "channel"}`
            }
            aria-disabled={!inThisCall && (joinBlocked || !headerChannelCanConnect)}
            onPointerEnter={() => {
              if (!inThisCall && headerChannelCanConnect) callActionsRef.current.prepareJoin(channelIdForCall);
            }}
            onClick={() => {
              if (inThisCall) callActionsRef.current.leave();
              else if (headerChannelCanConnect) callActionsRef.current.joinChannel(channelIdForCall);
            }}
          >
            {inThisCall ? (
              <PhoneOff aria-hidden="true" />
            ) : isDirectChannel ? (
              <Phone aria-hidden="true" />
            ) : (
              <Headphones aria-hidden="true" />
            )}
          </button>
        </Tooltip>
      ) : (
        false
      ),
    [
      showHeaderVoiceButton,
      isDirectChannel,
      channelIdForCall,
      channel?.name,
      headerChannelCanConnect,
      inThisCall,
      joinUnavailable,
      available,
      inVoiceHere,
      joinBlocked,
    ],
  );
  const chatComposerBanner = useMemo(
    () =>
      // Phones show the conversation alone, so voice errors come with it.
      inlineVoiceError && voiceError && !audioPanel ? (
        <>
          {composerBanner}
          <p className="voice-error voice-error-inline" role="alert">
            <span>{voiceError}</span>
            <button
              type="button"
              aria-label="Dismiss voice error"
              title="Dismiss"
              onClick={() => setVoiceError(undefined)}
            >
              <X aria-hidden="true" />
            </button>
          </p>
        </>
      ) : (
        composerBanner
      ),
    [inlineVoiceError, voiceError, audioPanel, composerBanner],
  );
  const chatHeaderLeading = useMemo(
    () =>
      onNavigationToggle && (
        <button className="navigation-toggle" type="button" aria-label="Back to channels" onClick={onNavigationToggle}>
          <ArrowLeft aria-hidden="true" />
        </button>
      ),
    [onNavigationToggle],
  );
  const hasMembersPanel = !!membersPanel;
  const chatHeaderMenu = useMemo(
    () =>
      (hasMembersPanel || headerMenuItems) && (
        <>
          {hasMembersPanel && (
            <button
              type="button"
              aria-expanded={membersVisible}
              aria-controls={membersVisible ? "space-member-list" : undefined}
              onClick={() => callActionsRef.current.changeMembers(!membersVisible)}
            >
              <Users aria-hidden="true" />
              {membersVisible ? "Hide members" : "Members"}
              {memberCount != null && <small>{memberCount}</small>}
            </button>
          )}
          {headerMenuItems}
        </>
      ),
    [hasMembersPanel, headerMenuItems, membersVisible, memberCount],
  );
  const chatHeaderSearch = useMemo(() => {
    if (!onOpenSearch) return undefined;
    const keys = keyLabel(["mod", "F"]);
    const shortcut = keys[0] === "⌘" ? keys.join("") : keys.join("+");
    return (
      <button
        type="button"
        className="channel-search-trigger"
        aria-label={`Search messages, media, and files (${shortcut})`}
        aria-haspopup="dialog"
        aria-expanded={searchOpen ? "true" : undefined}
        onMouseEnter={onPrefetchSearch}
        onFocus={onPrefetchSearch}
        onClick={onOpenSearch}
      >
        <Search aria-hidden="true" />
        <span className="channel-search-trigger-label">
          {channel?.direct ? "Search direct messages" : space?.name ? `Search ${space.name}` : "Search"}
        </span>
        <kbd aria-hidden="true">{shortcut}</kbd>
      </button>
    );
  }, [onOpenSearch, onPrefetchSearch, searchOpen, channel?.direct, space?.name]);

  const chatHeaderActions = useMemo(
    () => (
      <div className="voice-actions">
        {!audioPanel && actionError && (
          <div className="room-error chat-refresh-error" role="alert">
            {actionError}
          </div>
        )}
        {channelJoined && channelActions}
        {callButton}
        {onGroupSettings && (
          <Tooltip content="Group settings">
            <button
              type="button"
              className="member-list-toggle"
              aria-label="Group settings"
              aria-haspopup="dialog"
              onClick={onGroupSettings}
            >
              <Users aria-hidden="true" />
            </button>
          </Tooltip>
        )}
        {hasMembersPanel && (
          <Tooltip content={membersVisible ? "Hide member list" : "Show member list"}>
            <button
              type="button"
              className="member-list-toggle"
              aria-label={membersVisible ? "Hide member list" : "Show member list"}
              aria-expanded={membersVisible}
              aria-controls={membersVisible ? "space-member-list" : undefined}
              onClick={() => callActionsRef.current.changeMembers(!membersVisible)}
            >
              <Users aria-hidden="true" />
            </button>
          </Tooltip>
        )}
      </div>
    ),
    [
      audioPanel,
      actionError,
      channelJoined,
      channelActions,
      callButton,
      onGroupSettings,
      hasMembersPanel,
      membersVisible,
    ],
  );
  let navigation: ReactNode;
  if (typeof channelNavigation === "function") navigation = channelNavigation(voiceFor, liveNow);
  else if (channelNavigation) navigation = channelNavigation;
  else {
    const voice = voiceFor(undefined);
    const line = (
      <div className="channel-row">
        <a className="channel-link" href="#chat-heading" aria-current="location">
          <Hash aria-hidden="true" />
          <span>general</span>
          {voice?.live}
        </a>
        {voice?.join}
      </div>
    );
    navigation = (
      <>
        {liveNow}
        <div className="channel-item" data-live={voice?.card ? "" : undefined}>
          {voice ? voice.frame(line) : line}
        </div>
      </>
    );
  }

  return (
    <Root className={`call-page${embedded ? " call-embedded" : ""}`}>
      {!embedded && (
        <header className="call-header">
          <Wordmark />
        </header>
      )}
      <section
        ref={roomRef}
        className={`call-room${channel || space ? " spaces-room" : ""}${navigationOpen ? " navigation-open" : ""}${
          membersBeside === undefined ? "" : membersBeside ? " members-beside" : " members-float"
        }`}
        data-direct={channel?.direct ? "" : undefined}
        {...navigationSwipe}
        onPointerDownCapture={(event) => {
          navigationSwipe.onPointerDownCapture(event);
          members.swipe.onPointerDownCapture(event);
        }}
        onClickCapture={(event) => {
          navigationSwipe.onClickCapture(event);
          members.swipe.onClickCapture(event);
        }}
      >
        {!embedded && account && <RoomResize room={roomRef} />}
        {typeof spaceRail === "function" ? spaceRail(connected ? voiceChannel?.spaceId : undefined) : spaceRail}
        <ChannelSidebar>
          <div className="sidebar-channels">{navigation}</div>
          <div className="voice-panel" data-voice={inCall ? state.phase : undefined}>
            {voiceDrawer}
            {accountShortcuts && <div className="account-shortcuts">{accountShortcuts}</div>}
            {voiceError && !audioPanel && !inlineVoiceError && (
              <div className="voice-dock">
                <p className="voice-error" role="alert">
                  <span>{voiceError}</span>
                  <button
                    type="button"
                    aria-label="Dismiss voice error"
                    title="Dismiss"
                    onClick={() => setVoiceError(undefined)}
                  >
                    <X aria-hidden="true" />
                  </button>
                </p>
              </div>
            )}
            <div className="call-account">
              {(() => {
                const selfSpeaking = inCall && state.selfId ? [{ id: state.selfId, muted: state.muted }] : [];
                const profileContent = (
                  <>
                    <Speaking store={speakingStore} people={selfSpeaking}>
                      {(speaking) => (
                        <span className="account-avatar" data-speaking={speaking ? "" : undefined}>
                          <Avatar person={account} name={identityName} />
                          {/* Your own avatar wears the moon while Do Not Disturb holds alerts back, and the
                              status you picked rather than waiting on the server to echo it. */}
                          {account && ownStatus === "dnd" ? (
                            <DoNotDisturbBadge />
                          ) : (
                            <PresenceDot
                              status={ownPresence(
                                account ? ownStatus : undefined,
                                accountPresence ? selfPresence : localPresence,
                                accountPresence && presenceLive,
                              )}
                              live={accountPresence ? presenceLive : true}
                            />
                          )}
                        </span>
                      )}
                    </Speaking>
                    <span className="account-label">
                      <strong className="account-name" title={identityName}>
                        {identityName || "Loading…"}
                      </strong>
                      {account && ownStatus && ownStatus !== "online" && (
                        <small className="account-dnd" title={ownStatus === "dnd" ? doNotDisturb.until : undefined}>
                          {statusNames[ownStatus]}
                        </small>
                      )}
                    </span>
                  </>
                );
                if (!account) {
                  return (
                    <button
                      className="account-profile"
                      type="button"
                      disabled={!identityReady}
                      aria-label="Sign in to edit your profile"
                      onClick={() => window.location.assign("/login")}
                    >
                      {profileContent}
                    </button>
                  );
                }
                return (
                  <AudioMenu
                    label={`Status and profile for ${identityName}`}
                    settings
                    className="account-profile-menu"
                    open={audioMenu === "profile"}
                    onOpenChange={(open) => setAudioMenu(open ? "profile" : undefined)}
                    menuRef={audioMenu === "profile" ? audioMenuRef : undefined}
                    trigger={({ open, panelId, toggle }) => (
                      <Tooltip
                        content={
                          open
                            ? undefined
                            : ownStatus === "dnd"
                              ? `Do Not Disturb · ${doNotDisturb.until}`
                              : "Set status or edit profile"
                        }
                      >
                        <button
                          className="account-profile"
                          type="button"
                          aria-label={`Status and profile for ${identityName}`}
                          aria-haspopup="menu"
                          aria-expanded={open}
                          aria-controls={open ? panelId : undefined}
                          onClick={toggle}
                        >
                          {profileContent}
                        </button>
                      </Tooltip>
                    )}
                  >
                    <StatusMenu onDone={() => setAudioMenu(undefined)} />
                    <div className="profile-menu-divider" />
                    <button
                      type="button"
                      className="profile-menu-edit"
                      onClick={() => {
                        setAudioMenu(undefined);
                        setProfileOpen(true);
                      }}
                    >
                      <User aria-hidden="true" />
                      Edit profile…
                    </button>
                  </AudioMenu>
                );
              })()}
              {!narrow && (
                <>
                  <div className={`voice-action-group${state.muted ? " active" : ""}`}>
                    <Tooltip content={muteTooltip}>
                      <button
                        type="button"
                        className={`voice-icon-button ${state.muted ? "active" : ""}`}
                        aria-disabled={muteLocked}
                        aria-label={state.muted ? "Unmute microphone" : "Mute microphone"}
                        aria-pressed={state.muted}
                        onClick={toggleMute}
                      >
                        {state.muted ? <MicOff aria-hidden="true" /> : <Mic aria-hidden="true" />}
                      </button>
                    </Tooltip>
                    <AudioMenu
                      label="Input Options"
                      open={audioMenu === "input"}
                      onOpenChange={(open) => setAudioMenu(open ? "input" : undefined)}
                      menuRef={audioMenu === "input" ? audioMenuRef : undefined}
                    >
                      <AudioDevicePicker
                        title="Microphone"
                        input
                        devices={devices}
                        value={deviceId}
                        disabled={controlsDisabled}
                        onChange={(id) => {
                          if (connected)
                            void act(
                              () => clientRef.current!.changeMicrophone(id),
                              () => setDeviceId(id),
                            );
                          else setDeviceId(id);
                        }}
                      />
                      <div className="volume-control output-volume">
                        <VolumeBar
                          label="Input"
                          name="Input volume"
                          value={state.inputVolume}
                          onChange={(value) => clientRef.current?.setInputVolume(value)}
                        />
                      </div>
                    </AudioMenu>
                  </div>
                  <div className={`voice-action-group${state.deafened ? " active" : ""}`}>
                    <Tooltip
                      content={
                        state.monitoring ? "Stop mic test to change deafen" : state.deafened ? "Undeafen" : "Deafen"
                      }
                    >
                      <button
                        type="button"
                        className={`voice-icon-button ${state.deafened ? "active" : ""}`}
                        aria-disabled={state.monitoring}
                        aria-label={state.deafened ? "Undeafen audio" : "Deafen audio"}
                        aria-pressed={state.deafened}
                        onClick={toggleDeafen}
                      >
                        {state.deafened ? <VolumeX aria-hidden="true" /> : <Headphones aria-hidden="true" />}
                      </button>
                    </Tooltip>
                    <AudioMenu
                      label="Output Options"
                      open={audioMenu === "output"}
                      onOpenChange={(open) => setAudioMenu(open ? "output" : undefined)}
                      menuRef={audioMenu === "output" ? audioMenuRef : undefined}
                    >
                      {outputSelectable ? (
                        <AudioDevicePicker title="Speaker" devices={devices} value={output} onChange={setOutput} />
                      ) : (
                        <p className="noise-status">Switch speakers in your system audio settings.</p>
                      )}
                      <div className="volume-control output-volume">
                        <VolumeBar
                          label="Output"
                          name="Output volume"
                          value={outputVolume}
                          onChange={setOutputVolume}
                        />
                      </div>
                    </AudioMenu>
                  </div>
                </>
              )}
              <div className="call-settings">
                <Tooltip content={settingsOpen ? undefined : "Settings"}>
                  <button
                    type="button"
                    className="call-settings-trigger"
                    aria-label="User Settings"
                    aria-haspopup="dialog"
                    aria-expanded={settingsOpen}
                    onClick={() => {
                      setAudioMenu(undefined);
                      setSettingsOpen(true);
                    }}
                  >
                    <Settings aria-hidden="true" />
                  </button>
                </Tooltip>
              </div>
            </div>
          </div>
        </ChannelSidebar>
        <div className="stage" inert={browsing}>
          {voiceActivity}
          {/* Microphones and shared computer sound; screens play in their viewer. */}
          {state.remoteMedia
            .filter((media) => media.kind !== "screen")
            .map((media) => (
              <AudioOutput
                key={media.trackId}
                stream={media.stream}
                muted={state.deafened || mutedParticipants.has(media.participantId)}
                output={output}
                volume={(outputVolume * (participantVolumes[media.participantId] ?? 100)) / 100}
                name={participantById.get(media.participantId)?.name ?? "Guest"}
              />
            ))}
          {screensHere && (
            <section className="screen-shares" aria-label="Screen shares">
              {state.screenShareNotice && <p className="screen-share-notice">{state.screenShareNotice}</p>}
              {sharers.map((person) => {
                const self = person.id === state.selfId;
                const personLabel = self ? "You" : personName(person);
                if (self && state.screenShare?.stream && !hideOwnSharePreview)
                  return (
                    <ScreenView
                      key={person.id}
                      self
                      name="Your screen"
                      stream={state.screenShare.stream}
                      audio={state.screenShare.audio}
                      onHidePreview={() => setHideOwnSharePreview(true)}
                      onClose={() => void act(() => clientRef.current!.stopScreenShare())}
                    />
                  );
                if (!self && state.watching?.includes(person.id))
                  return (
                    <ScreenView
                      key={person.id}
                      name={personName(person)}
                      stream={remoteScreenStreamByParticipant.get(person.id)}
                      onClose={() => void act(() => clientRef.current!.unwatchScreen(person.id))}
                    />
                  );
                return (
                  <div key={person.id} className="screen-share-card">
                    <span className="screen-share-icon" aria-hidden="true">
                      <ScreenShare />
                    </span>
                    <span>
                      <strong>{personLabel}</strong> {self ? "are" : "is"} sharing {self ? "your" : "their"} screen
                    </span>
                    {self && state.screenShare?.stream && (
                      <button type="button" className="secondary" onClick={() => setHideOwnSharePreview(false)}>
                        Show preview
                      </button>
                    )}
                    <button
                      type="button"
                      className={self ? "secondary" : "primary"}
                      aria-label={self ? undefined : `Watch ${personName(person)}’s screen`}
                      onClick={() =>
                        void act(() =>
                          self ? clientRef.current!.stopScreenShare() : clientRef.current!.watchScreen(person.id),
                        )
                      }
                    >
                      {self ? "Stop sharing" : "Watch"}
                    </button>
                  </div>
                );
              })}
            </section>
          )}
          {state.screenShare?.checkDeadline !== undefined && (
            <ShareCheck
              deadline={state.screenShare.checkDeadline}
              onKeep={() => void act(() => clientRef.current!.confirmScreenShare())}
              onStop={() => void act(() => clientRef.current!.stopScreenShare())}
            />
          )}
          {stage !== undefined ? (
            stage
          ) : (
            <Chat
              key={`${channel?.id ?? "general"}:${channelJoined}`}
              name={name}
              signedIn={!!account}
              accountId={account?.id}
              identityReady={identityReady && engaged}
              direct={channel?.direct}
              directPeerId={channel?.directPeerId}
              directPeer={channel?.directPeer}
              directGroup={channel?.directGroup}
              team={!!channel?.team}
              initialDirectUnread={initialDirectUnread}
              onReadCursor={onReadCursor}
              onMarkUnread={onMarkUnread}
              readActive={engaged && !browsing && chatReadActive}
              readOnly={!channelJoined}
              access={channel?.access}
              composerNotice={channelActions}
              composerBanner={chatComposerBanner}
              onBlockAuthor={onBlockAuthor}
              onOnlineChange={onChatOnlineChange}
              onThreadChange={threadChange}
              mentionMembers={mentionMembers}
              mentionDirectory={mentionDirectory}
              onMessagePerson={onMessagePerson}
              profileSpaces={profileSpaces}
              onOpenForward={onOpenForward}
              focusMessage={focusMessage}
              focusThread={focusThread}
              onSent={onSent}
              onInvitePeople={onInvitePeople}
              visitor={!!channel?.visitor}
              channelId={channel?.id}
              spaceId={channel?.direct ? undefined : spaceId}
              channelName={channel?.name}
              initialHistory={initialHistory}
              initialHistoryError={initialHistoryError}
              onHistoryChange={onHistoryChange}
              showTitle={!!channel || embedded}
              onAuthorChange={setChatAuthor}
              onLocalPresenceChange={accountPresence ? undefined : setLocalPresence}
              headerLeading={chatHeaderLeading}
              headerBelow={voiceStrip}
              headerSubtitle={headerSubtitle}
              headerMenu={chatHeaderMenu}
              headerCenter={chatHeaderSearch}
              headerActions={chatHeaderActions}
            />
          )}
        </div>
        {/* Over the conversation peeking beside Browse: a tap returns to it. */}
        {browsing && (
          <button
            type="button"
            className="navigation-return"
            aria-label="Close navigation"
            tabIndex={-1}
            onClick={onNavigationToggle}
          />
        )}
        {membersShown && (
          <>
            <button
              type="button"
              className="member-list-backdrop"
              aria-label="Close member list"
              onClick={handleCloseMembers}
            />
            {membersPanel(handleCloseMembers)}
          </>
        )}
      </section>
      <dialog
        ref={profileDialog}
        className="audio-dialog profile-dialog"
        aria-labelledby="profile-dialog-title"
        onKeyDown={dialogKeyDown}
        {...profileBackdrop}
        onCancel={(event) => {
          event.preventDefault();
          closeProfile();
        }}
      >
        <div className="audio-dialog-heading">
          <h2 id="profile-dialog-title">Edit profile</h2>
          <button
            type="button"
            className="voice-icon-button"
            aria-label="Close profile"
            title="Close"
            onClick={closeProfile}
          >
            <X aria-hidden="true" />
          </button>
        </div>
        {/* The body scrolls beneath a fixed heading, so a classic scrollbar's
            gutter never cuts the heading's divider short. */}
        <div className="audio-dialog-body">
          <LazyBoundary resetKey={profileOpen}>
            {profileOpen && account && (
              <ProfileForm
                ref={profileForm}
                account={account}
                onCancel={() => setProfileOpen(false)}
                onSaved={(updated) => {
                  setAccount(updated);
                  setName(updated.displayName ?? "");
                  setProfileOpen(false);
                }}
              />
            )}
          </LazyBoundary>
        </div>
      </dialog>
      <dialog
        ref={settingsDialog}
        className="audio-dialog settings-dialog"
        aria-labelledby="settings-dialog-title"
        onKeyDown={dialogKeyDown}
        {...settingsBackdrop}
        onCancel={(event) => {
          event.preventDefault();
          closeSettings();
        }}
      >
        <div className="audio-dialog-heading">
          <h2 id="settings-dialog-title">Settings</h2>
          <button
            type="button"
            className="voice-icon-button"
            aria-label="Close settings"
            title="Close"
            onClick={closeSettings}
          >
            <X aria-hidden="true" />
          </button>
        </div>
        <div className="audio-dialog-body settings-dialog-body">
          <LazyBoundary resetKey={settingsOpen}>
            {settingsOpen && (
              <SettingsSections
                account={account ?? undefined}
                identityName={identityName}
                identityReady={identityReady}
                activeTab={settingsTab}
                onTabChange={(next) => {
                  if (settingsTab === "voice" && next !== "voice" && (state.monitorStream || state.monitoring)) {
                    stopVoiceMonitor();
                  }
                  setSettingsTab(next);
                }}
                onEditProfile={() => setProfileOpen(true)}
                onWhatsNew={!embedded && signedIn ? () => setWhatsNewOpen(true) : undefined}
                voice={
                  <div className="voice-settings-stack">
                    {(actionError || voiceError) && (
                      <p className="call-error" role="alert">
                        {actionError || voiceError}
                      </p>
                    )}
                    <div className="audio-test-devices">
                      <div className="audio-device-card">
                        <AudioDevicePicker
                          title="Input · Microphone"
                          input
                          devices={devices}
                          value={deviceId}
                          disabled={actionPending}
                          onChange={(id) => {
                            if (connected || state.monitorStream) {
                              void act(
                                () => {
                                  if (connected) return clientRef.current!.changeMicrophone(id);
                                  clientRef.current!.stopLocalMicTest();
                                  return clientRef.current!.startLocalMicTest(id);
                                },
                                () => setDeviceId(id),
                              );
                            } else {
                              setDeviceId(id);
                            }
                          }}
                        />
                        <div className="volume-control">
                          <VolumeBar
                            label="Input"
                            name="Input volume"
                            value={state.inputVolume}
                            onChange={(value) => clientRef.current?.setInputVolume(value)}
                          />
                        </div>
                      </div>
                      <div className="audio-device-card">
                        <AudioDevicePicker
                          title="Output · Speaker"
                          devices={devices}
                          value={output}
                          disabled={!outputSelectable}
                          onChange={setOutput}
                        />
                        {!outputSelectable && (
                          <p className="noise-status">Switch speakers in your system audio settings.</p>
                        )}
                        <div className="volume-control">
                          <VolumeBar
                            label="Output"
                            name="Output volume"
                            value={outputVolume}
                            onChange={setOutputVolume}
                          />
                        </div>
                      </div>
                    </div>

                    <LazyBoundary resetKey={deviceId}>
                      <MicPlayback
                        key={deviceId}
                        stream={state.monitorStream}
                        preparing={actionPending}
                        onRequestMonitor={
                          identityReady && !controlsDisabled && state.phase !== "leaving"
                            ? startVoiceMonitor
                            : undefined
                        }
                        output={output}
                        volume={outputVolume}
                        processingStrength={state.voiceProcessingStrength ?? DEFAULT_VOICE_PROCESSING_STRENGTH}
                        onProcessingStrengthChange={(strength) =>
                          clientRef.current?.setVoiceProcessingStrength(strength)
                        }
                      />
                    </LazyBoundary>

                    <fieldset>
                      <label>
                        <input
                          type="checkbox"
                          role="switch"
                          checked={voiceSendOnStop}
                          onChange={(event) => setVoiceSendOnStop(event.target.checked)}
                        />
                        <span>
                          <strong>Send voice messages immediately</strong>
                          <small>
                            Send as soon as you stop recording. When off, recordings stay in the composer so you can
                            review them first.
                          </small>
                        </span>
                      </label>
                    </fieldset>

                    {(state.diagnostics || account?.debugEnabled) && (
                      <div className="voice-diagnostics-footer">
                        {state.diagnostics && (
                          <button
                            type="button"
                            className="privacy-notification-enable"
                            onClick={() => setAudioPanel("connection")}
                          >
                            Connection details
                          </button>
                        )}
                        {account?.debugEnabled && (
                          <details>
                            <summary>Audio diagnostics</summary>
                            <LazyBoundary>
                              <AudioDiagnostics client={clientRef.current} />
                            </LazyBoundary>
                          </details>
                        )}
                      </div>
                    )}
                  </div>
                }
              />
            )}
          </LazyBoundary>
        </div>
      </dialog>
      {!embedded && (
        <WhatsNew
          ready={signedIn && identityReady}
          blocked={
            (state.phase !== "idle" && state.phase !== "failed") ||
            !!audioPanel ||
            !!audioMenu ||
            profileOpen ||
            settingsOpen
          }
          manualOpen={whatsNewOpen}
          onManualClose={() => setWhatsNewOpen(false)}
        />
      )}
      <dialog
        ref={audioDialog}
        className="audio-dialog"
        data-panel={audioPanel}
        aria-labelledby="audio-dialog-title"
        onKeyDown={dialogKeyDown}
        onPointerDown={(event) => {
          if (event.target !== event.currentTarget) return;
          const bounds = event.currentTarget.getBoundingClientRect();
          if (
            event.clientX < bounds.left ||
            event.clientX > bounds.right ||
            event.clientY < bounds.top ||
            event.clientY > bounds.bottom
          ) {
            event.preventDefault();
            closeAudioPanel();
          }
        }}
        onCancel={(event) => {
          event.preventDefault();
          closeAudioPanel();
        }}
      >
        <div className="audio-dialog-heading">
          <h2 id="audio-dialog-title">Connection details</h2>
          <button
            type="button"
            className="voice-icon-button"
            aria-label="Close connection details"
            title="Close"
            onClick={closeAudioPanel}
          >
            <X aria-hidden="true" />
          </button>
        </div>
        <div className="audio-dialog-body">
          {audioPanel === "connection" &&
            (state.diagnostics ? (
              <ConnectionDiagnostics diagnostics={state.diagnostics} />
            ) : (
              <p className="noise-status">Join voice to see connection details.</p>
            ))}
        </div>
      </dialog>
    </Root>
  );
}
