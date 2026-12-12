import deafenSound from "../../../../shared/sounds/voice-deafen.wav";
import joinSound from "../../../../shared/sounds/voice-join.wav";
import leaveSound from "../../../../shared/sounds/voice-leave.wav";
import muteSound from "../../../../shared/sounds/voice-mute.wav";
import noAnswerSound from "../../../../shared/sounds/voice-no-answer.wav";
import peerJoinSound from "../../../../shared/sounds/voice-peer-join.wav";
import peerLeaveSound from "../../../../shared/sounds/voice-peer-leave.wav";
import ringSound from "../../../../shared/sounds/voice-ring.wav";
import ringtoneSound from "../../../../shared/sounds/voice-ringtone.wav";
import undeafenSound from "../../../../shared/sounds/voice-undeafen.wav";
import unmuteSound from "../../../../shared/sounds/voice-unmute.wav";
import type { CallPhase, Participant } from "./types.ts";

export type VoiceSound =
  | "join"
  | "leave"
  | "peer-join"
  | "peer-leave"
  | "mute"
  | "unmute"
  | "deafen"
  | "undeafen"
  | "ring"
  | "ringtone"
  | "no-answer";

const sounds: Record<VoiceSound, string> = {
  join: joinSound,
  leave: leaveSound,
  "peer-join": peerJoinSound,
  "peer-leave": peerLeaveSound,
  mute: muteSound,
  unmute: unmuteSound,
  deafen: deafenSound,
  undeafen: undeafenSound,
  ring: ringSound,
  ringtone: ringtoneSound,
  "no-answer": noAnswerSound,
};

/** A short voice chime on the chosen speaker ("" is the system default), at the call's output volume (percent). */
export function playVoiceSound(sound: VoiceSound, output = "", volume = 100): () => void {
  if (typeof Audio === "undefined" || volume <= 0) return () => undefined;
  let stopped = false;
  const audio = new Audio(sounds[sound]);
  audio.volume = Math.min(1, volume / 100);
  const routed = output && "setSinkId" in audio ? audio.setSinkId(output).catch(() => undefined) : Promise.resolve();
  void routed
    .then(() => {
      if (!stopped) return audio.play();
    })
    .catch(() => undefined);
  return () => {
    stopped = true;
    audio.pause();
    audio.currentTime = 0;
  };
}

/**
 * Repeats a ring until the returned stopper is called (accept, decline, someone
 * joining, hangup or timeout): the gentle pulse while you call someone, or the
 * ringtone while someone calls you.
 */
export function startVoiceRing({
  sound = "ring",
  output = "",
  volume = 100,
  initialDelayMs = 0,
  intervalMs = 3_000,
}: {
  sound?: "ring" | "ringtone";
  output?: string;
  volume?: number;
  initialDelayMs?: number;
  intervalMs?: number;
} = {}): () => void {
  if (typeof Audio === "undefined" || volume <= 0) return () => undefined;
  let stopped = false;
  let stopPulse: () => void = () => undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const ring = () => {
    if (stopped) return;
    stopPulse();
    stopPulse = playVoiceSound(sound, output, volume);
    timer = setTimeout(ring, intervalMs);
  };
  if (initialDelayMs > 0) timer = setTimeout(ring, initialDelayMs);
  else ring();
  return () => {
    stopped = true;
    if (timer !== undefined) clearTimeout(timer);
    stopPulse();
  };
}

export interface VoiceSoundState {
  phase: CallPhase;
  selfId?: string;
  muted?: boolean;
  deafened: boolean;
  participants: Participant[];
}

/**
 * The chime one call update plays: yours when you get in or leave (a cancelled
 * join stays silent), subtle foley when you toggle mute or deafen while in a
 * call, and distinct quieter cues as others join or leave while you are in and
 * not deafened. A reconnect keeps quiet, so only real arrivals and departures sound.
 */
export function voiceSoundFor(before: VoiceSoundState, after: VoiceSoundState): VoiceSound | undefined {
  const inCall = (phase: CallPhase) => phase === "connected" || phase === "reconnecting";
  const active = (phase: CallPhase) => phase === "joining" || inCall(phase);
  if (before.phase === "joining" && after.phase === "connected") return "join";
  if (inCall(before.phase) && !inCall(after.phase)) return "leave";
  if (active(before.phase) && active(after.phase)) {
    if (before.deafened !== after.deafened) return after.deafened ? "deafen" : "undeafen";
    if (before.muted !== undefined && after.muted !== undefined && before.muted !== after.muted) {
      return after.muted ? "mute" : "unmute";
    }
  }
  if (before.phase !== "connected" || after.phase !== "connected" || after.deafened) return;
  if (!before.selfId || before.selfId !== after.selfId) return;
  const others = (state: VoiceSoundState) =>
    new Set(state.participants.filter((person) => person.id !== state.selfId).map((person) => person.id));
  const was = others(before);
  const now = others(after);
  if ([...now].some((id) => !was.has(id))) return "peer-join";
  if ([...was].some((id) => !now.has(id))) return "peer-leave";
}
