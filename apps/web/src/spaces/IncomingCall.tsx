import { useEffect, useRef } from "react";
import { Phone, PhoneOff } from "lucide-react";
import Avatar, { type AvatarPerson } from "../components/Avatar";
import { watchPresence } from "../media/presence";
import { startVoiceRing } from "../media/voice-sounds";

/** A DM call ringing for you, from a `voice.started` notification without a space. */
export interface Ringing {
  notificationId: string;
  conversationId: string;
  title: string;
  body: string;
  caller?: AvatarPerson;
  /** When the call rang, by this device's clock. */
  at: number;
}

/** How long a call rings before it gives up. */
export const RING_MS = 45_000;

/** The ringing call from a live notification, or undefined when it isn't one. */
export function ringingFrom(value: unknown, now = Date.now()): Ringing | undefined {
  const event = value as {
    type?: string;
    kind?: string;
    notificationId?: unknown;
    conversationId?: unknown;
    spaceId?: unknown;
    title?: unknown;
    body?: unknown;
    senderId?: unknown;
    senderAvatarId?: unknown;
    senderAvatarUrl?: unknown;
    createdAt?: unknown;
  } | null;
  if (
    event?.type !== "notification.created" ||
    event.kind !== "voice.started" ||
    event.spaceId !== undefined ||
    typeof event.conversationId !== "string" ||
    !/^[A-Za-z0-9]{12}$/.test(event.conversationId) ||
    typeof event.notificationId !== "string" ||
    typeof event.title !== "string" ||
    typeof event.body !== "string"
  )
    return;
  // A replayed call that has already stopped ringing stays quiet.
  const age = now - Date.parse(String(event.createdAt));
  if (!Number.isFinite(age) || age < -30_000 || age > RING_MS) return;
  return {
    notificationId: event.notificationId,
    conversationId: event.conversationId,
    title: event.title,
    body: event.body,
    caller: {
      id: typeof event.senderId === "string" ? event.senderId : undefined,
      avatarId: typeof event.senderAvatarId === "number" ? event.senderAvatarId : undefined,
      avatarUrl: typeof event.senderAvatarUrl === "string" ? event.senderAvatarUrl : undefined,
    },
    at: now - Math.max(0, age),
  };
}

/**
 * The incoming call card: Accept opens the DM and joins its call; Decline only
 * stops it ringing here. It goes away by itself once the call empties or after
 * {@link RING_MS}.
 */
export default function IncomingCall({
  call,
  onAccept,
  onDecline,
}: {
  call: Ringing;
  onAccept: () => void;
  onDecline: () => void;
}) {
  const decline = useRef(onDecline);
  decline.current = onDecline;
  useEffect(() => {
    const stopRing = startVoiceRing({ sound: "ringtone", initialDelayMs: 0, intervalMs: 3_000 });
    const timer = setTimeout(() => decline.current(), Math.max(0, call.at + RING_MS - Date.now()));
    // Stop ringing when everyone has left. The caller joined before it rang,
    // so an empty room right away is a call that already ended.
    let seen = false;
    const stop = watchPresence(
      (snapshot) => {
        if (snapshot.participants.length > 0) seen = true;
        else if (seen || Date.now() - call.at > 5_000) decline.current();
      },
      () => undefined,
      `/api/channels/${encodeURIComponent(call.conversationId)}/media`,
    );
    return () => {
      stopRing();
      clearTimeout(timer);
      stop();
    };
  }, [call.notificationId, call.conversationId, call.at]);
  useEffect(() => {
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) decline.current();
    };
    window.addEventListener("keydown", escape);
    return () => window.removeEventListener("keydown", escape);
  }, []);
  return (
    <div
      className="incoming-call"
      role="alertdialog"
      aria-labelledby="incoming-call-title"
      aria-describedby="incoming-call-body"
    >
      <span className="incoming-call-avatar">
        <Avatar person={call.caller} name={call.title} />
      </span>
      <div className="incoming-call-text">
        <strong id="incoming-call-title">{call.title}</strong>
        <span id="incoming-call-body">{call.body}</span>
      </div>
      <div className="incoming-call-actions">
        <button
          type="button"
          className="incoming-call-decline"
          aria-label="Decline call"
          title="Decline"
          onClick={onDecline}
        >
          <PhoneOff aria-hidden="true" />
        </button>
        <button
          type="button"
          className="incoming-call-accept"
          aria-label="Accept call"
          title="Accept"
          onClick={onAccept}
        >
          <Phone aria-hidden="true" />
        </button>
      </div>
    </div>
  );
}
