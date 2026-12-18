import { captureMicrophone, type AudioSetup, type Microphone, type NoiseSuppression } from "./microphone.ts";
import { appGateway, GatewayError } from "../gateway/client.ts";
import { NoiseAssets } from "./noise-assets.ts";
import { DpdfnetPreparation, prefetchDpdfnet } from "./dpdfnet-preparation.ts";
import { provideCallAudio } from "./call-audio.ts";
import { closeWarmVoice, takeWarmVoice } from "./warm.ts";
import { EventConnection } from "./event-connection.ts";
import { localDescription, preferOpus, waitFor, withOpusDtx } from "./rtc.ts";
import { TurnRenewal } from "./turn-renewal.ts";
import { clampVoiceProcessingStrength, DEFAULT_VOICE_PROCESSING_STRENGTH } from "./voice-processing.ts";
export { waitFor } from "./rtc.ts";
import type {
  BatchSubscribeResponse,
  CallSnapshot,
  ConnectionDiagnostics,
  CallViewState,
  JoinResponse,
  CallTrack,
  MediaKind,
  OwnScreenShare,
  Participant,
  RemoteMedia,
  ScreenShareSettings,
  SessionDescriptionResponse,
} from "./types";

interface PreparedPublication {
  pc: RTCPeerConnection;
  transceiver: RTCRtpTransceiver;
  offer: RTCSessionDescriptionInit;
  mid: string;
}

const CONNECT_TIMEOUT_MS = 12_000;
const SHARE_ROSTER_GRACE_MS = 5_000;
const MAX_REJOINS = 8;
const FETCH_TIMEOUT_MS = 25_000;
const SNAPSHOT_TIMEOUT_MS = 5_000;
const CONTROL_RECOVERY_MS = 30_000;
const DISCONNECT_GRACE_MS = 10_000;
// An input reopened after a loss that ends again this soon is not reopened again.
const MICROPHONE_RECOVERY_WINDOW_MS = 10_000;
const MICROPHONE_DISCONNECTED =
  "Your microphone disconnected. Connect a microphone or choose another input and try again.";
const LISTENING_STATUS = "Listening only · no microphone";
/**
 * Re-checks for a listed source that cannot be pulled yet. A newcomer's track is
 * listed at publication but pullable only once its transport sends media, which
 * usually takes 0.3–3 s, so check densely early and back off to the same ~16 s
 * window. A refused pull allocates nothing and needs no renegotiation.
 */
const PULL_RETRY_DELAYS_MS = [250, 250, 500, 500, 1_000, 2_000, 4_000, 8_000];

