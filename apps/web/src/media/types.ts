import type { PersonPicture } from "../account/pictures.ts";
import type { AudioSetup, NoiseSuppression } from "./microphone";

export type CallPhase = "idle" | "joining" | "connected" | "reconnecting" | "leaving" | "failed";
/** A microphone, or a screen share's video and computer sound. */
export type MediaKind = "microphone" | "screen" | "screenAudio";

export interface CallTrack {
  id: string;
  kind: MediaKind;
}

export interface Participant extends PersonPicture {
  id: string;
  avatarId?: number | null;
  name: string;
  muted: boolean;
  deafened: boolean;
  /** Joined without a microphone: hears the call, sends nothing. Absent from older servers. */
  listening?: boolean;
  /** Sharing their screen; rosters without tracks (presence) carry this instead. */
  sharing?: boolean;
  /** In presence only: your own account, on this or another device. */
  own?: boolean;
  tracks: CallTrack[];
}

export interface CallSnapshot {
  participants: Participant[];
  /** Continuous occupied voice session, in UTC Unix milliseconds. */
  sessionStartedAt?: number | null;
}

/** What the API lets this call share, sent with every join. */
export interface ScreenShareSettings {
  /** Simultaneous shares per call; 0 means sharing is off. */
  maxShares: number;
  maxHeight: number;
  maxFrameRate: number;
  maxBitrateKbps: number;
  /** "Still sharing?" appears this long after starting or last answering, */
  checkAfterSeconds: number;
  /** and the share stops when nobody answers within this. */
  answerWithinSeconds: number;
}

/** Your own screen share while it runs. */
export interface OwnScreenShare {
  /** The server accepted it; until then it is starting. */
  published: boolean;
  /** It carries the computer's sound. */
  audio: boolean;
  /** Local capture stream for live self-preview (never pulled back from the SFU). */
  stream?: MediaStream;
  /** "Still sharing?" is showing and the share stops at this time (Unix ms). */
  checkDeadline?: number;
}

export interface JoinResponse {
  token: string;
  /** Absent from APIs without screen sharing. */
  screenShare?: ScreenShareSettings;
  id: string;
  iceServers: RTCIceServer[];
  turn?: TurnGeneration;
  /** Present when the API published the join's microphone offer in the same request. */
  publish?: SessionDescriptionResponse;
  /** Everyone already publishing, pulled into a receive-only session during join. */
  receive?: BatchSubscribeResponse;
  /** The join adopted the warm sessions whose ticket it sent. */
  warm?: boolean;
}

export interface TurnGeneration {
  generation: string;
  refreshAfterMs: number;
  expiresInMs: number;
}

export interface TurnResponse {
  iceServers: RTCIceServer[];
  turn: TurnGeneration;
}

export interface SessionDescriptionResponse {
  sessionDescription?: RTCSessionDescriptionInit;
  tracks?: Array<{ mid: string }>;
  requiresImmediateRenegotiation?: boolean;
}

/** A batched pull: allocated receiving MIDs plus sources that cannot be pulled yet. */
export interface BatchSubscribeResponse {
  sessionDescription?: RTCSessionDescriptionInit;
  tracks?: Array<{ trackId: string; mid: string }>;
  gone?: string[];
  requiresImmediateRenegotiation?: boolean;
}

export interface RemoteMedia {
  trackId: string;
  participantId: string;
  kind: MediaKind;
  stream: MediaStream;
}

export interface ConnectionDiagnostics {
  join: string;
  /** Microphone capture and the join request run concurrently; both are measured from Join. */
  microphoneMs: number;
  /** Hardware open vs. audio processing, e.g. "device 150 ms · processing 30 ms". */
  microphoneDetail?: string;
  sessionMs: number;
  signalingMs: number;
  transportMs: number;
  iceMs?: number;
  rosterMs: number;
  /** From Join until audio from the people already present can play; set shortly after Joined. */
  hearingMs?: number;
  /** Connectivity checks on the selected candidate pair, first sampled after joining. */
  checks?: string;
  receivedBytes: number;
  sentBytes: number;
  receiveBitrate: number;
  sendBitrate: number;
  packetsLost: number;
  maxJitterMs: number;
  roundTripMs: number;
  route: "relay" | "direct" | "unknown";
}

export interface CallViewState {
  phase: CallPhase;
  muted: boolean;
  deafened: boolean;
  /** Connected with no microphone open: muted, and shown to others as listening. */
  listening?: boolean;
  /** Why the call joined listening (no microphone could be opened at join). */
  listeningReason?: string;
  stateSyncPending?: boolean;
  liveUpdatesPending?: boolean;
  inputVolume: number;
  monitoring: boolean;
  monitorStream?: MediaStream;
  selfId?: string;
  localMedia?: MediaStream;
  participants: Participant[];
  sessionStartedAt?: number | null;
  remoteMedia: RemoteMedia[];
  /** Absent before joining and from APIs without screen sharing. */
  screenShareSettings?: ScreenShareSettings;
  screenShare?: OwnScreenShare;
  /** Participants whose screen this tab is watching. */
  watching?: string[];
  /** Why your share ended without you stopping it. */
  screenShareNotice?: string;
  error?: string;
  diagnostics?: ConnectionDiagnostics;
  noiseSuppression?: NoiseSuppression;
  audioSetup?: AudioSetup;
  voiceProcessingStrength?: number;
  noiseSuppressionStatus?: string;
  /** The input the client asks for by exact ID; empty for the system default. */
  microphoneDeviceId?: string;
}