class CallApiError extends Error {
  readonly status: number;
  readonly code?: string;
  constructor(message: string, status: number, code?: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

function message(error: unknown) {
  if (error instanceof DOMException && error.name === "NotAllowedError") {
    return "Microphone permission was denied. Allow access and try again.";
  }
  if (error instanceof DOMException && (error.name === "NotFoundError" || error.name === "OverconstrainedError")) {
    return "No microphone is available. Connect a microphone or choose another input and try again.";
  }
  if (error instanceof DOMException && error.name === "NotReadableError") {
    return "Your microphone could not be opened. Check whether another app is using it and try again.";
  }
  return error instanceof Error ? error.message : "The call could not continue.";
}

/**
 * The browser could not open any microphone: none, permission denied, busy, or
 * no capture API at all (an insecure page). Audio processing failures are not
 * this; they fail the join rather than hide a broken selected enhancer.
 */
function microphoneUnavailable(error: unknown) {
  if (typeof navigator === "undefined" || typeof navigator.mediaDevices?.getUserMedia !== "function") return true;
  return (
    error instanceof DOMException &&
    ["NotAllowedError", "SecurityError", "NotFoundError", "OverconstrainedError", "NotReadableError"].includes(
      error.name,
    )
  );
}

/** Why a join that could not open a microphone is listening, and how to talk. */
function listeningMessage(error: unknown) {
  const name = error instanceof DOMException ? error.name : undefined;
  if (name === "NotAllowedError" || name === "SecurityError")
    return "Microphone access is blocked, so you joined to listen. Allow microphone access, then unmute to talk.";
  if (name === "NotFoundError" || name === "OverconstrainedError")
    return "No microphone was found, so you joined to listen. Connect one, then unmute to talk.";
  return "Your microphone could not be opened, so you joined to listen. Unmute to try again.";
}

/** Why an unmute without a microphone could not open one; the call keeps listening. */
function stillListeningMessage(error: unknown) {
  const name = error instanceof DOMException ? error.name : undefined;
  const cause =
    name === "NotAllowedError" || name === "SecurityError"
      ? "Microphone access is still blocked. Allow it, then unmute again."
      : name === "NotFoundError" || name === "OverconstrainedError"
        ? "No microphone was found. Connect one, then unmute again."
        : name === "NotReadableError"
          ? "Your microphone could not be opened. Check whether another app is using it, then unmute again."
          : message(error);
  return `${cause} You’re still listening, muted.`;
}

/** A short, secret-free cause for diagnostics: an API status or an error name. */
function reconnectReason(context: string, error: unknown) {
  if (error instanceof CallApiError)
    return `${context} failed: HTTP ${error.status}${error.code ? ` ${error.code}` : ""}`;
  return `${context} failed: ${error instanceof Error ? error.name : "error"}`;
}

/** The MID of the offer's audio section; a warm offer also has a data section first. */
function audioMid(sdp: string | undefined) {
  const section = (sdp ?? "").split(/(?=^m=)/m).find((part) => part.startsWith("m=audio "));
  return /^a=mid:(\S+)/m.exec(section ?? sdp ?? "")?.[1];
}

/**
 * Whether shared sound can't contain this call: another tab's audio, or system
 * audio the browser filtered this tab out of (`restrictOwnAudio`).
 */
function ownSoundExcluded(video: MediaStreamTrack | undefined, sound: MediaStreamTrack) {
  const surface = (video?.getSettings() as { displaySurface?: string } | undefined)?.displaySurface;
  if (surface === "browser") return true;
  return (sound.getSettings() as { restrictOwnAudio?: boolean }).restrictOwnAudio === true;
}

function transientControlError(error: unknown) {
  return error instanceof CallApiError
    ? error.status === 408 || error.status === 429 || error.status >= 500
    : error instanceof TypeError || (error instanceof DOMException && error.name === "AbortError");
}

/** Explicit admission rejection before any Cloudflare mutation occurred. */
function preMutationDraining(error: unknown) {
  return (
    error instanceof CallApiError &&
    error.status === 503 &&
    (error.code === "api_draining" || error.code === "gateway_draining")
  );
}

/** Pre-mutation refusal that leaves the peer connection and server session intact. */
function shareRefusedBeforeProvider(error: unknown) {
  return (error instanceof CallApiError && error.status < 500 && error.status !== 408) || preMutationDraining(error);
}

function sleepAbortable(ms: number, signal: AbortSignal) {
  let timer: number | undefined;
  let abort!: () => void;
  return new Promise<void>((resolve, reject) => {
    abort = () => reject(signal.reason);
    timer = window.setTimeout(resolve, ms);
    signal.addEventListener("abort", abort, { once: true });
    if (signal.aborted) abort();
  }).finally(() => {
    window.clearTimeout(timer);
    signal.removeEventListener("abort", abort);
  });
}

const MEDIA_OPERATIONS = new Set([
  "join",
  "prepare",
  "warm",
  "state",
  "leave",
  "snapshot",
  "publish",
  "subscribe",
  "negotiate",
  "close",
  "share",
  "share-confirm",
  "share-stop",
  "turn",
  "restart-ice",
  "restart-ice-ack",
  "status",
]);

const PREPARE_INTERVAL_MS = 4_000;
const prepared = new Map<string, number>();

/**
 * Asks the API to create a signed-in member's provider session and TURN
 * credentials moments before they join a channel, so Join skips both provider
 * calls. Call it on intent (pointer over or focus on Join). Cloudflare drops an
 * unused session within 10-15 s, so the API keeps it for 8 s; this reissues at
 * most every 4 s per channel. Best effort: failures only mean an ordinary join.
 */
export function prepareVoiceJoin(apiRoot: string) {
  const channelId = channelFromRoot(apiRoot);
  if (!channelId || typeof window === "undefined") return; // The public demo creates on join.
  const now = Date.now();
  if (now - (prepared.get(apiRoot) ?? -Infinity) < PREPARE_INTERVAL_MS) return;
  if (prepared.size >= 64) {
    for (const [key, at] of prepared) {
      if (now - at >= PREPARE_INTERVAL_MS) prepared.delete(key);
    }
  }
  prepared.set(apiRoot, now);
  void appGateway()
    .command({ method: "media.prepare", channelId, body: {}, timeoutMs: 5_000 })
    .catch(() => undefined);
}

function channelFromRoot(apiRoot: string) {
  const match = /^\/api\/channels\/([^/]+)\/media$/.exec(apiRoot);
  return match ? decodeURIComponent(match[1]) : undefined;
}

export class PublicCallClient {
  private pc?: RTCPeerConnection;
  private token?: string;
  private name = "Guest";
  private selfId?: string;
  private phase: CallViewState["phase"] = "idle";
  private participants: Participant[] = [];
  private remoteMedia = new Map<string, RemoteMedia>();
  private localMedia?: MediaStream;
  private shareSettings?: ScreenShareSettings;
  private screenShare?: OwnScreenShare & {
    stream: MediaStream;
    transceivers: RTCRtpTransceiver[];
    trackId?: string;
    publishedAt?: number;
    checkTimer?: number;
    stopTimer?: number;
  };
  private screenShareNotice?: string;
  /** Participants whose screen share this tab pulls. */
  private watching = new Set<string>();
  /** `track` is absent while listening: the publication exists, but nothing captures or sends. */
  private senders = new Map<MediaKind, { sender: RTCRtpSender; mid: string; track?: MediaStreamTrack }>();
  private subscriptions = new Map<string, string>();
  private queue: Promise<unknown> = Promise.resolve();
  private mediaQueue: Promise<unknown> = Promise.resolve();
  private pollTimer?: number;
  private reconnectTimer?: number;
  private disconnectTimer?: number;
  private turnRenewal?: TurnRenewal;
  private pollRetryTimer?: number;
  private unavailableRetryTimer?: number;
  private unavailableRetries = 0;
  private batchUnsupported = false;
  /** Receive-only connection holding every subscription, when the API made one. */
  private receivePc?: RTCPeerConnection;
  private receiveUnsupported = false;
  private receiveDisconnectTimer?: number;
  /** Received tracks whose owner is not in a roster yet (join-time pulls arrive first). */
  private unassignedMedia = new Map<string, MediaStream>();
  private eventRetryTimer?: number;
  private eventRetryAttempts = 0;
  private eventDrainRetries = 0;
  private controlFailedSince?: number;
  private stateDirty = false;
  private stateRevision = 0;
  private statePromise?: Promise<void>;
  private stateRetryTimer?: number;
  private snapshotPromise?: Promise<boolean>;
  private generation = 0;
  private reconnects = 0;
  private lastReconnect?: {
    reason: string;
    at: string;
    phase: string;
    peer?: string;
    receivePeer?: string;
    participants: number;
    subscriptions: number;
  };
  private muted = false;
  private deafened = false;
  private mutedBeforeDeafen?: boolean;
  private inputVolume = 100;
  private monitoring = false;
  private monitorStream?: MediaStream;
  private localTestTrack?: MediaStreamTrack;
  private localTestGeneration = 0;
  private localTestController?: AbortController;
  private stateBeforeMonitoring?: { muted: boolean; deafened: boolean };
  private pollPromise?: Promise<void>;
  private pollAgain = false;
  private pendingSnapshot?: CallSnapshot & { revision?: number };
  private sessionStartedAt?: number | null;
  private joinStartedAt?: number;
  private pushedSnapshotVersion = 0;
  private snapshotInvalidation = 0;
  private latestRevision?: number;
  private events?: EventConnection;
  private microphoneDeviceId?: string;
  /**
   * No input is open: none could be opened at join (listening) or the capture
   * died and none replaced it. The call stays muted and others see it listening.
   */
  private microphoneLost = false;
  /** Why this join is listening, shown until a microphone opens or the call ends. */
  private listeningReason?: string;
  private microphoneRecovery?: Promise<void>;
  private microphoneRecovered?: { track: MediaStreamTrack; at: number };
  private statsTimer?: number;
  private statsVisibilityListener?: () => void;
  private diagnostics?: ConnectionDiagnostics;
  // Stats keep sampling (rates need the previous sample) but re-render the
  // call each second only while Connection details shows them.
  private diagnosticsWatched = false;
  private previousStats?: { received: number; sent: number; sampledAt: number };
  private mediaDetail?: object;
  private noiseSuppression: NoiseSuppression = "dpdfnet8";
  private audioSetup: AudioSetup = "headphones";
  private voiceProcessingStrength = DEFAULT_VOICE_PROCESSING_STRENGTH;
  private microphoneStatus?: string;
  private captureAttempt: "not-started" | "opening" | "opened" | "failed" = "not-started";
  private captureError?: string;
  private captures = new Map<MediaStreamTrack, Microphone>();
  private captureController = new AbortController();
  private joinTiming?: Omit<
    ConnectionDiagnostics,
    | "receivedBytes"
    | "sentBytes"
    | "receiveBitrate"
    | "sendBitrate"
    | "packetsLost"
    | "maxJitterMs"
    | "roundTripMs"
    | "route"
  >;
  private readonly noiseAssets = new NoiseAssets();
  private readonly dpdfnet = new DpdfnetPreparation();
  private readonly apiRoot: string;
  private readonly fetchTransport?: typeof fetch;

  private readonly changed: (state: CallViewState) => void;
  private releaseCallAudio?: () => void;
  constructor(changed: (state: CallViewState) => void, apiRoot = "/api/media", fetchTransport?: typeof fetch) {
    this.changed = changed;
    this.apiRoot = apiRoot;
    this.fetchTransport = fetchTransport;
    // Voice messages record with this call's processing and borrow its model.
    this.releaseCallAudio = provideCallAudio(() => ({
      noiseSuppression: this.noiseSuppression,
      audioSetup: this.audioSetup,
      voiceProcessingStrength: this.voiceProcessingStrength,
      live: this.captures.size > 0 || (this.phase !== "idle" && this.phase !== "failed"),
      assets: this.noiseAssets,
      dpdfnet: this.dpdfnet,
      prepare: () => this.prepareMicrophone(),
    }));
  }

  /** Carry user intent to a new channel without sharing session capabilities or media. */
  /** Detaches any warmed or in-flight DPDFNet worker before destroy() so a
   * replacement client (e.g. joining a different channel) can adopt it without
   * compiling the noise suppression engine and model twice. */
  detachPreparedNoise() {
    return this.dpdfnet.detach();
  }

  adoptPreparedNoise(prepared: ReturnType<DpdfnetPreparation["detach"]>) {
    this.dpdfnet.adopt(prepared);
  }

  /** Suspend the capture AudioContext + DPDFNet worker while muted or deafened
   * (unless mic monitoring is active) so neural denoising burns 0% CPU when muted. */
  private syncCapturePower() {
    const microphone = this.senders.get("microphone")?.track;
    const capture = microphone ? this.captures.get(microphone) : undefined;
    if (!capture) return;
    if (this.monitoring || (this.readyToTalk && !this.muted && !this.deafened)) {
      void capture.resume();
    } else {
      void capture.pause();
    }
  }

  copyAudioPreferencesFrom(previous: PublicCallClient) {
    this.muted = previous.muted;
    this.deafened = previous.deafened;
    this.mutedBeforeDeafen = previous.mutedBeforeDeafen;
    this.inputVolume = previous.inputVolume;
    this.voiceProcessingStrength = previous.voiceProcessingStrength;
    this.noiseSuppression = previous.noiseSuppression;
    this.audioSetup = previous.audioSetup;
    this.emit();
  }

  /** Downloads the noise model into the HTTP cache for a later join: nothing is compiled or kept. */
  prefetchMicrophone() {
    if (this.noiseSuppression === "dpdfnet8") prefetchDpdfnet();
  }

  /** Call when a capture is expected soon (the pointer or focus reaches Join). */
  prepareMicrophone() {
    // Download/compile only: no permission prompt, hardware capture or AudioContext.
    // An unused DPDFNet spare stops by itself (SPARE_IDLE_MS).
    if (this.phase !== "idle") return; // Do not hold a spare model alongside an active capture.
    if (this.noiseSuppression === "dpdfnet8") {
      void this.dpdfnet.prepare().catch(() => undefined);
      return;
    }
    this.dpdfnet.stop();
    if (this.noiseSuppression === "rnnoise") {
      void this.noiseAssets.load("rnnoise").catch(() => undefined);
      this.noiseAssets.scheduleEvict();
    } else if (this.noiseSuppression.startsWith("deepfilter")) {
      void this.noiseAssets.load("deepfilter").catch(() => undefined);
      this.noiseAssets.scheduleEvict();
    }
  }

  private emit(error?: string) {
    const microphoneTrack = this.senders.get("microphone")?.track;
    const capture = microphoneTrack ? this.captures.get(microphoneTrack) : undefined;
    this.changed({
      phase: this.phase,
      muted: this.muted,
      deafened: this.deafened,
      listening: this.phase === "connected" && this.microphoneLost,
      listeningReason: this.phase === "connected" && this.microphoneLost ? this.listeningReason : undefined,
      stateSyncPending: this.phase === "connected" && this.stateDirty,
      liveUpdatesPending: this.phase === "connected" && !this.events?.connected,
      inputVolume: this.inputVolume,
      monitoring: this.monitoring,
      monitorStream: this.monitorStream,
      selfId: this.selfId,
      localMedia: this.localMedia,
      participants: this.participants,
      sessionStartedAt:
        this.phase === "joining" ? (this.sessionStartedAt ?? this.joinStartedAt) : this.sessionStartedAt,
      // Subscriptions are negotiated while joining, but nobody may hear the room
      // until the join has actually completed and the microphone is live.
      remoteMedia: this.phase === "connected" ? [...this.remoteMedia.values()] : [],
      screenShareSettings: this.phase === "connected" ? this.shareSettings : undefined,
      screenShare: this.screenShare && {
        published: this.screenShare.published,
        audio: this.screenShare.audio,
        stream: this.screenShare.stream,
        checkDeadline: this.screenShare.checkDeadline,
      },
      watching: [...this.watching],
      screenShareNotice: this.screenShareNotice,
      diagnostics: this.diagnostics,
      noiseSuppression: this.noiseSuppression,
      audioSetup: this.audioSetup,
      voiceProcessingStrength: this.voiceProcessingStrength,
      noiseSuppressionStatus: capture?.status ?? this.microphoneStatus,
      microphoneDeviceId: this.microphoneDeviceId ?? "",
      error,
    });
  }

  private serialize<T>(operation: () => Promise<T>, generation = this.generation): Promise<T> {
    const guarded = async () => {
      if (generation !== this.generation) throw new Error("Call session changed.");
      const value = await operation();
      if (generation !== this.generation) throw new Error("Call session changed.");
      return value;
    };
    const result = this.queue.then(guarded, guarded);
    this.queue = result.catch(() => undefined);
    return result;
  }

  private serializeMedia<T>(operation: () => Promise<T>, generation = this.generation): Promise<T> {
    const guarded = async () => {
      if (generation !== this.generation) throw new Error("Call session changed.");
      const value = await operation();
      if (generation !== this.generation) throw new Error("Call session changed.");
      return value;
    };
    const result = this.mediaQueue.then(guarded, guarded);
    this.mediaQueue = result.catch(() => undefined);
    return result;
  }

  private async api<T = void>(
    operation: string,
    body: object = {},
    token = this.token,
    timeout = FETCH_TIMEOUT_MS,
    ownerSignal?: AbortSignal,
  ): Promise<T> {
    if (!MEDIA_OPERATIONS.has(operation)) throw new Error(`Unsupported media operation: ${operation}.`);
    const controller = new AbortController();
    const timer = window.setTimeout(() => controller.abort(), timeout);
    const owned =
      operation === "join" || operation === "leave"
        ? [controller.signal]
        : [controller.signal, this.captureController.signal];
    if (ownerSignal) owned.push(ownerSignal);
    const signal = owned.length === 1 ? owned[0] : AbortSignal.any(owned);
    try {
      if (!this.fetchTransport) {
        try {
          return (await appGateway().command({
            method: `media.${operation}`,
            channelId: channelFromRoot(this.apiRoot),
            token,
            body,
            timeoutMs: timeout,
            signal,
          })) as T;
        } catch (error) {
          if (error instanceof GatewayError) throw new CallApiError(error.message, error.status, error.code);
          throw error;
        }
      }
      for (let attempt = 0; ; attempt++) {
        signal.throwIfAborted();
        const response = await this.fetchTransport(`${this.apiRoot}/${operation}`, {
          method: "POST",
          headers: {
            "content-type": "application/json",
            ...(token ? { "x-caper-media-token": token } : {}),
          },
          body: JSON.stringify(body),
          keepalive: operation === "leave",
          signal,
        });
        if (!response.ok) {
          const detail = (await response.json().catch(() => ({}))) as { error?: string; code?: string };
          // Only this admission rejection guarantees the operation never started.
          // Never replay an ambiguous provider mutation after a generic 5xx/timeout.
          if (response.status === 503 && detail.code === "api_draining" && attempt < 3) {
            await sleepAbortable(250 * 2 ** attempt, signal);
            continue;
          }
          throw new CallApiError(
            detail.error || `Couldn’t connect to the call (${response.status}).`,
            response.status,
            detail.code,
          );
        }
        if (response.status === 204 || response.headers.get("content-length") === "0") return undefined as T;
        const text = await response.text();
        return (text ? JSON.parse(text) : undefined) as T;
      }
    } finally {
      window.clearTimeout(timer);
    }
  }

  private async prepareJoin(started: number, joinStartedAt = Date.now()) {
    let microphoneMs = 0;
    const signal = this.captureController.signal;
    // A microphone that cannot be opened (none, permission denied, busy) does
    // not stop the join: the call listens instead. Only a cancelled join fails.
    let microphoneError: unknown;
    const capture = this.openMicrophone(this.microphoneDeviceId).then(
      (track): MediaStreamTrack | undefined => {
        microphoneMs = performance.now() - started;
        return track;
      },
      (error: unknown) => {
        if (signal.aborted || !microphoneUnavailable(error)) throw error;
        microphoneMs = performance.now() - started;
        microphoneError = error;
        return undefined;
      },
    );
    const issuedAt = performance.now();
    // A signed-in member's already-connected sessions, if any: Join then only
    // publishes and pulls. A refused ticket falls back to the ordinary join.
    const warm = takeWarmVoice();
    const offering = (async () => {
      if (warm) {
        try {
          return {
            ...(await this.offerAndJoin(
              this.makePeerConnection(warm.iceServers, false, warm.main),
              started,
              joinStartedAt,
              warm.ticket,
            )),
            warm,
          };
        } catch (error) {
          closeWarmVoice(warm);
          if (!(error instanceof CallApiError && (error.code === "warm_unavailable" || error.status === 422)))
            throw error;
        }
      }
      // An offer needs a transceiver, not audio. Create it while the microphone
      // opens so session creation and publication share one request. TURN servers
      // arrive with that response and are configured before the offer is applied.
      return { ...(await this.offerAndJoin(this.makePeerConnection([]), started, joinStartedAt)), warm: undefined };
    })();
    const [captureResult, joinResult] = await Promise.allSettled([capture, offering]);
    if (captureResult.status === "rejected" || joinResult.status === "rejected") {
      if (captureResult.status === "fulfilled" && captureResult.value) this.stopMicrophone(captureResult.value);
      if (joinResult.status === "fulfilled") {
        joinResult.value.publication.pc.close();
        if (joinResult.value.warm) closeWarmVoice(joinResult.value.warm);
        void this.api("leave", {}, joinResult.value.joined.token).catch(() => undefined);
      }
      throw captureResult.status === "rejected"
        ? captureResult.reason
        : joinResult.status === "rejected"
          ? joinResult.reason
          : new Error("Join preparation failed.");
    }
    return { microphone: captureResult.value, microphoneError, ...joinResult.value, microphoneMs, issuedAt };
  }

  /** Adds the microphone's transceiver, offers, and joins with that offer. Closes `pc` on failure. */
  private async offerAndJoin(pc: RTCPeerConnection, started: number, joinStartedAt: number, warmTicket?: string) {
    try {
      const transceiver = pc.addTransceiver("audio", { direction: "sendonly", streams: [new MediaStream([])] });
      preferOpus(transceiver);
      const offer = await pc.createOffer();
      const mid = audioMid(offer.sdp);
      if (!mid) throw new Error("The browser did not assign a media identifier.");
      const initialState = { muted: this.muted, deafened: this.deafened, listening: this.microphoneLost };
      const joined = await this.joinWithOffer(offer, mid, initialState, joinStartedAt, warmTicket);
      return {
        joined,
        initialState,
        publication: { pc, transceiver, offer, mid },
        sessionMs: performance.now() - started,
      };
    } catch (error) {
      pc.close();
      throw error;
    }
  }

  private async joinWithOffer(
    offer: RTCSessionDescriptionInit,
    mid: string,
    initialState: { muted: boolean; deafened: boolean; listening: boolean },
    joinStartedAt: number,
    warm?: string,
  ) {
    const legacyBody = { name: this.name, muted: initialState.muted, deafened: initialState.deafened };
    const body = { ...legacyBody, listening: initialState.listening, joinStartedAt };
    const publish = { mid, sessionDescription: { type: "offer", sdp: offer.sdp } };
    // The offer belongs to the warm connection: no fallback shape can reuse it.
    if (warm) return this.api<JoinResponse>("join", { ...body, publish, receive: true, warm }, undefined);
    // Older APIs reject unknown fields during deserialization, before any
    // mutation: retry without join-time pulls, then without combined publication.
    const attempts: object[] = [{ ...body, publish }, legacyBody];
    if (!this.receiveUnsupported) attempts.unshift({ ...body, publish, receive: true });
    for (const [index, request] of attempts.entries()) {
      try {
        return await this.api<JoinResponse>("join", request, undefined);
      } catch (error) {
        if (!(error instanceof CallApiError && error.status === 422) || index === attempts.length - 1) throw error;
        if ("receive" in request) this.receiveUnsupported = true;
      }
    }
    throw new Error("Join failed.");
  }

  async join(name = "Guest", microphoneDeviceId?: string, sessionStartedAt?: number | null) {
    if (this.phase !== "idle" && this.phase !== "failed") return;
    const joinStartedAt = (this.joinStartedAt = Date.now());
    this.sessionStartedAt = sessionStartedAt;
    this.stopLocalMicTest();
    const started = performance.now();
    this.name = name.trim();
    if (microphoneDeviceId !== undefined) this.microphoneDeviceId = microphoneDeviceId || undefined;
    this.lastReconnect = undefined;
    this.phase = "joining";
    this.emit();
    const generation = ++this.generation;
    let capturedMicrophone: MediaStreamTrack | undefined;
    try {
      const prepared = await this.prepareJoin(started, joinStartedAt);
      capturedMicrophone = prepared.microphone;
      if (generation !== this.generation || this.phase !== "joining") {
        if (prepared.warm) closeWarmVoice(prepared.warm);
        else prepared.publication.pc.close();
        if (prepared.microphone) this.stopMicrophone(prepared.microphone);
        void this.api("leave", {}, prepared.joined.token).catch(() => undefined);
        return;
      }
      await this.connectPrepared(prepared, generation, started, "Joined");
      this.reconnects = 0;
    } catch (error) {
      if (capturedMicrophone && !this.senders.has("microphone")) this.stopMicrophone(capturedMicrophone);
      if (generation !== this.generation) return;
      // Local teardown is synchronous; provider cleanup must not delay the
      // failed state or a subsequent explicit Join.
      void this.teardown(false);
      if (generation !== this.generation) return;
      this.phase = "failed";
      this.emit(message(error));
    }
  }

  private async connectPrepared(
    {
      microphone,
      microphoneError,
      joined,
      initialState,
      publication,
      issuedAt,
      microphoneMs,
      sessionMs,
      warm,
    }: Awaited<ReturnType<PublicCallClient["prepareJoin"]>>,
    generation: number,
    started: number,
    label: string,
  ) {
    const prepared = performance.now();
    const signal = this.captureController.signal;
    this.token = joined.token;
    this.selfId = joined.id;
    this.shareSettings = joined.screenShare;
    const pc = (this.pc = publication.pc);
    let iceConnected: number | undefined;
    const iceChanged = () => {
      if (
        iceConnected === undefined &&
        (pc.iceConnectionState === "connected" || pc.iceConnectionState === "completed")
      )
        iceConnected = performance.now();
    };
    pc.addEventListener("iceconnectionstatechange", iceChanged);
    pc.setConfiguration({ ...pc.getConfiguration(), iceServers: joined.iceServers });
    // Join this call muted, with nothing captured; a later unmute asks again.
    this.microphoneLost = !microphone;
    if (!microphone) this.listen(listeningMessage(microphoneError));
    // Hearing the people already present needs the receive answer to reach
    // Cloudflare and a second handshake. Speaking does not: the call is joined
    // once the microphone's connection is up, and their audio follows (see
    // watchJoinPulls). Both share one queue: the publication goes first, so it
    // never waits on the receive answer's round trip.
    // Negotiate with a disabled track while the independent event stream opens.
    // All startup promises have rejection handlers before any can fail.
    const opening = this.openEvents(generation);
    const publishing = this.publishMicrophone(microphone, publication, joined.publish, generation);
    const pulls = this.acceptJoinPulls(joined, generation, warm && joined.warm ? warm.receive : undefined);
    if (warm && !joined.warm) warm.receive.close();
    pulls.catch(() => undefined);
    // Once live updates are ready, fetch the roster alongside publication/state.
    // Opening the stream invalidates older snapshots on legacy APIs without
    // revisions. Reconcile only after publication; audio still waits for both.
    const renewal = opening.then(() => (generation === this.generation && !signal.aborted ? this.renewLease() : false));
    renewal.catch(() => undefined);
    const [events] = await Promise.all([
      opening,
      publishing,
      // Join already committed this state. Only repair intent changed while
      // waiting for its response/capture; later changes use the normal writer.
      initialState.muted !== this.muted ||
      initialState.deafened !== this.deafened ||
      initialState.listening !== this.microphoneLost ||
      this.stateDirty
        ? this.setState()
        : this.statePromise,
    ]);
    signal.throwIfAborted();
    const signaled = performance.now();
    // Further pulls wait for their connection (see pullConnection).
    const reconciled = renewal.then((renewed) => (renewed ? this.poll() : undefined));
    reconciled.catch(() => undefined);
    await waitFor(pc, "connectionstatechange", CONNECT_TIMEOUT_MS, () => pc.connectionState === "connected", signal);
    const connected = performance.now();
    pc.removeEventListener("iceconnectionstatechange", iceChanged);
    await reconciled;
    if (this.stateDirty) await this.setState();
    if (this.pollAgain) await this.poll();
    signal.throwIfAborted();
    if (generation !== this.generation || !events.connected || (microphone && microphone.readyState !== "live")) {
      throw new Error("Voice setup changed before it was ready. Please join again.");
    }
    // Applying a subscription offer can legitimately move an established
    // transport back through `connecting`. Keep audio closed until that
    // negotiation restores connectivity instead of treating the transition as
    // a changed session.
    await waitFor(pc, "connectionstatechange", CONNECT_TIMEOUT_MS, () => pc.connectionState === "connected", signal);
    signal.throwIfAborted();
    if (
      generation !== this.generation ||
      !events.connected ||
      pc.connectionState !== "connected" ||
      (microphone && microphone.readyState !== "live")
    ) {
      throw new Error("Voice setup changed before it was ready. Please join again.");
    }
    this.phase = "connected";
    // Monitoring has already detached the public sender; only its private return uses audio.
    if (microphone) microphone.enabled = this.monitoring || !this.muted;
    this.syncCapturePower();
    this.joinTiming = {
      join: `${label} in ${(performance.now() - started).toFixed(0)} ms${warm ? " · pre-connected" : ""}`,
      microphoneMs,
      microphoneDetail: microphone ? this.microphoneDetail(microphone) : undefined,
      sessionMs,
      signalingMs: signaled - prepared,
      transportMs: connected - signaled,
      iceMs: iceConnected === undefined ? undefined : Math.max(0, iceConnected - signaled),
      rosterMs: performance.now() - connected,
    };
    this.emit();
    this.watchJoinPulls(pulls, generation, started);
    this.startPolling();
    if (joined.turn) {
      this.turnRenewal = new TurnRenewal(
        pc,
        joined.token,
        joined.turn,
        (operation, body, token, owner) => this.api(operation, body, token, FETCH_TIMEOUT_MS, owner),
        (operation) => this.serialize(operation, generation),
        () => generation === this.generation && pc === this.pc,
        () => {
          if (generation === this.generation) this.scheduleReconnect("TURN renewal failed");
        },
        issuedAt,
      );
    }
  }

  private async openEvents(generation: number) {
    this.events?.stop();
    const events = (this.events = new EventConnection(
      () => {
        if (generation !== this.generation) return;
        ++this.snapshotInvalidation;
        if (this.phase === "connected")
          void this.poll().catch((error) => {
            if (generation === this.generation) this.scheduleReconnect(reconnectReason("roster sync", error));
          });
        else this.pollAgain = true;
      },
      (error, draining) => {
        if (generation !== this.generation) return;
        if (this.phase === "connected") this.scheduleEventRecovery(generation, draining);
        else this.captureController.abort(error); // Startup still fails closed.
      },
      (snapshot) => {
        if (generation !== this.generation) return;
        this.queueSnapshot(snapshot);
        if (this.phase === "connected")
          void this.poll().catch((error) => {
            if (generation === this.generation) this.scheduleReconnect(reconnectReason("roster sync", error));
          });
      },
      () => {
        if (generation === this.generation && this.phase === "connected") this.scheduleEventRecovery(generation, true);
      },
      this.apiRoot,
      () => {
        if (generation === this.generation && this.phase === "connected") this.emit();
      },
    ));
    await events.open(this.token!, this.captureController.signal);
    if (generation === this.generation && events === this.events && events.connected) {
      this.eventRetryAttempts = 0;
      this.eventDrainRetries = 0;
      if (this.phase === "connected") this.emit();
    }
    return events;
  }

  private scheduleEventRecovery(generation: number, draining = false) {
    // Reconnect control updates with the same capability, not a new voice session.
    // The authenticated heartbeat owns session validity. Losing gateway updates alone must
    // not tear down healthy audio while those renewals still succeed.
    this.emit();
    window.clearTimeout(this.eventRetryTimer);
    // Keep explicit routing rejections fast, but do not hammer an unavailable
    // deployment indefinitely. Ordinary failures still use exponential backoff.
    const delay =
      draining && this.eventDrainRetries++ < 10 ? 50 : Math.min(250 * 2 ** this.eventRetryAttempts++, 3_000);
    this.eventRetryTimer = window.setTimeout(() => {
      if (generation !== this.generation || this.phase !== "connected") return;
      void this.openEvents(generation)
        .then(() => {
          if (generation === this.generation)
            return this.poll().catch((error) => {
              if (generation === this.generation) this.scheduleReconnect(reconnectReason("roster sync", error));
            });
        })
        .catch(() => {
          /* Stream failures schedule their own retry; heartbeat validates the session. */
        });
    }, delay);
  }

  private queueSnapshot(snapshot: CallSnapshot & { revision?: number }) {
    if (snapshot.revision !== undefined && this.latestRevision !== undefined && snapshot.revision < this.latestRevision)
      return;
    if (snapshot.revision !== undefined) this.latestRevision = snapshot.revision;
    this.pendingSnapshot = snapshot;
    this.pushedSnapshotVersion++;
    this.pollAgain = true;
    // Roster presentation is independent of slow SDP work and our own writes.
    const changed =
      this.sessionStartedAt !== snapshot.sessionStartedAt ||
      !participantsEqual(this.participants, snapshot.participants);
    this.sessionStartedAt = snapshot.sessionStartedAt;
    this.setParticipants(snapshot.participants);
    if (this.phase === "connected") {
      const self = snapshot.participants.find((participant) => participant.id === this.selfId);
      // A timed-out write can still commit later. Reassert current intent if a
      // newer server snapshot disagrees; never change the local microphone to it.
      if (self && (self.muted !== this.muted || self.deafened !== this.deafened)) {
        void this.setState().catch((error) => this.emit(message(error)));
      }
      if (changed) this.emit();
    }
  }

  private get readyToTalk() {
    // Initial setup requires gateway readiness; an established call can tolerate its
    // bounded recovery window without silencing a healthy media transport.
    return this.phase === "connected" && this.pc?.connectionState === "connected";
  }

  /**
   * Shares a screen, window or tab chosen in the browser's picker, with its
   * sound where the browser can leave this call's own audio out of it.
   * Resolves once the share is live or was cancelled in the picker.
   */
  async startScreenShare() {
    const settings = this.shareSettings;
    if (this.phase !== "connected" || !settings || this.screenShare) return;
    if (!settings.maxShares) throw new Error("Screen sharing is turned off.");
    if (!navigator.mediaDevices?.getDisplayMedia) throw new Error("This browser can’t share your screen.");
    const generation = this.generation;
    this.screenShareNotice = undefined;
    let stream: MediaStream;
    try {
      stream = await navigator.mediaDevices.getDisplayMedia({
        video: {
          height: { max: settings.maxHeight },
          frameRate: { ideal: settings.maxFrameRate, max: settings.maxFrameRate },
        },
        audio: {
          echoCancellation: false,
          noiseSuppression: false,
          autoGainControl: false,
          suppressLocalAudioPlayback: false,
          // Leaves this tab's own sound (the call) out of shared system audio.
          restrictOwnAudio: true,
        },
        systemAudio: "include",
        windowAudio: "system",
        selfBrowserSurface: "exclude",
        surfaceSwitching: "include",
      } as DisplayMediaStreamOptions);
    } catch (error) {
      // Closing the picker is not an error.
      if (error instanceof DOMException && error.name === "NotAllowedError") return;
      throw error;
    }
    const [video] = stream.getVideoTracks();
    // Hint WebRTC encoders to preserve sharp text and UI edges over motion smoothing.
    if (video && "contentHint" in video) video.contentHint = "detail";
    const [sound] = stream.getAudioTracks();
    // Friends would hear themselves in shared system audio the browser could
    // not filter, so such a share runs without sound.
    if (sound && !ownSoundExcluded(video, sound)) {
      sound.stop();
      stream.removeTrack(sound);
      this.screenShareNotice =
        "Your screen is shared without sound: this browser can’t leave the call’s audio out of it.";
    }
    const audio = stream.getAudioTracks()[0];
    if (generation !== this.generation || this.phase !== "connected" || this.screenShare || !video) {
      stream.getTracks().forEach((track) => track.stop());
      return;
    }
    this.screenShare = { published: false, audio: !!audio, stream, transceivers: [] };
    video.addEventListener("ended", () => void this.stopScreenShare().catch(() => undefined));
    this.emit();
    const share = this.screenShare;
    await this.serialize(async () => {
      const pc = this.pc;
      if (!pc || this.screenShare !== share) throw new Error("Call session changed.");
      const token = this.token;
      const videoSend = pc.addTransceiver(video, {
        direction: "sendonly",
        streams: [stream],
        sendEncodings: [
          {
            maxBitrate: settings.maxBitrateKbps * 1000,
            maxFramerate: settings.maxFrameRate,
            scaleResolutionDownBy: 1,
          },
        ],
      });
      try {
        const params = videoSend.sender.getParameters();
        if (params.degradationPreference !== "maintain-resolution") {
          params.degradationPreference = "maintain-resolution";
          await videoSend.sender.setParameters(params);
        }
      } catch {
        // Browsers that don't expose degradationPreference keep their default.
      }
      const audioSend = audio ? pc.addTransceiver(audio, { direction: "sendonly", streams: [stream] }) : undefined;
      share.transceivers = audioSend ? [videoSend, audioSend] : [videoSend];
      await pc.setLocalDescription(await pc.createOffer());
      const mid = videoSend.mid;
      const audioMid = audioSend?.mid;
      if (!mid || (audioSend && !audioMid)) throw new Error("The browser did not assign a media identifier.");
      let response: SessionDescriptionResponse & { trackId?: string };
      try {
        response = await this.api(
          "share",
          {
            mid,
            ...(audioMid ? { audioMid } : {}),
            sessionDescription: await localDescription(pc, this.captureController.signal),
          },
          token,
        );
      } catch (error) {
        // Refused before reaching the provider (limit, permission, draining):
        // the offer was never answered, so roll it back and drop its transceivers.
        if (shareRefusedBeforeProvider(error)) {
          await pc.setLocalDescription({ type: "rollback" }).catch(() => undefined);
          for (const transceiver of share.transceivers) transceiver.stop();
          share.transceivers = [];
        }
        throw error;
      }
      if (!response.sessionDescription) throw new Error("Couldn’t start screen sharing. Try again.");
      await pc.setRemoteDescription(response.sessionDescription);
      if (this.screenShare !== share) return;
      share.published = true;
      share.publishedAt = Date.now();
      share.trackId = response.trackId;
      this.scheduleShareCheck();
      this.emit();
    }, generation).catch((error) => {
      if (this.screenShare === share) this.endScreenShare();
      if (generation === this.generation) {
        this.emit();
        // A provider failure ended this participant on the server, as after
        // a failed microphone publication.
        if (!shareRefusedBeforeProvider(error) && this.phase === "connected") {
          this.pc?.close();
          this.scheduleReconnect(reconnectReason("screen share", error));
        }
      }
      throw error;
    });
  }

  /** Stops your screen share; the call and microphone carry on. */
  async stopScreenShare(notice?: string) {
    const share = this.screenShare;
    if (!share) return;
    this.endScreenShare();
    this.screenShareNotice = notice;
    this.emit();
    // An unpublished share is rolled back by its own start.
    if (!share.published || !this.token || this.phase !== "connected") return;
    await this.api("share-stop", {}, this.token).catch((error) => {
      // The next roster asks again (reconcileScreenShare).
      if (!transientControlError(error)) throw error;
    });
  }

  /** Answers "Still sharing?": the share runs another check period. */
  async confirmScreenShare() {
    const share = this.screenShare;
    if (!share?.published) return;
    const generation = this.generation;
    const signal = this.captureController.signal;
    for (let attempt = 0; ; attempt++) {
      try {
        await this.api("share-confirm", {}, this.token);
        break;
      } catch (error) {
        if (
          attempt >= 4 ||
          !transientControlError(error) ||
          signal.aborted ||
          generation !== this.generation ||
          this.screenShare !== share
        )
          throw error;
        await sleepAbortable(1_000 * 2 ** attempt, signal);
      }
    }
    if (this.screenShare !== share) return;
    this.scheduleShareCheck();
    this.emit();
  }

  /** Starts pulling a participant's screen share (and its sound). */
  async watchScreen(participantId: string) {
    const participant = this.participants.find((person) => person.id === participantId);
    const ids = participant?.tracks.filter((track) => track.kind !== "microphone").map((track) => track.id) ?? [];
    if (this.phase !== "connected" || !ids.length || participantId === this.selfId) return;
    const generation = this.generation;
    this.watching.add(participantId);
    this.emit();
    try {
      const pulled =
        ids.length > 1 && !this.batchUnsupported ? await this.subscribeMany(ids) : ("unsupported" as const);
      let unavailable = pulled === false;
      if (pulled === "unsupported") for (const id of ids) if (!(await this.subscribe(id))) unavailable = true;
      // A share that only just started can't be pulled until it sends.
      if (generation === this.generation) this.retryUnavailable(unavailable, generation);
    } catch (error) {
      if (generation === this.generation) {
        this.watching.delete(participantId);
        this.emit();
      }
      throw error;
    }
  }

  /** Stops pulling a participant's screen share. */
  async unwatchScreen(participantId: string) {
    if (!this.watching.delete(participantId)) return;
    const participant = this.participants.find((person) => person.id === participantId);
    const ids = (participant?.tracks ?? [])
      .filter((track) => track.kind !== "microphone" && this.subscriptions.has(track.id))
      .map((track) => track.id);
    this.emit();
    if (ids.length) await this.unsubscribe(ids);
  }

  private scheduleShareCheck() {
    const share = this.screenShare;
    const settings = this.shareSettings;
    if (!share || !settings) return;
    window.clearTimeout(share.checkTimer);
    window.clearTimeout(share.stopTimer);
    share.checkDeadline = undefined;
    share.checkTimer = window.setTimeout(() => {
      if (this.screenShare !== share) return;
      share.checkDeadline = Date.now() + settings.answerWithinSeconds * 1000;
      share.stopTimer = window.setTimeout(
        () => void this.stopScreenShare("Your screen share stopped because nobody answered “Still sharing?”."),
        settings.answerWithinSeconds * 1000,
      );
      this.emit();
    }, settings.checkAfterSeconds * 1000);
  }

  /** Stops local capture and retires the share's senders without renegotiating. */
  private endScreenShare() {
    const share = this.screenShare;
    if (!share) return;
    this.screenShare = undefined;
    window.clearTimeout(share.checkTimer);
    window.clearTimeout(share.stopTimer);
    share.stream.getTracks().forEach((track) => track.stop());
    for (const transceiver of share.transceivers) {
      if (transceiver.currentDirection === "stopped") continue;
      void transceiver.sender.replaceTrack(null).catch(() => undefined);
      // The server closed these MIDs; a later offer (ICE restart, next share)
      // lists them as inactive, never sending.
      transceiver.direction = "inactive";
    }
  }

  /** Keeps your share and the roster in agreement after missed responses. */
  private reconcileScreenShare() {
    const self = this.participants.find((person) => person.id === this.selfId);
    const listed = !!self?.tracks.some((track) => track.kind === "screen");
    const share = this.screenShare;
    if (listed && !share && this.token) {
      // A stop whose response was lost, or a share started before a reload.
      void this.api("share-stop", {}, this.token).catch(() => undefined);
    } else if (
      !listed &&
      share?.published &&
      share.publishedAt !== undefined &&
      // A roster sent just before the share committed can arrive after it.
      Date.now() - share.publishedAt > SHARE_ROSTER_GRACE_MS
    ) {
      this.stopScreenShare("Your screen share ended.").catch(() => undefined);
    }
  }

  /** Tracks this tab pulls: every microphone, plus the shares it is watching. */
  private wanted(participant: Participant, track: CallTrack) {
    return track.kind === "microphone" || this.watching.has(participant.id);
  }

  private owns(pc: RTCPeerConnection) {
    return pc === this.pc || pc === this.receivePc;
  }

  /** Associates received media with its owner in the current roster, if listed. */
  private assignRemoteMedia(trackId: string, stream: MediaStream) {
    const participant = this.participants.find((item) => item.tracks.some((track) => track.id === trackId));
    const kind = participant?.tracks.find((track) => track.id === trackId)?.kind;
    if (!participant || !kind) return false;
    this.remoteMedia.set(trackId, { trackId, participantId: participant.id, kind, stream });
    return true;
  }

  private setParticipants(participants: CallSnapshot["participants"]) {
    this.participants = participants;
    // A share that ended is not watched again when its sharer shares later.
    for (const id of this.watching) {
      if (!participants.some((p) => p.id === id && p.tracks.some((track) => track.kind === "screen")))
        this.watching.delete(id);
    }
    for (const [trackId, stream] of this.unassignedMedia) {
      if (this.assignRemoteMedia(trackId, stream)) this.unassignedMedia.delete(trackId);
    }
  }

  private makePeerConnection(iceServers: RTCIceServer[], receiving = false, existing?: RTCPeerConnection) {
    const pc = existing ?? new RTCPeerConnection({ iceServers, bundlePolicy: "max-bundle" });
    pc.ontrack = (event) => {
      if (!this.owns(pc)) {
        event.track.stop();
        return;
      }
      const transceiver = event.transceiver;
      const found = [...this.subscriptions].find(([, mid]) => mid === transceiver.mid);
      if (!found) return;
      const [trackId] = found;
      const stream = event.streams[0] ?? new MediaStream([event.track]);
      event.track.onended = () => {
        if (this.owns(pc)) {
          this.remoteMedia.delete(trackId);
          this.unassignedMedia.delete(trackId);
          this.emit();
        }
      };
      if (!this.assignRemoteMedia(trackId, stream)) this.unassignedMedia.set(trackId, stream);
      this.emit();
    };
    pc.onconnectionstatechange = () => {
      if (!this.owns(pc)) return;
      if (this.phase !== "connected") return;
      if (receiving) {
        // Hearing others depends on this transport as much as speaking does on the main one.
        if (pc.connectionState === "connected") {
          window.clearTimeout(this.receiveDisconnectTimer);
          this.receiveDisconnectTimer = undefined;
        } else if (pc.connectionState === "failed") this.scheduleReconnect("receive connection failed");
        else if (this.receiveDisconnectTimer === undefined) {
          this.receiveDisconnectTimer = window.setTimeout(() => {
            if (pc === this.receivePc && pc.connectionState !== "connected")
              this.scheduleReconnect("receive connection lost");
          }, DISCONNECT_GRACE_MS);
        }
        return;
      }
      if (pc.connectionState === "connected") {
        window.clearTimeout(this.disconnectTimer);
        this.disconnectTimer = undefined;
        const microphone = this.senders.get("microphone")?.track;
        if (microphone) microphone.enabled = this.monitoring || !this.muted;
      } else if (pc.connectionState === "failed") this.scheduleReconnect("connection failed");
      else if (this.disconnectTimer === undefined) {
        // Intermediate states must not cancel or extend an existing deadline.
        this.disconnectTimer = window.setTimeout(() => {
          if (pc === this.pc && pc.connectionState !== "connected") this.scheduleReconnect("connection lost");
        }, DISCONNECT_GRACE_MS);
      }
    };
    return pc;
  }

  private async publishMicrophone(
    track: MediaStreamTrack | undefined,
    { pc, transceiver, offer, mid }: PreparedPublication,
    published: SessionDescriptionResponse | undefined,
    generation = this.generation,
  ) {
    const kind: MediaKind = "microphone";
    return this.serialize(async () => {
      if (pc !== this.pc) throw new Error("Call session changed.");
      const token = this.token;
      // Attach before the answer so the transport never connects without the
      // (still disabled) microphone, exactly as when the track was added first.
      // Listening publishes the same MID with no track, so a later input only replaces it.
      if (track) track.enabled = this.readyToTalk && !this.muted;
      await transceiver.sender.replaceTrack(this.muted || this.monitoring || !track ? null : track);
      await pc.setLocalDescription(offer);
      if (generation !== this.generation) throw new Error("Call session changed.");
      this.senders.set(kind, { sender: transceiver.sender, mid, track });
      const response =
        published ??
        (await this.api<SessionDescriptionResponse>(
          "publish",
          {
            kind,
            mid,
            sessionDescription: await localDescription(pc, this.captureController.signal),
          },
          token,
        ));
      if (generation !== this.generation || pc !== this.pc) throw new Error("Call session changed.");
      if (!response.sessionDescription) throw new Error("Couldn’t connect to the call. Try again.");
      await pc.setRemoteDescription(withOpusDtx(response.sessionDescription));
      if (generation !== this.generation) throw new Error("Call session changed.");
      if (!track) return;
      this.localMedia = new MediaStream([track]);
      if (this.muted || this.monitoring) track.enabled = this.readyToTalk && this.monitoring;
    }, generation).catch((error) => {
      track?.stop();
      if (generation === this.generation && this.phase === "connected") {
        this.pc?.close();
        this.scheduleReconnect(reconnectReason("microphone publish", error));
      }
      throw error;
    });
  }

  async setMuted(muted: boolean) {
    if (this.monitoring) return;
    const generation = this.generation;
    // Unmuting without a microphone (listening, or one that was lost) means
    // opening one first; until that works the call stays muted and listening.
    if (!muted && this.microphoneLost && this.phase === "connected") {
      await this.changeMicrophone("").catch((error: Error) => {
        if (generation === this.generation) throw new Error(stillListeningMessage(error.cause ?? error));
      });
    }
    if (!muted) {
      this.deafened = false;
      this.mutedBeforeDeafen = undefined;
    }
    this.muted = muted;
    const microphone = this.senders.get("microphone")?.track;
    if (microphone) microphone.enabled = this.readyToTalk && !muted;
    this.syncCapturePower();
    this.emit();
    await this.serializeMedia(async () => {
      const current = this.senders.get("microphone");
      if (!current?.track) return;
      current.track.enabled = this.readyToTalk && !this.muted;
      await current.sender.replaceTrack(this.muted || !this.readyToTalk ? null : current.track);
    }).catch((error) => {
      if (generation === this.generation) throw error;
    });
    if (generation === this.generation && this.token) await this.setState();
  }

  async setDeafened(deafened: boolean) {
    if (this.monitoring) return;
    const generation = this.generation;
    if (deafened && !this.deafened) this.mutedBeforeDeafen = this.muted;
    if (!deafened && this.deafened) {
      this.muted = this.mutedBeforeDeafen ?? false;
      this.mutedBeforeDeafen = undefined;
    }
    if (deafened) this.muted = true;
    this.deafened = deafened;
    const microphone = this.senders.get("microphone")?.track;
    if (microphone) microphone.enabled = this.readyToTalk && !this.muted;
    this.syncCapturePower();
    this.emit();
    await this.serializeMedia(async () => {
      const current = this.senders.get("microphone");
      if (!current?.track) return;
      current.track.enabled = this.readyToTalk && !this.muted;
      await current.sender.replaceTrack(this.muted || !this.readyToTalk ? null : current.track);
    }).catch((error) => {
      if (generation === this.generation) throw error;
    });
    if (generation === this.generation && this.token) await this.setState();
  }

  async setMonitoring(monitoring: boolean) {
    if (monitoring === this.monitoring) return;
    if (monitoring && (this.phase !== "connected" || !this.token))
      throw new Error("Join voice before testing your microphone.");
    if (monitoring) {
      const microphone = this.senders.get("microphone")?.track;
      if (!microphone || this.microphoneLost) throw new Error("No microphone is available for testing.");
      this.stateBeforeMonitoring = { muted: this.muted, deafened: this.deafened };
      this.monitoring = true;
      this.muted = true;
      this.deafened = true;
      // The test records the locally captured, noise-suppressed audio. It does
      // not need a round trip through the SFU and never publishes this stream.
      this.monitorStream = new MediaStream([this.captures.get(microphone)?.naturalTrack ?? microphone]);
    } else {
      this.monitorStream = undefined;
      this.monitoring = false;
      this.muted = this.stateBeforeMonitoring?.muted ?? false;
      this.deafened = this.stateBeforeMonitoring?.deafened ?? false;
      this.stateBeforeMonitoring = undefined;
    }

    const microphone = this.senders.get("microphone")?.track;
    // Silence immediately, before asynchronous sender detachment.
    if (microphone && monitoring) microphone.enabled = false;
    this.syncCapturePower();
    this.emit();
    await this.serializeMedia(async () => {
      const current = this.senders.get("microphone");
      if (!current?.track) return;
      await current.sender.replaceTrack(this.muted || this.monitoring ? null : current.track);
      current.track.enabled = this.monitoring || !this.muted;
      this.syncCapturePower();
    });
    // State synchronization is best-effort: local testing must work even when
    // the channel control plane is temporarily unavailable.
    if (this.token) void this.setState().catch(() => undefined);
  }

  private setState(): Promise<void> {
    this.stateDirty = true;
    ++this.stateRevision;
    if (this.phase === "connected") this.emit();
    if (this.statePromise) return this.statePromise;
    const generation = this.generation;
    const token = this.token;
    // State is idempotent and does not negotiate SDP. Coalesce rapid changes
    // independently of the signaling queue, retrying current intent only.
    const sync = async () => {
      while (this.stateDirty && token && generation === this.generation) {
        const revision = this.stateRevision;
        try {
          await this.api(
            "state",
            { muted: this.muted, deafened: this.deafened, listening: this.microphoneLost, sequence: revision },
            token,
            SNAPSHOT_TIMEOUT_MS,
          );
        } catch (error) {
          if (generation !== this.generation) return;
          if (this.phase !== "connected" || !transientControlError(error)) throw error;
          window.clearTimeout(this.stateRetryTimer);
          this.stateRetryTimer = window.setTimeout(() => {
            if (generation === this.generation) void this.setState().catch((error) => this.emit(message(error)));
          }, 250);
          return;
        }
        if (generation !== this.generation) return;
        this.stateDirty = revision !== this.stateRevision;
        window.clearTimeout(this.stateRetryTimer);
      }
    };
    const pending = sync().finally(() => {
      if (this.statePromise === pending) this.statePromise = undefined;
      if (generation === this.generation && this.phase === "connected") this.emit();
    });
    this.statePromise = pending;
    return pending;
  }

  /** Splits microphone startup into hardware open and audio processing readiness. */
  private microphoneDetail(track: MediaStreamTrack) {
    const startup = this.captures.get(track)?.startup;
    if (!startup) return undefined;
    const device = `device ${Math.round(startup.deviceMs)} ms`;
    return startup.interim
      ? `${device} · noise model still loading`
      : `${device} · processing ${Math.round(startup.processingMs)} ms`;
  }

  private async openMicrophone(deviceId?: string, signal = this.captureController.signal) {
    this.captureAttempt = "opening";
    this.captureError = undefined;
    let microphone: Microphone | undefined;
    try {
      microphone = await captureMicrophone(
        deviceId,
        this.noiseSuppression,
        signal,
        () => {
          // Startup can report before the capture has been returned.
          if (!microphone) return;
          this.microphoneStatus = microphone.status;
          if (microphone.lost && this.senders.get("microphone")?.track === microphone.track) this.recoverMicrophone();
          this.emit();
        },
        this.audioSetup,
        this.noiseAssets,
        this.dpdfnet,
        this.inputVolume,
        this.voiceProcessingStrength,
      );
      this.captureAttempt = "opened";
    } catch (error) {
      this.captureAttempt = "failed";
      this.captureError = error instanceof Error ? error.name : "UnknownError";
      throw error;
    }
    this.microphoneStatus = microphone.status;
    this.captures.set(microphone.track, microphone);
    return microphone.track;
  }

  getAudioDiagnostics() {
    return {
      captureAttempt: this.captureAttempt,
      captureError: this.captureError,
      captures: [...this.captures.values()].map((capture) => capture.diagnostics()),
      connection: this.diagnostics,
      voice: this.voiceDiagnostics(),
    };
  }

  private voiceDiagnostics() {
    const sender = this.senders.get("microphone");
    const others = this.participants.filter((participant) => participant.id !== this.selfId);
    return {
      phase: this.phase,
      muted: this.muted,
      deafened: this.deafened,
      monitoring: this.monitoring,
      liveUpdates: !!this.events?.connected,
      peer: this.pc && {
        connection: this.pc.connectionState,
        ice: this.pc.iceConnectionState,
        signaling: this.pc.signalingState,
      },
      receivePeer: this.receivePc && {
        connection: this.receivePc.connectionState,
        ice: this.receivePc.iceConnectionState,
        signaling: this.receivePc.signalingState,
      },
      listening: this.microphoneLost,
      microphoneSender: sender && {
        attached: !!sender.sender.track,
        enabled: sender.track?.enabled,
        readyState: sender.track?.readyState,
        muted: sender.track?.muted,
      },
      participants: this.participants.length,
      otherTracks: others.reduce((count, participant) => count + participant.tracks.length, 0),
      subscriptions: this.subscriptions.size,
      remoteStreams: [...this.remoteMedia.values()]
        .map(({ stream }) =>
          stream.getAudioTracks().map((track) => ({
            readyState: track.readyState,
            muted: track.muted,
            enabled: track.enabled,
          })),
        )
        .flat(),
      media: this.mediaDetail,
      lastReconnect: this.lastReconnect,
    };
  }

  /** Lets the page report unplugged inputs: an exact ID that is gone can never reopen. */
  microphoneDevicesChanged(deviceIds: string[]) {
    if (this.microphoneDeviceId && !deviceIds.includes(this.microphoneDeviceId)) this.recoverMicrophone();
  }

  /**
   * The published capture ended or its device vanished. Reopen the system
   * default once; failing that, mute rather than claim a live microphone.
   */
  private recoverMicrophone() {
    this.microphoneDeviceId = undefined;
    const lost = this.senders.get("microphone")?.track;
    if (this.phase !== "connected" || this.microphoneRecovery || !lost) return;
    const generation = this.generation;
    // Let a change already in flight finish: it may have replaced the track.
    const recovery = this.serializeMedia(async () => undefined, generation)
      .then(async () => {
        if (this.senders.get("microphone")?.track !== lost) return;
        // A reopened input that ends at once would otherwise reopen forever.
        const recovered = this.microphoneRecovered;
        if (recovered?.track === lost && performance.now() - recovered.at < MICROPHONE_RECOVERY_WINDOW_MS)
          throw new Error(MICROPHONE_DISCONNECTED);
        await this.changeMicrophone("");
        const track = this.senders.get("microphone")?.track;
        if (track) this.microphoneRecovered = { track, at: performance.now() };
      })
      .catch((error) => (generation === this.generation ? this.muteLostMicrophone(message(error)) : undefined))
      .finally(() => {
        if (this.microphoneRecovery === recovery) this.microphoneRecovery = undefined;
      });
    this.microphoneRecovery = recovery;
  }

  /** Keeps the publication, so a later input only has to replace the track. */
  private async muteLostMicrophone(reason: string) {
    const generation = this.generation;
    const publication = this.senders.get("microphone");
    if (!publication) return;
    this.microphoneLost = true;
    this.microphoneStatus = "Microphone disconnected";
    if (publication.track) this.stopMicrophone(publication.track);
    publication.track = undefined;
    this.localMedia = undefined;
    this.forceMuted();
    this.emit(reason);
    try {
      await this.serializeMedia(() => publication.sender.replaceTrack(null), generation);
    } catch (error) {
      if (generation === this.generation) this.scheduleReconnect(reconnectReason("microphone ended", error));
      return;
    }
    if (this.token) {
      void this.setState().catch((error) => {
        if (generation === this.generation) this.emit(message(error));
      });
    }
  }

  /** Joined without an input: muted, with nothing captured, until an unmute opens one. */
  private listen(reason: string) {
    this.listeningReason = reason;
    this.microphoneStatus = LISTENING_STATUS;
    this.localMedia = undefined;
    this.forceMuted();
  }

  private forceMuted() {
    this.muted = true;
    // Undeafening or ending a microphone test must not unmute a missing input.
    if (this.deafened) this.mutedBeforeDeafen = true;
    if (this.stateBeforeMonitoring) this.stateBeforeMonitoring.muted = true;
  }

  private stopMicrophone(track: MediaStreamTrack) {
    const capture = this.captures.get(track);
    if (capture) {
      capture.stop();
      this.captures.delete(track);
    } else track.stop();
  }

  setInputVolume(volume: number) {
    this.inputVolume = Math.max(0, Math.min(volume, 200));
    const track = this.localTestTrack ?? this.senders.get("microphone")?.track;
    if (track) this.captures.get(track)?.setInputVolume(this.inputVolume);
    this.emit();
  }

  setVoiceProcessingStrength(strength: number) {
    this.voiceProcessingStrength = clampVoiceProcessingStrength(strength);
    const track = this.localTestTrack ?? this.senders.get("microphone")?.track;
    if (track) this.captures.get(track)?.setVoiceProcessingStrength(this.voiceProcessingStrength);
    this.emit();
  }

  async startLocalMicTest(deviceId?: string) {
    if ((this.phase !== "idle" && this.phase !== "failed") || this.localTestTrack) return;
    this.stopLocalMicTest();
    if (deviceId !== undefined) this.microphoneDeviceId = deviceId || undefined;
    const generation = ++this.localTestGeneration;
    const controller = new AbortController();
    this.localTestController = controller;
    const signal = AbortSignal.any([controller.signal, this.captureController.signal]);
    const timer = window.setTimeout(
      () =>
        controller.abort(
          new Error(
            "Microphone setup timed out. Check your browser’s microphone permission and selected input, then try again.",
          ),
        ),
      30_000,
    );
    let abort = () => {};
    try {
      const cancelled = new Promise<never>((_, reject) => {
        abort = () => reject(signal.reason);
        signal.addEventListener("abort", abort, { once: true });
        if (signal.aborted) abort();
      });
      const opening = this.openMicrophone(this.microphoneDeviceId, signal).then((track) => {
        if (signal.aborted || generation !== this.localTestGeneration) {
          this.stopMicrophone(track);
          throw signal.reason ?? new DOMException("Microphone test cancelled.", "AbortError");
        }
        return track;
      });
      void opening.catch(() => undefined);
      const track = await Promise.race([opening, cancelled]);
      this.localTestTrack = track;
      this.monitorStream = new MediaStream([this.captures.get(track)?.naturalTrack ?? track]);
      this.emit();
    } catch (error) {
      if (generation === this.localTestGeneration) throw new Error(message(error));
    } finally {
      window.clearTimeout(timer);
      signal.removeEventListener("abort", abort);
    }
  }

  stopLocalMicTest() {
    ++this.localTestGeneration;
    this.localTestController?.abort();
    this.localTestController = undefined;
    if (!this.localTestTrack) return;
    this.stopMicrophone(this.localTestTrack);
    this.localTestTrack = undefined;
    this.monitorStream = undefined;
    this.emit();
  }

  async setNoiseSuppression(mode: NoiseSuppression) {
    const previous = this.noiseSuppression;
    this.noiseSuppression = mode;
    try {
      // Listening keeps every input closed; the next unmute opens one with this.
      if (this.phase === "connected" && !this.microphoneLost)
        await this.changeMicrophone(this.microphoneDeviceId ?? "");
    } catch (error) {
      this.noiseSuppression = previous;
      throw error;
    } finally {
      this.emit();
    }
  }

  async setAudioSetup(setup: AudioSetup) {
    const previous = this.audioSetup;
    this.audioSetup = setup;
    try {
      if (this.phase === "connected" && !this.microphoneLost)
        await this.changeMicrophone(this.microphoneDeviceId ?? "");
    } catch (error) {
      this.audioSetup = previous;
      throw error;
    } finally {
      this.emit();
    }
  }

  async changeMicrophone(deviceId: string) {
    if ((this.phase === "idle" || this.phase === "failed") && !this.senders.has("microphone")) {
      this.microphoneDeviceId = deviceId || undefined;
      return;
    }
    const generation = this.generation;
    await this.serializeMedia(async () => {
      const microphone = this.senders.get("microphone");
      // Without a publication the choice would not be in use; do not accept it.
      if (!microphone) throw new Error("Voice is still connecting. Choose your microphone once it has connected.");
      const old = microphone.track;
      const oldCapture = old && this.captures.get(old);
      let track: MediaStreamTrack | undefined;
      let senderReplaced = false;
      // Enhanced filters are CPU-heavy. Do not run two pipelines while preparing
      // a replacement; the brief overlap can starve the active worklet and end
      // its track, which escalates an ordinary device change into a full rejoin.
      await oldCapture?.pause();
      try {
        track = await this.openMicrophone(deviceId || undefined);
        if (generation !== this.generation || this.senders.get("microphone") !== microphone)
          throw new Error("Call session changed.");
        track.enabled = !this.muted;
        await microphone.sender.replaceTrack(this.muted || this.monitoring ? null : track);
        senderReplaced = true;
        if (generation !== this.generation) throw new Error("Call session changed.");
        // It can end while the sender swaps, before it counts as published.
        if (track.readyState !== "live") throw new Error(MICROPHONE_DISCONNECTED);
        track.enabled = this.monitoring || !this.muted;
        if (this.monitoring) this.monitorStream = new MediaStream([this.captures.get(track)?.naturalTrack ?? track]);
        if (generation !== this.generation) throw new Error("Call session changed.");
        microphone.track = track;
        this.localMedia = new MediaStream([track]);
        this.microphoneDeviceId = deviceId || undefined;
        const wasListening = this.microphoneLost;
        this.microphoneLost = false;
        this.listeningReason = undefined;
        if (this.microphoneStatus === LISTENING_STATUS) this.microphoneStatus = undefined;
        if (old) this.stopMicrophone(old);
        this.syncCapturePower();
        this.emit();
        // Others stop seeing this call as listening (the call itself stays muted).
        if (wasListening && this.token) void this.setState().catch((error) => this.emit(message(error)));
      } catch (error) {
        if (generation !== this.generation) {
          if (track) this.stopMicrophone(track);
          throw error;
        }
        let rollbackFailed = false;
        try {
          await oldCapture?.resume();
        } catch {
          rollbackFailed = true;
        }
        if (senderReplaced && generation === this.generation && this.senders.get("microphone") === microphone) {
          try {
            await microphone.sender.replaceTrack(this.muted || this.monitoring || !old ? null : old);
            if (this.monitoring && old) this.monitorStream = new MediaStream([oldCapture?.naturalTrack ?? old]);
          } catch {
            rollbackFailed = true;
          }
        }
        if (track) this.stopMicrophone(track);
        if (rollbackFailed && generation === this.generation) this.scheduleReconnect("microphone change failed");
        // Callers show this text; a raw DOMException message is not for people.
        throw new Error(message(error), { cause: error });
      }
    }, generation);
  }

  /**
   * The API pulls everyone present while joining, into a receive-only session
   * with no negotiated connection, which Cloudflare answers at once. Answer that
   * offer on a second connection, which then connects alongside the microphone.
   */
  private acceptJoinPulls(joined: JoinResponse, generation: number, warmReceive?: RTCPeerConnection) {
    // A warm receive connection is already connected, and later pulls use it too.
    if (warmReceive) this.receivePc = this.makePeerConnection(joined.iceServers, true, warmReceive);
    const pulled = joined.receive;
    if (!pulled?.sessionDescription) return Promise.resolve();
    const offer = pulled.sessionDescription;
    return this.serialize(async () => {
      const pc = (this.receivePc ??= this.makePeerConnection(joined.iceServers, true));
      // Map every allocated MID before applying the offer; ontrack uses it.
      for (const { trackId, mid } of pulled.tracks ?? []) this.subscriptions.set(trackId, mid);
      await pc.setRemoteDescription(withOpusDtx(offer));
      await pc.setLocalDescription(await pc.createAnswer());
      if (generation !== this.generation) throw new Error("Call session changed.");
      await this.negotiateAnswer(pc, this.token, generation);
    }, generation);
  }

  /**
   * Sends the local SDP answer for a pending pull, retrying explicit
   * pre-mutation draining rejections with the same answer rather than dropping
   * the call. Generic 5xx/timeouts stay ambiguous and trigger recovery.
   */
  private async negotiateAnswer(pc: RTCPeerConnection, token: string | undefined, generation: number) {
    const signal = this.captureController.signal;
    const sessionDescription = await localDescription(pc, signal);
    for (let attempt = 0; ; attempt++) {
      if (generation !== this.generation || !this.owns(pc)) return;
      try {
        await this.api("negotiate", { sessionDescription }, token);
        return;
      } catch (error) {
        if (!preMutationDraining(error) || attempt >= 3 || signal.aborted || generation !== this.generation)
          throw error;
        await sleepAbortable(250 * 2 ** attempt, signal);
      }
    }
  }

  /**
   * Hearing the people present at join completes after Joined. Its time is
   * reported separately; failing to finish it is a lost connection, as it was
   * when Join waited for it.
   */
  private watchJoinPulls(pulls: Promise<void>, generation: number, started: number) {
    void pulls
      .then(async () => {
        const receiver = this.receivePc;
        if (!receiver || generation !== this.generation) return;
        await waitFor(
          receiver,
          "connectionstatechange",
          CONNECT_TIMEOUT_MS,
          () => receiver.connectionState === "connected",
          this.captureController.signal,
        );
        if (generation !== this.generation || receiver !== this.receivePc || !this.joinTiming) return;
        this.joinTiming.hearingMs = performance.now() - started;
        // Shown now, not only at the next stats sample.
        if (this.diagnostics) this.diagnostics = { ...this.diagnostics, hearingMs: this.joinTiming.hearingMs };
        this.emit();
      })
      .catch((error) => {
        if (generation === this.generation) this.scheduleReconnect(reconnectReason("hearing others", error));
      });
  }

  /**
   * The connection holding subscriptions, once connected. Cloudflare holds a
   * pull into a negotiated but unconnected session for about 11 s and then
   * answers 425 "Session is not ready yet" (live-verified).
   */
  private async pullConnection() {
    const pc = this.receivePc ?? this.requirePc();
    await waitFor(
      pc,
      "connectionstatechange",
      CONNECT_TIMEOUT_MS,
      () => pc.connectionState === "connected",
      this.captureController.signal,
    );
    return pc;
  }

  /** Resolves false when the source exists but its track cannot be pulled yet. */
  private subscribe(trackId: string) {
    const generation = this.generation;
    return this.serialize(async () => {
      if (this.subscriptions.has(trackId)) return true;
      const pc = await this.pullConnection();
      const token = this.token;
      let response: SessionDescriptionResponse;
      try {
        response = await this.api<SessionDescriptionResponse>("subscribe", { trackId }, token);
      } catch (error) {
        // Ordinary departure or explicit pre-mutation draining leaves the call
        // healthy; retryUnavailable will pull the track on backoff.
        if (
          (error instanceof CallApiError && error.status === 404 && error.code === "track_gone") ||
          preMutationDraining(error)
        )
          return false;
        throw error;
      }
      if (generation !== this.generation || !this.owns(pc)) return true;
      const mid = response.tracks?.[0]?.mid;
      if (!mid) throw new Error("Couldn’t connect to the call. Try again.");
      this.subscriptions.set(trackId, mid);
      if (response.sessionDescription) {
        await pc.setRemoteDescription(withOpusDtx(response.sessionDescription));
        await pc.setLocalDescription(await pc.createAnswer());
        await this.negotiateAnswer(pc, token, generation);
      } else if (response.requiresImmediateRenegotiation) {
        throw new Error("Couldn’t connect to the call. Try again.");
      }
      return true;
    }, generation);
  }

  /** Resolves false when some sources cannot be pulled yet; "unsupported" for an API without batches. */
  private subscribeMany(trackIds: string[]) {
    const generation = this.generation;
    return this.serialize(async (): Promise<boolean | "unsupported"> => {
      const wanted = trackIds.filter((id) => !this.subscriptions.has(id));
      if (!wanted.length) return true;
      const token = this.token;
      const pc = await this.pullConnection();
      let response: BatchSubscribeResponse;
      try {
        response = await this.api<BatchSubscribeResponse>("subscribe", { trackIds: wanted }, token);
      } catch (error) {
        if (
          (error instanceof CallApiError && error.status === 404 && error.code === "track_gone") ||
          preMutationDraining(error)
        )
          return false;
        // An API without batches rejects the field during deserialization, before any mutation.
        if (error instanceof CallApiError && error.status === 422) {
          this.batchUnsupported = true;
          return "unsupported";
        }
        throw error;
      }
      if (generation !== this.generation || !this.owns(pc)) return true;
      // Map every allocated MID before applying the offer; ontrack uses it.
      for (const { trackId, mid } of response.tracks ?? []) this.subscriptions.set(trackId, mid);
      if (response.sessionDescription) {
        await pc.setRemoteDescription(withOpusDtx(response.sessionDescription));
        await pc.setLocalDescription(await pc.createAnswer());
        await this.negotiateAnswer(pc, token, generation);
      } else if (response.requiresImmediateRenegotiation) {
        throw new Error("Couldn’t connect to the call. Try again.");
      }
      return !response.gone?.length;
    }, generation);
  }

  private unsubscribe(trackIds: string[]) {
    const generation = this.generation;
    return this.serialize(async () => {
      const departed = trackIds.flatMap((trackId) => {
        const mid = this.subscriptions.get(trackId);
        return mid ? [{ trackId, mid }] : [];
      });
      if (!departed.length) return;
      // A departed source is no longer playable, regardless of cleanup latency.
      for (const { trackId } of departed) {
        this.remoteMedia
          .get(trackId)
          ?.stream.getTracks()
          .forEach((track) => track.stop());
        this.remoteMedia.delete(trackId);
        this.unassignedMedia.delete(trackId);
      }
      this.emit();
      // Force-close negotiates no SDP and each close is one atomic server update,
      // so several departures cost one round trip rather than one each.
      // With a receive session, subscription and publication MIDs may be equal.
      const results = await Promise.allSettled(
        departed.map(({ mid }) => this.closeMid(mid, this.token, !!this.receivePc)),
      );
      if (generation !== this.generation) return;
      let failure: unknown;
      results.forEach((result, index) => {
        if (result.status === "fulfilled") this.subscriptions.delete(departed[index].trackId);
        // Keep healthy media and retry a transiently failed MID on the next
        // roster reconciliation/lease heartbeat, not a new join.
        else if (!transientControlError(result.reason)) failure ??= result.reason;
      });
      if (failure) throw failure;
    }, generation);
  }

  private async closeMid(mid: string, token = this.token, subscription = false) {
    // With a receive session, publication and subscription MIDs may be equal.
    try {
      await this.api("close", subscription ? { mid, subscription } : { mid }, token, SNAPSHOT_TIMEOUT_MS);
    } catch (error) {
      if (error instanceof CallApiError && error.status === 404) return;
      throw error;
    }
  }

  private startPolling() {
    window.clearInterval(this.pollTimer);
    this.stopStatsTimer();
    // Gateway snapshots handle discovery; command snapshots still renew the lease and repair missed state.
    const generation = this.generation;
    if (this.pollAgain)
      void this.poll().catch((error) => {
        if (generation === this.generation) this.scheduleReconnect(reconnectReason("roster sync", error));
      });
    this.pollTimer = window.setInterval(
      () =>
        void this.poll(true).catch((error) => {
          if (generation === this.generation) this.scheduleReconnect(reconnectReason("heartbeat", error));
        }),
      15_000,
    );
    void this.readStats();
    this.syncStatsTimer();
  }

  private stopStatsTimer() {
    window.clearInterval(this.statsTimer);
    this.statsTimer = undefined;
    if (this.statsVisibilityListener && typeof document !== "undefined") {
      document.removeEventListener("visibilitychange", this.statsVisibilityListener);
      this.statsVisibilityListener = undefined;
    }
  }

  private syncStatsTimer() {
    this.stopStatsTimer();
    if (!this.diagnosticsWatched || this.phase !== "connected") return;
    const update = () => {
      window.clearInterval(this.statsTimer);
      this.statsTimer = undefined;
      if (typeof document !== "undefined" && document.hidden) return;
      void this.readStats();
      this.statsTimer = window.setInterval(() => void this.readStats(), 1_000);
    };
    if (typeof document !== "undefined") {
      this.statsVisibilityListener = update;
      document.addEventListener("visibilitychange", update);
    }
    update();
  }

  /** While true, every stats sample (once a second) updates the view. */
  watchDiagnostics(watched: boolean) {
    this.diagnosticsWatched = watched;
    if (watched && this.diagnostics) this.emit();
    this.syncStatsTimer();
  }

  private async readStats() {
    const pc = this.pc;
    if (!pc || this.phase !== "connected") return;
    if (this.diagnostics && (!this.diagnosticsWatched || (typeof document !== "undefined" && document.hidden))) return;
    try {
      const peers = [pc, this.receivePc].filter((peer): peer is RTCPeerConnection => !!peer);
      const reports = await Promise.all(peers.map((peer) => peer.getStats()));
      if (pc !== this.pc) return;
      let received = 0,
        sent = 0,
        lost = 0,
        jitter = 0,
        rtt = 0,
        relay = false;
      // Per-stream counters separate "nothing arrives" from "arrives but is silent".
      const outbound: object[] = [],
        inbound: object[] = [],
        sources: object[] = [];
      const level = (value: unknown) => (typeof value === "number" ? Number(value.toFixed(4)) : undefined);
      for (const report of reports)
        report.forEach((stat) => {
          if (stat.type === "outbound-rtp") {
            sent += stat.bytesSent ?? 0;
            outbound.push({
              mid: stat.mid,
              packetsSent: stat.packetsSent,
              bytesSent: stat.bytesSent,
              active: stat.active,
            });
          }
          if (stat.type === "media-source" && stat.kind === "audio") {
            sources.push({ audioLevel: level(stat.audioLevel), totalAudioEnergy: level(stat.totalAudioEnergy) });
          }
          if (stat.type === "inbound-rtp") {
            received += stat.bytesReceived ?? 0;
            lost += stat.packetsLost ?? 0;
            jitter = Math.max(jitter, stat.jitter ?? 0);
            inbound.push({
              mid: stat.mid,
              packetsReceived: stat.packetsReceived,
              bytesReceived: stat.bytesReceived,
              audioLevel: level(stat.audioLevel),
              totalSamplesReceived: stat.totalSamplesReceived,
              concealedSamples: stat.concealedSamples,
            });
          }
          if (stat.type === "candidate-pair" && stat.state === "succeeded" && stat.nominated) {
            rtt = Math.max(rtt, stat.currentRoundTripTime ?? 0);
            // Unanswered checks before connecting show retransmission delay in setup.
            if (this.joinTiming && this.joinTiming.checks === undefined && typeof stat.requestsSent === "number") {
              this.joinTiming.checks = `${stat.requestsSent} sent · ${stat.responsesReceived ?? 0} answered`;
            }
            relay ||= report.get(stat.localCandidateId)?.candidateType === "relay";
          }
        });
      const sampledAt = performance.now();
      const elapsed = sampledAt - (this.previousStats?.sampledAt ?? sampledAt);
      const receiveBitrate =
        elapsed > 0 ? Math.max(0, ((received - (this.previousStats?.received ?? received)) * 8_000) / elapsed) : 0;
      const sendBitrate =
        elapsed > 0 ? Math.max(0, ((sent - (this.previousStats?.sent ?? sent)) * 8_000) / elapsed) : 0;
      this.previousStats = { received, sent, sampledAt };
      this.mediaDetail = { outbound, sources, inbound };
      if (!this.joinTiming) return;
      const first = !this.diagnostics;
      this.diagnostics = {
        ...this.joinTiming,
        receivedBytes: received,
        sentBytes: sent,
        receiveBitrate,
        sendBitrate,
        packetsLost: lost,
        maxJitterMs: jitter * 1_000,
        roundTripMs: rtt * 1_000,
        route: relay ? "relay" : rtt > 0 ? "direct" : "unknown",
      };
      if (first || this.diagnosticsWatched) this.emit();
    } catch {
      /* Stats support varies; diagnostics must never interrupt media. */
    }
  }

  private renewLease(): Promise<boolean> {
    if (this.snapshotPromise) return this.snapshotPromise;
    const generation = this.generation;
    const started = performance.now();
    const invalidation = this.snapshotInvalidation;
    const pushedVersion = this.pushedSnapshotVersion;
    const pending = this.api<CallSnapshot & { revision?: number }>("snapshot", {}, this.token, SNAPSHOT_TIMEOUT_MS)
      .then((snapshot) => {
        if (generation !== this.generation) return false;
        window.clearTimeout(this.pollRetryTimer);
        this.controlFailedSince = undefined;
        if (invalidation !== this.snapshotInvalidation) this.pollAgain = true;
        else if (pushedVersion === this.pushedSnapshotVersion || snapshot.revision !== undefined)
          this.queueSnapshot(snapshot);
        return true;
      })
      .catch((error) => {
        if (generation !== this.generation) return false;
        if (this.phase !== "connected") throw error;
        this.controlFailedSince ??= started;
        if (!transientControlError(error) || performance.now() - this.controlFailedSince >= CONTROL_RECOVERY_MS) {
          this.scheduleReconnect(reconnectReason("lease renewal", error));
        } else {
          window.clearTimeout(this.pollRetryTimer);
          this.pollRetryTimer = window.setTimeout(() => {
            if (generation === this.generation)
              void this.poll(true).catch((error) => {
                if (generation === this.generation) this.scheduleReconnect(reconnectReason("heartbeat", error));
              });
          }, 3_000);
        }
        return false;
      })
      .finally(() => {
        if (this.snapshotPromise === pending) this.snapshotPromise = undefined;
      });
    this.snapshotPromise = pending;
    return pending;
  }

  private poll(heartbeat = false): Promise<void> {
    if (this.phase !== "connected" && this.phase !== "joining") return Promise.resolve();
    // Renew even while reconciliation is waiting on a slow media operation.
    if (heartbeat) {
      const generation = this.generation;
      const renewal = this.snapshotPromise
        ? this.snapshotPromise.then((renewed) =>
            renewed && generation === this.generation ? this.renewLease() : false,
          )
        : this.renewLease();
      return renewal.then((renewed) => (renewed && generation === this.generation ? this.poll() : undefined));
    }
    this.pollAgain = true;
    if (this.pollPromise) return this.pollPromise;
    const generation = this.generation;
    const refresh = async () => {
      while (this.pollAgain && generation === this.generation) {
        this.pollAgain = false;
        const snapshot = this.pendingSnapshot;
        this.pendingSnapshot = undefined;
        if (!snapshot) {
          if (!(await this.renewLease())) return;
          continue;
        }
        const pushedVersion = this.pushedSnapshotVersion;
        if (generation !== this.generation) return;
        if (
          snapshot.revision !== undefined &&
          this.latestRevision !== undefined &&
          snapshot.revision < this.latestRevision
        )
          continue;
        if (snapshot.revision !== undefined) this.latestRevision = snapshot.revision;
        if (pushedVersion !== this.pushedSnapshotVersion) continue;
        // ontrack uses the roster to associate arriving media with its owner.
        const prevStartedAt = this.sessionStartedAt;
        const prevParticipants = this.participants;
        const prevScreenShare = this.screenShare;
        this.sessionStartedAt = snapshot.sessionStartedAt;
        this.setParticipants(snapshot.participants);
        this.reconcileScreenShare();
        const available = new Set(
          snapshot.participants.flatMap((participant) => participant.tracks.map((track) => track.id)),
        );
        const departed = [...this.subscriptions.keys()].filter((id) => !available.has(id));
        if (departed.length) await this.unsubscribe(departed);
        if (generation !== this.generation) return;
        let unavailable = false;
        // Microphones play at once; a screen share only for someone who opens it.
        const missing = snapshot.participants
          .filter((participant) => participant.id !== this.selfId)
          .flatMap((participant) =>
            participant.tracks.filter((track) => this.wanted(participant, track)).map((track) => track.id),
          )
          .filter((id) => !this.subscriptions.has(id));
        // Several sources share one provider request and one SDP exchange.
        const batched =
          missing.length > 1 && !this.batchUnsupported ? await this.subscribeMany(missing) : "unsupported";
        if (batched === "unsupported") {
          for (const participant of snapshot.participants) {
            if (participant.id === this.selfId) continue;
            for (const track of participant.tracks) {
              if (!this.wanted(participant, track)) continue;
              if (generation !== this.generation) return;
              if (pushedVersion !== this.pushedSnapshotVersion) break;
              if (!this.subscriptions.has(track.id) && !(await this.subscribe(track.id))) unavailable = true;
            }
          }
        } else if (!batched) unavailable = true;
        if (pushedVersion !== this.pushedSnapshotVersion) continue;
        this.retryUnavailable(unavailable, generation);
        const changed =
          prevStartedAt !== this.sessionStartedAt ||
          prevScreenShare !== this.screenShare ||
          departed.length > 0 ||
          missing.length > 0 ||
          !participantsEqual(prevParticipants, snapshot.participants);
        if (generation === this.generation && changed) {
          this.emit();
        }
      }
    };
    const pending = refresh().finally(() => {
      if (this.pollPromise === pending) this.pollPromise = undefined;
    });
    this.pollPromise = pending;
    return pending;
  }

  private retryUnavailable(unavailable: boolean, generation: number) {
    // A newly published source can be listed before it sends media, and the
    // provider refuses pulls until then. Re-check soon rather than waiting for
    // the next roster change or lease heartbeat; a departed source drops out.
    window.clearTimeout(this.unavailableRetryTimer);
    if (!unavailable || this.unavailableRetries >= PULL_RETRY_DELAYS_MS.length) {
      if (!unavailable) this.unavailableRetries = 0;
      return;
    }
    const delay = PULL_RETRY_DELAYS_MS[this.unavailableRetries++];
    this.unavailableRetryTimer = window.setTimeout(() => {
      if (generation !== this.generation) return;
      void this.poll().catch((error) => {
        if (generation === this.generation) this.scheduleReconnect(reconnectReason("roster sync", error));
      });
    }, delay);
  }

  private scheduleReconnect(reason: string) {
    if (this.phase !== "connected" && this.phase !== "joining") return;
    // Kept across the rejoin, so a report taken afterwards still says why.
    this.lastReconnect = {
      reason,
      at: new Date().toISOString(),
      phase: this.phase,
      peer: this.pc?.connectionState,
      receivePeer: this.receivePc?.connectionState,
      participants: this.participants.length,
      subscriptions: this.subscriptions.size,
    };
    this.phase = "reconnecting";
    ++this.generation;
    this.captureController.abort(new Error("Voice connection interrupted."));
    this.events?.stop();
    this.emit();
    window.clearTimeout(this.reconnectTimer);
    this.reconnectTimer = window.setTimeout(() => void this.rejoin(), Math.min(1_000 * 2 ** this.reconnects, 5_000));
  }

  private async rejoin() {
    if (++this.reconnects > MAX_REJOINS) {
      void this.teardown(true);
      this.resetMonitoring();
      this.phase = "failed";
      this.emit("Connection lost. Please join again.");
      return;
    }
    const generation = ++this.generation;
    // Start old-capability cleanup without putting the replacement session
    // behind provider latency. teardown has already stopped local media here.
    void this.teardown(false);
    if (generation !== this.generation) return;
    this.phase = "joining";
    this.emit();
    const started = performance.now();
    let captured: MediaStreamTrack | undefined;
    try {
      const prepared = await this.prepareJoin(started);
      captured = prepared.microphone;
      if (generation !== this.generation) {
        if (prepared.warm) closeWarmVoice(prepared.warm);
        else prepared.publication.pc.close();
        if (prepared.microphone) this.stopMicrophone(prepared.microphone);
        void this.api("leave", {}, prepared.joined.token).catch(() => undefined);
        return;
      }
      await this.connectPrepared(prepared, generation, started, "Rejoined");
      this.reconnects = 0;
      if (this.monitoring) {
        const microphone = this.senders.get("microphone")?.track;
        if (microphone)
          this.monitorStream = new MediaStream([this.captures.get(microphone)?.naturalTrack ?? microphone]);
        this.emit();
      }
    } catch {
      if (captured) this.stopMicrophone(captured);
      if (generation !== this.generation) return;
      // Stop the failed attempt before scheduling another one; its leave can
      // finish independently of the next generation.
      void this.teardown(false);
      this.scheduleReconnect("rejoin failed");
    }
  }

  async leave() {
    if (this.phase === "idle") return;
    this.leaveImmediately();
    this.emit();
  }

  /** Releases the call-audio provider slot in addition to stopping the active call. */
  destroy() {
    this.leaveImmediately();
    this.releaseCallAudio?.();
    this.releaseCallAudio = undefined;
  }

  leaveImmediately() {
    ++this.generation;
    this.phase = "idle";
    this.resetMonitoring();
    this.participants = [];
    this.selfId = undefined;
    // Teardown stops local media synchronously. Provider cleanup owns only the
    // captured old token and must not hold up Leave or the next Join.
    void this.teardown(false);
    this.dpdfnet.stop();
  }

  private teardown(skipLeave: boolean, preserve?: MediaStreamTrack) {
    window.clearInterval(this.pollTimer);
    window.clearTimeout(this.reconnectTimer);
    const token = this.token;
    for (const publication of this.senders.values()) if (publication.track !== preserve) publication.track?.stop();
    this.stopEverything(preserve);
    return !skipLeave && token ? this.api("leave", {}, token).catch(() => undefined) : Promise.resolve();
  }

  private stopEverything(preserve?: MediaStreamTrack) {
    this.turnRenewal?.stop();
    this.turnRenewal = undefined;
    window.clearTimeout(this.disconnectTimer);
    this.disconnectTimer = undefined;
    window.clearTimeout(this.pollRetryTimer);
    window.clearTimeout(this.unavailableRetryTimer);
    this.unavailableRetries = 0;
    window.clearTimeout(this.eventRetryTimer);
    window.clearTimeout(this.stateRetryTimer);
    this.statePromise = undefined;
    this.snapshotPromise = undefined;
    this.queue = Promise.resolve();
    this.mediaQueue = Promise.resolve();
    this.eventRetryAttempts = 0;
    this.eventDrainRetries = 0;
    this.controlFailedSince = undefined;
    this.stateDirty = false;
    this.captureController.abort();
    this.events?.stop();
    this.events = undefined;
    this.captureController = new AbortController();
    for (const capture of this.captures.values()) capture.stop();
    this.captures.clear();
    this.stopStatsTimer();
    this.diagnostics = undefined;
    this.previousStats = undefined;
    this.mediaDetail = undefined;
    this.joinTiming = undefined;
    this.microphoneStatus = undefined;
    this.microphoneLost = false;
    this.listeningReason = undefined;
    this.microphoneRecovery = undefined;
    this.microphoneRecovered = undefined;
    this.monitorStream = undefined;
    this.localTestTrack = undefined;
    this.endScreenShare();
    this.watching.clear();
    this.shareSettings = undefined;
    this.pc?.getReceivers().forEach((receiver) => receiver.track.stop());
    this.pc?.getSenders().forEach((sender) => {
      if (sender.track !== preserve) sender.track?.stop();
    });
    for (const publication of this.senders.values()) if (publication.track !== preserve) publication.track?.stop();
    this.pc?.close();
    this.receivePc?.getReceivers().forEach((receiver) => receiver.track.stop());
    this.receivePc?.close();
    window.clearTimeout(this.receiveDisconnectTimer);
    this.receiveDisconnectTimer = undefined;
    this.pc = undefined;
    this.receivePc = undefined;
    this.token = undefined;
    this.senders.clear();
    this.subscriptions.clear();
    this.remoteMedia.clear();
    this.unassignedMedia.clear();
    this.localMedia = undefined;
    this.pollPromise = undefined;
    this.pollAgain = false;
    this.pendingSnapshot = undefined;
    this.pushedSnapshotVersion = 0;
    this.latestRevision = undefined;
    this.sessionStartedAt = undefined;
    this.joinStartedAt = undefined;
    this.noiseAssets.scheduleEvict();
  }

  private resetMonitoring() {
    if (!this.monitoring) {
      this.stopLocalMicTest();
      return;
    }
    this.monitoring = false;
    this.muted = this.stateBeforeMonitoring?.muted ?? false;
    this.deafened = this.stateBeforeMonitoring?.deafened ?? false;
    this.stateBeforeMonitoring = undefined;
    this.monitorStream = undefined;
    this.localTestTrack = undefined;
  }

  private requirePc() {
    if (!this.pc) throw new Error("There is no active media session.");
    return this.pc;
  }
}

function participantsEqual(a: CallSnapshot["participants"], b: CallSnapshot["participants"]): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const left = a[i];
    const right = b[i];
    if (
      left.id !== right.id ||
      left.name !== right.name ||
      left.avatarId !== right.avatarId ||
      left.avatarAsset !== right.avatarAsset ||
      left.avatarUrl !== right.avatarUrl ||
      left.muted !== right.muted ||
      left.deafened !== right.deafened ||
      left.listening !== right.listening ||
      left.sharing !== right.sharing ||
      left.own !== right.own ||
      left.tracks.length !== right.tracks.length
    ) {
      return false;
    }
    for (let j = 0; j < left.tracks.length; j++) {
      const lt = left.tracks[j];
      const rt = right.tracks[j];
      if (lt.id !== rt.id || lt.kind !== rt.kind) return false;
    }
  }
  return true;
}
