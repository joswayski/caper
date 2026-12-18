const GATEWAY_PATH = "/api/chat/events";
const HEARTBEAT_INTERVAL_MS = 10_000;
const HEARTBEAT_TIMEOUT_MS = 30_000;
const OPEN_TIMEOUT_MS = 10_000;
const IDLE_CLOSE_MS = 1_000;
const ACTIVITY_THROTTLE_MS = 1_000;
const ACTIVITY_REPEAT_MS = 30_000;
const MAX_COMMAND_TIMEOUT_MS = 35_000;
const MAX_SUBSCRIPTION_RETRIES = 8;

/** `dnd`: connected with Do Not Disturb on, which shows instead of online or idle. */
export type PresenceStatus = "online" | "idle" | "dnd" | "offline";
export interface PresenceMember {
  userId: string;
  status: PresenceStatus;
}
export type SubscriptionKind = "chat" | "media" | "presence" | "notifications" | "profiles";
/** Kinds an older gateway may not know: its error means "unavailable", never a reason to drop a socket. */
const OPTIONAL_KINDS = new Set<SubscriptionKind>(["profiles"]);

export interface SubscriptionRequest {
  kind: SubscriptionKind;
  channelId?: string;
  after?: string;
  token?: string;
  spaceId?: string;
  userIds?: string[];
  /** Chat only: this client draws link previews and wants `message.embeds`. */
  embeds?: boolean;
  allMembers?: boolean;
}

export interface SubscriptionCallbacks {
  event: (event: unknown) => void;
  status?: (online: boolean) => void;
  error?: (error: GatewayError) => void;
  cursor?: () => string;
}

export interface GatewaySubscription {
  readonly id: string;
  readonly ready: Promise<void>;
  unsubscribe(): void;
}

export interface CommandRequest {
  method: string;
  body?: object;
  channelId?: string;
  token?: string;
  chatToken?: string;
  timeoutMs?: number;
  signal?: AbortSignal;
}

interface SocketLike {
  readonly readyState?: number;
  send(data: string): void;
  close(code?: number, reason?: string): void;
  addEventListener(type: "open" | "message" | "close" | "error", listener: (event: Event | MessageEvent) => void): void;
}

type SocketFactory = (url: string) => SocketLike;

interface StreamSubscription {
  subscribed: boolean;
  position?: bigint;
  notificationReady?: boolean;
  snapshotRevision?: number;
  pendingEvent?: unknown;
}

interface Stream {
  socket: SocketLike;
  hello: boolean;
  draining: boolean;
  serverOffsetMs: number;
  closed: boolean;
  subscriptions: Map<string, StreamSubscription>;
  openTimer?: ReturnType<typeof setTimeout>;
  heartbeatTimer?: ReturnType<typeof setInterval>;
  watchdog?: ReturnType<typeof setTimeout>;
}

interface LogicalSubscription {
  id: string;
  request: SubscriptionRequest;
  callbacks: SubscriptionCallbacks;
  position?: bigint;
  revision?: number;
  readySettled: boolean;
  retries: number;
  retryTimer?: ReturnType<typeof setTimeout>;
  resolve: () => void;
  reject: (error: Error) => void;
}

interface PendingCommand {
  frame: Record<string, unknown>;
  resolve: (value: unknown) => void;
  reject: (error: unknown) => void;
  timer: ReturnType<typeof setTimeout>;
  deadline: number;
  retries: number;
  retryTimer?: ReturnType<typeof setTimeout>;
  sentOn?: Stream;
  signal?: AbortSignal;
  abort?: () => void;
}

export class GatewayError extends Error {
  readonly status: number;
  readonly code?: string;

  constructor(status: number, message: string, code?: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

let lastActivityAt = Date.now();
let singleton: AppGateway | undefined;

function socketUrl() {
  const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
  return new URL(GATEWAY_PATH, `${protocol}//${window.location.host}`).toString();
}

function sequence(value: string) {
  if (!/^(0|[1-9]\d*)$/.test(value)) throw new Error("Invalid chat sequence.");
  return BigInt(value);
}

function frameData(data: unknown): Record<string, unknown> {
  if (typeof data !== "string" || data.length > 256 * 1024) throw new Error("Invalid gateway frame.");
  const value: unknown = JSON.parse(data);
  if (!value || typeof value !== "object") throw new Error("Invalid gateway frame.");
  return value as Record<string, unknown>;
}

function errorBody(body: unknown, fallback: string) {
  if (!body || typeof body !== "object") return { message: fallback, code: undefined };
  const detail = body as { error?: unknown; code?: unknown };
  return {
    message: typeof detail.error === "string" ? detail.error : fallback,
    code: typeof detail.code === "string" ? detail.code : undefined,
  };
}

export class AppGateway {
  private active?: Stream;
  private candidate?: Stream;
  private reconnectTimer?: ReturnType<typeof setTimeout>;
  private idleTimer?: ReturnType<typeof setTimeout>;
  private activityTimer?: ReturnType<typeof setTimeout>;
  private lastActivitySentAt = 0;
  private reconnects = 0;
  private idleTimeoutMs = 600_000;
  private readonly subscriptions = new Map<string, LogicalSubscription>();
  private readonly sharedFeeds = new Map<
    string,
    { id: string; online: boolean; listeners: Set<SubscriptionCallbacks>; ready: Promise<void> }
  >();
  private readonly commands = new Map<string, PendingCommand>();
  private readonly socketFactory: SocketFactory;
  private readonly random: () => number;

  constructor(socketFactory: SocketFactory = (url) => new WebSocket(url), random: () => number = Math.random) {
    this.socketFactory = socketFactory;
    this.random = random;
    lastActivityAt = Date.now();
    if (typeof window !== "undefined" && typeof window.addEventListener === "function") {
      window.addEventListener("pointerdown", this.activity, { passive: true });
      window.addEventListener("pointermove", this.activity, { passive: true });
      window.addEventListener("keydown", this.activity);
      window.addEventListener("touchstart", this.activity, { passive: true });
      window.addEventListener("input", this.activity, { passive: true });
      window.addEventListener("online", this.online);
    }
    if (typeof document !== "undefined" && typeof document.addEventListener === "function") {
      document.addEventListener("visibilitychange", this.visible);
    }
  }

  subscribe(request: SubscriptionRequest, callbacks: SubscriptionCallbacks): GatewaySubscription {
    if (request.kind === "presence" && (request.userIds?.length ?? 0) > 100) {
      throw new Error("Presence subscriptions support at most 100 users.");
    }
    const sharedKey =
      (request.kind === "notifications" || request.kind === "profiles") &&
      request.after === undefined &&
      !request.channelId &&
      !request.spaceId &&
      !request.token &&
      !callbacks.cursor
        ? request.kind
        : undefined;
    if (sharedKey) {
      const existing = this.sharedFeeds.get(sharedKey);
      if (existing) {
        existing.listeners.add(callbacks);
        callbacks.status?.(existing.online);
        return {
          id: existing.id,
          ready: existing.ready,
          unsubscribe: () => {
            existing.listeners.delete(callbacks);
            if (existing.listeners.size === 0 && this.sharedFeeds.get(sharedKey) === existing) {
              this.sharedFeeds.delete(sharedKey);
              this.unsubscribe(existing.id);
            }
          },
        };
      }
      const listeners = new Set<SubscriptionCallbacks>([callbacks]);
      const shared = { id: "", online: false, listeners, ready: Promise.resolve() };
      const fanned: SubscriptionCallbacks = {
        event: (value) => {
          for (const listener of Array.from(listeners)) listener.event(value);
        },
        status: (online) => {
          shared.online = online;
          for (const listener of Array.from(listeners)) listener.status?.(online);
        },
        error: (error) => {
          if (this.sharedFeeds.get(sharedKey) === shared) this.sharedFeeds.delete(sharedKey);
          for (const listener of Array.from(listeners)) listener.error?.(error);
        },
      };
      const base = this.subscribeWire(request, fanned);
      shared.id = base.id;
      shared.ready = base.ready;
      this.sharedFeeds.set(sharedKey, shared);
      return {
        id: base.id,
        ready: base.ready,
        unsubscribe: () => {
          listeners.delete(callbacks);
          if (listeners.size === 0 && this.sharedFeeds.get(sharedKey) === shared) {
            this.sharedFeeds.delete(sharedKey);
            base.unsubscribe();
          }
        },
      };
    }
    return this.subscribeWire(request, callbacks);
  }

  private subscribeWire(request: SubscriptionRequest, callbacks: SubscriptionCallbacks): GatewaySubscription {
    const id = crypto.randomUUID();
    let resolve!: () => void;
    let reject!: (error: Error) => void;
    const ready = new Promise<void>((yes, no) => {
      resolve = yes;
      reject = no;
    });
    const subscription: LogicalSubscription = {
      id,
      request,
      callbacks,
      readySettled: false,
      retries: 0,
      resolve,
      reject,
    };
    this.subscriptions.set(id, subscription);
    callbacks.status?.(false);
    this.cancelIdleClose();
    this.ensureConnected();
    if (this.active?.hello) this.sendSubscription(this.active, subscription);
    if (this.candidate?.hello) this.sendSubscription(this.candidate, subscription);
    return {
      id,
      ready,
      unsubscribe: () => this.unsubscribe(id),
    };
  }

  command(request: CommandRequest): Promise<unknown> {
    if (request.signal?.aborted) return Promise.reject(request.signal.reason);
    if (request.method === "typing" && !this.active?.hello) {
      return Promise.reject(new GatewayError(503, "Typing is unavailable while reconnecting."));
    }
    const id = crypto.randomUUID();
    const createdAt = Date.now();
    const timeoutMs = Math.min(request.timeoutMs ?? 25_000, MAX_COMMAND_TIMEOUT_MS);
    const frame = {
      type: "command",
      id,
      method: request.method,
      ...(request.channelId ? { channelId: request.channelId } : {}),
      ...(request.token ? { token: request.token } : {}),
      ...(request.chatToken ? { chatToken: request.chatToken } : {}),
      body: request.body ?? {},
    };
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.finishCommand(id, undefined, new DOMException("The request timed out.", "AbortError"));
      }, timeoutMs);
      const pending: PendingCommand = {
        frame,
        resolve,
        reject,
        timer,
        signal: request.signal,
        deadline: createdAt + timeoutMs,
        retries: 0,
      };
      if (request.signal) {
        pending.abort = () => this.finishCommand(id, undefined, request.signal!.reason);
        request.signal.addEventListener("abort", pending.abort, { once: true });
      }
      this.commands.set(id, pending);
      this.cancelIdleClose();
      this.ensureConnected();
      const target = this.commandStream();
      if (target) this.sendCommand(target, pending);
    });
  }

  private readonly activityListeners = new Set<() => void>();

  /** This tab's activity, not cross-device account presence. No new subscription. */
  localPresence(connected: boolean): PresenceStatus {
    if (!connected) return "offline";
    return Date.now() - lastActivityAt >= this.idleTimeoutMs ? "idle" : "online";
  }

  /** Milliseconds until this tab becomes idle, or undefined when offline or already idle. */
  localIdleDelay(connected: boolean): number | undefined {
    if (!connected) return undefined;
    const remaining = this.idleTimeoutMs - (Date.now() - lastActivityAt);
    return remaining > 0 ? remaining : undefined;
  }

  /** Notifies when user activity wakes the tab out of idle. */
  onActivity(listener: () => void) {
    this.activityListeners.add(listener);
    return () => {
      this.activityListeners.delete(listener);
    };
  }

  reportActivity() {
    const now = Date.now();
    const wasIdle = now - lastActivityAt >= this.idleTimeoutMs;
    lastActivityAt = now;
    if (wasIdle) {
      for (const listener of this.activityListeners) listener();
      clearTimeout(this.activityTimer);
      this.activityTimer = undefined;
      if (this.active?.hello) this.sendActivity(this.active);
      return;
    }
    if (this.activityTimer) return;
    // Promptly report first interaction after connect or after a quiet stretch,
    // then let the 10 s heartbeat carry activityAgeMs while continuously active
    // instead of sending a WebSocket frame every second of mouse movement.
    const elapsed = this.lastActivitySentAt > 0 ? now - this.lastActivitySentAt : ACTIVITY_REPEAT_MS;
    const delay =
      elapsed >= ACTIVITY_REPEAT_MS
        ? ACTIVITY_THROTTLE_MS
        : Math.max(ACTIVITY_THROTTLE_MS, ACTIVITY_REPEAT_MS - elapsed);
    this.activityTimer = setTimeout(() => {
      this.activityTimer = undefined;
      if (this.active?.hello) this.sendActivity(this.active);
    }, delay);
  }

  destroy() {
    clearTimeout(this.reconnectTimer);
    clearTimeout(this.idleTimer);
    clearTimeout(this.activityTimer);
    this.reconnectTimer = undefined;
    this.idleTimer = undefined;
    this.activityTimer = undefined;
    for (const subscription of this.subscriptions.values()) {
      clearTimeout(subscription.retryTimer);
      if (!subscription.readySettled) subscription.reject(new DOMException("Gateway closed.", "AbortError"));
    }
    this.subscriptions.clear();
    this.sharedFeeds.clear();
    // oxlint-disable-next-line unicorn/no-useless-spread -- Cleanup mutates the commands map; keep the original key set.
    for (const id of [...this.commands.keys()])
      this.finishCommand(id, undefined, new DOMException("Gateway closed.", "AbortError"));
    clearTimeout(this.idleTimer);
    this.idleTimer = undefined;
    this.close(this.active, "gateway closed");
    this.close(this.candidate, "gateway closed");
    this.active = undefined;
    this.candidate = undefined;
    if (typeof window !== "undefined" && typeof window.removeEventListener === "function") {
      window.removeEventListener("online", this.online);
      window.removeEventListener("pointerdown", this.activity);
      window.removeEventListener("pointermove", this.activity);
      window.removeEventListener("keydown", this.activity);
      window.removeEventListener("touchstart", this.activity);
      window.removeEventListener("input", this.activity);
    }
    if (typeof document !== "undefined" && typeof document.removeEventListener === "function") {
      document.removeEventListener("visibilitychange", this.visible);
    }
  }

  private activity = () => this.reportActivity();

  private unsubscribe(id: string) {
    const subscription = this.subscriptions.get(id);
    if (!subscription) return;
    this.subscriptions.delete(id);
    clearTimeout(subscription.retryTimer);
    if (!subscription.readySettled) subscription.reject(new DOMException("Subscription cancelled.", "AbortError"));
    this.forget(id);
    this.scheduleIdleClose();
  }

  /** Unsubscribes on both sockets and drops their per-ID state, which would
   * otherwise grow with every channel switch for the socket's lifetime. */
  private forget(id: string) {
    for (const stream of [this.active, this.candidate]) {
      if (!stream) continue;
      if (stream.hello) this.send(stream, { type: "unsubscribe", id });
      stream.subscriptions.delete(id);
    }
  }

  private ensureConnected() {
    if (typeof window === "undefined" || this.active || this.reconnectTimer) return;
    this.open(false);
  }

  private open(replacement: boolean) {
    if (replacement ? this.candidate : this.active) return;
    let socket: SocketLike;
    try {
      socket = this.socketFactory(socketUrl());
    } catch {
      this.scheduleReconnect(replacement);
      return;
    }
    const stream: Stream = {
      socket,
      hello: false,
      draining: false,
      serverOffsetMs: 0,
      closed: false,
      subscriptions: new Map(),
    };
    if (replacement) this.candidate = stream;
    else this.active = stream;
    stream.openTimer = setTimeout(() => this.failed(stream), OPEN_TIMEOUT_MS);
    socket.addEventListener("message", (event) => {
      if (stream.closed) return;
      try {
        this.receive(stream, frameData((event as MessageEvent).data));
      } catch {
        this.failed(stream);
      }
    });
    socket.addEventListener("close", () => this.failed(stream));
    socket.addEventListener("error", () => undefined);
  }

  private receive(stream: Stream, frame: Record<string, unknown>) {
    if (frame.type === "hello") {
      if (
        stream.hello ||
        typeof frame.idleTimeoutSeconds !== "number" ||
        typeof frame.serverTime !== "number" ||
        !Number.isFinite(frame.serverTime)
      ) {
        throw new Error("Invalid gateway hello.");
      }
      stream.hello = true;
      this.lastActivitySentAt = 0;
      this.idleTimeoutMs = frame.idleTimeoutSeconds * 1_000;
      stream.serverOffsetMs = frame.serverTime - Date.now();
      clearTimeout(stream.openTimer);
      this.armWatchdog(stream);
      stream.heartbeatTimer = setInterval(() => this.sendHeartbeat(stream), HEARTBEAT_INTERVAL_MS);
      this.sendHeartbeat(stream);
      for (const subscription of this.subscriptions.values()) this.sendSubscription(stream, subscription);
      this.maybePromote(stream);
      if (stream === this.active || (stream === this.candidate && this.active?.draining)) {
        this.sendPendingCommands(stream);
      }
      return;
    }
    if (!stream.hello) throw new Error("Gateway frame received before hello.");
    if (frame.type === "heartbeat") {
      this.armWatchdog(stream);
      // A server heartbeat proves the connection stayed up, so later drops
      // start backoff again instead of waiting the maximum for the page's life.
      if (stream === this.active) this.reconnects = 0;
      return;
    }
    if (frame.type === "migrating") {
      stream.draining = true;
      if (stream === this.active && !this.candidate) this.open(true);
      else if (stream === this.candidate) this.failed(stream);
      return;
    }
    if (frame.type === "subscribed" && typeof frame.id === "string") {
      const subscription = this.subscriptions.get(frame.id);
      if (!subscription) return;
      const state = stream.subscriptions.get(frame.id);
      if (!state || state.subscribed) return;
      state.subscribed = true;
      clearTimeout(subscription.retryTimer);
      subscription.retryTimer = undefined;
      subscription.retries = 0;
      if (stream === this.active) {
        subscription.callbacks.status?.(true);
        if (!subscription.readySettled) {
          subscription.readySettled = true;
          subscription.resolve();
        }
      }
      this.maybePromote(stream);
      return;
    }
    if (frame.type === "event" && typeof frame.id === "string" && "event" in frame) {
      this.receiveEvent(stream, frame.id, frame.event);
      return;
    }
    if (
      frame.type === "error" &&
      typeof frame.id === "string" &&
      typeof frame.status === "number" &&
      typeof frame.error === "string"
    ) {
      const error = new GatewayError(frame.status, frame.error);
      const subscription = this.subscriptions.get(frame.id);
      if (!subscription) return;
      if (stream === this.candidate) {
        if (OPTIONAL_KINDS.has(subscription.request.kind) && frame.status !== 503) {
          // The replacement doesn't offer it: carry on without it rather than refusing the replacement.
          this.terminateSubscription(subscription, error);
          this.maybePromote(stream);
        } else this.failed(stream);
        return;
      }
      if (stream !== this.active) return;
      subscription.callbacks.status?.(false);
      if (
        (frame.status === 502 || frame.status === 503 || frame.status === 504) &&
        subscription.retries < MAX_SUBSCRIPTION_RETRIES
      ) {
        this.retrySubscription(subscription);
        return;
      }
      this.terminateSubscription(subscription, error);
      return;
    }
    if (frame.type === "result" && typeof frame.id === "string" && typeof frame.status === "number") {
      const pending = this.commands.get(frame.id);
      if (!pending) return;
      if (frame.status >= 200 && frame.status < 300) this.finishCommand(frame.id, frame.body);
      else {
        const detail = errorBody(frame.body, "Request failed. Try again.");
        const isPending = frame.status === 409 && detail.code === "command_pending";
        const isGatewayDraining = frame.status === 503 && detail.code === "gateway_draining";
        const isApiDraining = frame.status === 503 && detail.code === "api_draining" && pending.retries < 3;
        if (pending.frame.method !== "typing" && (isPending || isGatewayDraining || isApiDraining)) {
          pending.sentOn = undefined;
          if (isGatewayDraining) {
            stream.draining = true;
            if (stream === this.candidate) this.failed(stream);
            else if (!this.candidate) this.open(true);
          }
          this.retryCommand(frame.id, isPending ? 100 : 250);
        } else {
          this.finishCommand(frame.id, undefined, new GatewayError(frame.status, detail.message, detail.code));
        }
      }
      return;
    }
    // Ignore unrecognized forward-compatible frame types added by a newer
    // gateway during a rolling deploy rather than killing an active call's socket.
    if (typeof frame.type === "string") return;
    throw new Error("Invalid gateway frame.");
  }

  private receiveEvent(stream: Stream, id: string, event: unknown) {
    const subscription = this.subscriptions.get(id);
    const state = stream.subscriptions.get(id);
    if (!subscription || !state) return;
    if (!event || typeof event !== "object") throw new Error("Invalid gateway event.");
    const value = event as Record<string, unknown>;
    if (subscription.request.kind === "chat") {
      // A failed replacement must not reset the healthy authoritative chat.
      if (stream === this.candidate && value.type === "resync_required") {
        this.failed(stream);
        return;
      }
      if (
        value.type === "message.created" ||
        value.type === "message.reactions" ||
        value.type === "message.attachments" ||
        value.type === "message.pin" ||
        value.type === "message.forward" ||
        value.type === "message.edited" ||
        value.type === "message.call"
      ) {
        if (typeof value.seq !== "string") throw new Error("Invalid chat event.");
        const next = sequence(value.seq);
        if (state.position !== undefined && next > state.position + 1n) {
          // Resync only this chat subscription instead of tearing down the
          // shared socket (which also carries active voice calls).
          if (stream === this.candidate) {
            this.failed(stream);
            return;
          }
          state.position = undefined;
          subscription.callbacks.event({ type: "resync_required", channelId: subscription.request.channelId });
          return;
        }
        if (state.position === undefined || next > state.position) state.position = next;
      } else if (value.type === "ready") {
        if (typeof value.cursor !== "string") throw new Error("Invalid chat checkpoint.");
        const checkpoint = sequence(value.cursor);
        if (state.position !== undefined && checkpoint !== state.position) throw new Error("Invalid chat checkpoint.");
        state.position = checkpoint;
      }
    } else if (subscription.request.kind === "notifications") {
      // The inbox changed without an alert: refetch, no position to track.
      if (value.type === "inbox.changed") {
        if (stream !== this.candidate) subscription.callbacks.event(event);
        this.maybePromote(stream);
        return;
      }
      if (value.type !== "ready" && value.type !== "notification.created") return;
      const raw = value.type === "ready" ? value.cursor : value.seq;
      if (typeof raw !== "string") throw new Error("Invalid notification event.");
      const next = sequence(raw);
      state.position = next > (state.position ?? -1n) ? next : state.position;
      if (value.type === "ready") state.notificationReady = true;
      if (
        value.type === "notification.created" &&
        subscription.position !== undefined &&
        next <= subscription.position
      ) {
        this.maybePromote(stream);
        return;
      }
      subscription.position = next > (subscription.position ?? -1n) ? next : subscription.position;
    } else if (subscription.request.kind === "presence" && stream === this.candidate) {
      state.pendingEvent = event;
      this.maybePromote(stream);
      return;
    } else if (value.type === "snapshot" && typeof value.revision === "number") {
      if (!Number.isSafeInteger(value.revision) || value.revision < 0) throw new Error("Invalid snapshot revision.");
      state.snapshotRevision = value.revision;
      if (subscription.revision !== undefined && value.revision <= subscription.revision) {
        this.maybePromote(stream);
        return;
      }
      subscription.revision = value.revision;
    }
    subscription.callbacks.event(event);
    this.maybePromote(stream);
  }

  private sendSubscription(stream: Stream, subscription: LogicalSubscription) {
    const after =
      subscription.request.kind === "chat"
        ? (subscription.callbacks.cursor?.() ?? subscription.request.after)
        : subscription.request.kind === "notifications" && subscription.position !== undefined
          ? subscription.position.toString()
          : subscription.request.after;
    const position = after === undefined ? undefined : sequence(after);
    stream.subscriptions.set(subscription.id, { subscribed: false, position });
    this.send(stream, {
      type: "subscribe",
      id: subscription.id,
      ...subscription.request,
      // Every listener of the shared account feed handles `inbox.changed`.
      ...(subscription.request.kind === "notifications" ? { inbox: true } : {}),
      ...(after === undefined ? {} : { after }),
    });
  }

  private retrySubscription(subscription: LogicalSubscription) {
    if (subscription.retryTimer) return;
    const delay = Math.round(Math.min(250 * 2 ** subscription.retries++, 4_000) * (0.75 + this.random() * 0.5));
    subscription.retryTimer = setTimeout(() => {
      subscription.retryTimer = undefined;
      if (!this.subscriptions.has(subscription.id)) return;
      if (this.active?.hello) this.sendSubscription(this.active, subscription);
    }, delay);
  }

  private terminateSubscription(subscription: LogicalSubscription, error: GatewayError) {
    if (!this.subscriptions.delete(subscription.id)) return;
    clearTimeout(subscription.retryTimer);
    subscription.retryTimer = undefined;
    this.forget(subscription.id);
    subscription.callbacks.error?.(error);
    if (!subscription.readySettled) {
      subscription.readySettled = true;
      subscription.reject(error);
    }
    this.scheduleIdleClose();
  }

  private sendHeartbeat(stream: Stream) {
    this.send(stream, { type: "heartbeat", activityAgeMs: Math.max(0, Date.now() - lastActivityAt) });
  }

  private sendActivity(stream: Stream) {
    this.lastActivitySentAt = Date.now();
    this.send(stream, { type: "activity", activityAgeMs: Math.max(0, this.lastActivitySentAt - lastActivityAt) });
  }

  private send(stream: Stream, value: unknown) {
    if (stream.closed) return;
    const open = typeof WebSocket !== "undefined" ? WebSocket.OPEN : 1;
    if (stream.socket.readyState !== undefined && stream.socket.readyState !== open) return;
    try {
      stream.socket.send(JSON.stringify(value));
    } catch {
      this.failed(stream);
    }
  }

  private armWatchdog(stream: Stream) {
    clearTimeout(stream.watchdog);
    stream.watchdog = setTimeout(() => this.failed(stream), HEARTBEAT_TIMEOUT_MS);
  }

  private maybePromote(stream: Stream) {
    if (stream !== this.candidate || !stream.hello) return;
    for (const subscription of this.subscriptions.values()) {
      const candidateState = stream.subscriptions.get(subscription.id);
      if (!candidateState?.subscribed) return;
      if (subscription.request.kind === "chat") {
        const activePosition = this.active?.subscriptions.get(subscription.id)?.position;
        const applied = sequence(subscription.callbacks.cursor?.() ?? subscription.request.after ?? "0");
        if (
          (candidateState.position ?? -1n) < applied ||
          (activePosition !== undefined && (candidateState.position ?? -1n) < activePosition)
        )
          return;
      } else if (subscription.request.kind === "notifications") {
        if (
          !candidateState.notificationReady ||
          candidateState.position === undefined ||
          candidateState.position < (subscription.position ?? 0n)
        )
          return;
      } else if (subscription.request.kind === "media") {
        if (
          candidateState.snapshotRevision === undefined ||
          (subscription.revision !== undefined && candidateState.snapshotRevision < subscription.revision)
        )
          return;
      } else if (subscription.request.kind === "presence" && candidateState.pendingEvent === undefined) {
        // Presence starts with a snapshot; profiles have none, so being subscribed is enough.
        return;
      }
    }
    for (const subscription of this.subscriptions.values()) {
      if (subscription.request.kind !== "presence") continue;
      const state = stream.subscriptions.get(subscription.id)!;
      subscription.callbacks.event(state.pendingEvent);
    }
    const previous = this.active;
    this.active = stream;
    this.candidate = undefined;
    this.reconnects = 0;
    for (const subscription of this.subscriptions.values()) {
      subscription.callbacks.status?.(true);
      if (!subscription.readySettled) {
        subscription.readySettled = true;
        subscription.resolve();
      }
    }
    this.sendPendingCommands(stream);
    this.close(previous, "gateway migrated");
  }

  private failed(stream: Stream) {
    if (stream.closed) return;
    const active = stream === this.active;
    const candidate = stream === this.candidate;
    this.close(stream, "gateway disconnected");
    if (candidate) {
      this.candidate = undefined;
      if (this.active && !this.active.closed) {
        if (this.active.hello && !this.active.draining) {
          for (const id of this.commands.keys()) this.retryCommand(id, 250);
        }
        this.scheduleReconnect(true);
      } else this.scheduleReconnect(false);
      return;
    }
    if (!active) return;
    this.active = undefined;
    for (const subscription of this.subscriptions.values()) subscription.callbacks.status?.(false);
    if (this.candidate) {
      this.maybePromote(this.candidate);
      if (this.active) return;
    }
    this.scheduleReconnect(false);
  }

  private scheduleReconnect(replacement: boolean) {
    if (this.reconnectTimer || (!this.subscriptions.size && !this.commands.size)) return;
    // Offline, retries can't succeed: back off to half a minute, and let the
    // network coming back (`online`) reconnect at once.
    const offline = typeof navigator !== "undefined" && navigator.onLine === false;
    const delay = Math.round(
      Math.min(250 * 2 ** Math.min(this.reconnects++, 7), offline ? 30_000 : 5_000) * (0.75 + this.random() * 0.5),
    );
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = undefined;
      this.open(replacement && !!this.active);
    }, delay);
  }

  private readonly online = () => {
    if (!this.reconnectTimer) return;
    clearTimeout(this.reconnectTimer);
    this.reconnectTimer = undefined;
    this.reconnects = 0;
    this.scheduleReconnect(false);
  };

  private readonly visible = () => {
    if (typeof document === "undefined" || document.visibilityState !== "visible") return;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = undefined;
      this.reconnects = 0;
      this.open(!!this.active);
      return;
    }
    // Probe a potentially half-open socket right after sleep or mobile backgrounding
    // instead of waiting up to 30 seconds for the normal heartbeat watchdog.
    if (this.active?.hello && this.active.socket.readyState === WebSocket.OPEN) {
      const stream = this.active;
      this.send(stream, { type: "heartbeat" });
      clearTimeout(stream.watchdog);
      stream.watchdog = setTimeout(() => {
        if (stream === this.active) this.failed(stream);
      }, 4_000);
    }
  };

  private finishCommand(id: string, value?: unknown, error?: unknown) {
    const pending = this.commands.get(id);
    if (!pending) return;
    this.commands.delete(id);
    clearTimeout(pending.timer);
    clearTimeout(pending.retryTimer);
    if (pending.abort) pending.signal?.removeEventListener("abort", pending.abort);
    if (error !== undefined) pending.reject(error);
    else pending.resolve(value);
    this.scheduleIdleClose();
  }

  private commandStream(): Stream | undefined {
    if (this.candidate?.hello && !this.candidate.draining) return this.candidate;
    if (this.active?.hello && !this.active.draining) return this.active;
    return undefined;
  }

  private retryCommand(id: string, baseDelay: number) {
    const pending = this.commands.get(id);
    if (!pending || pending.retryTimer) return;
    const delay = Math.min(baseDelay * 2 ** Math.min(pending.retries++, 3), 1_000);
    if (Date.now() + delay >= pending.deadline) return;
    pending.retryTimer = setTimeout(() => {
      pending.retryTimer = undefined;
      const target = this.commandStream();
      if (target && Date.now() < pending.deadline) this.sendCommand(target, pending);
    }, delay);
  }

  private sendPendingCommands(stream: Stream) {
    const now = Date.now();
    for (const [id, command] of this.commands) {
      if (command.frame.method === "typing") {
        this.finishCommand(id, undefined, new GatewayError(503, "Typing update discarded during reconnect."));
      } else if (now < command.deadline && command.sentOn !== stream) {
        clearTimeout(command.retryTimer);
        command.retryTimer = undefined;
        this.sendCommand(stream, command);
      }
    }
  }

  private sendCommand(stream: Stream, command: PendingCommand) {
    command.sentOn = stream;
    command.frame.issuedAt ??= Math.round(Date.now() + stream.serverOffsetMs);
    this.send(stream, command.frame);
  }

  /** Forget the handle too: a cleared but remembered timer would block every later idle close. */
  private cancelIdleClose() {
    clearTimeout(this.idleTimer);
    this.idleTimer = undefined;
  }

  private scheduleIdleClose() {
    if (this.subscriptions.size || this.commands.size || this.idleTimer) return;
    this.idleTimer = setTimeout(() => {
      this.idleTimer = undefined;
      if (this.subscriptions.size || this.commands.size) return;
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = undefined;
      this.close(this.active, "gateway idle");
      this.close(this.candidate, "gateway idle");
      this.active = undefined;
      this.candidate = undefined;
    }, IDLE_CLOSE_MS);
  }

  private close(stream: Stream | undefined, reason: string) {
    if (!stream || stream.closed) return;
    stream.closed = true;
    clearTimeout(stream.openTimer);
    clearTimeout(stream.watchdog);
    clearInterval(stream.heartbeatTimer);
    stream.socket.close(1000, reason);
  }
}

export function appGateway() {
  if (typeof window === "undefined") throw new Error("The application gateway is only available in the browser.");
  return (singleton ??= new AppGateway());
}

export function reportActivity() {
  if (singleton) singleton.reportActivity();
  else lastActivityAt = Date.now();
}

export function watchPresence(
  spaceId: string,
  userIds: string[] | "all",
  onMembers: (members: PresenceMember[]) => void,
  onLive?: (online: boolean) => void,
  onError?: (error: GatewayError) => void,
) {
  if (userIds !== "all" && userIds.length > 100) throw new Error("Presence subscriptions support at most 100 users.");
  const subscription = appGateway().subscribe(
    { kind: "presence", spaceId, ...(userIds === "all" ? { allMembers: true } : { userIds: [...userIds] }) },
    {
      status: onLive,
      error: onError,
      event: (value) => {
        if (!value || typeof value !== "object") throw new Error("Invalid presence snapshot.");
        const event = value as { type?: unknown; members?: unknown };
        if (event.type !== "snapshot" || !Array.isArray(event.members)) throw new Error("Invalid presence snapshot.");
        const members = event.members.flatMap((member): PresenceMember[] => {
          if (!member || typeof member !== "object") return [];
          const item = member as { userId?: unknown; status?: unknown; doNotDisturb?: unknown };
          if (typeof item.userId !== "string") return [];
          if (item.status !== "online" && item.status !== "idle" && item.status !== "offline") return [];
          const status = item.doNotDisturb === true && item.status !== "offline" ? "dnd" : item.status;
          return [{ userId: item.userId, status }];
        });
        if (members.length !== event.members.length) throw new Error("Invalid presence snapshot.");
        onMembers(members);
      },
    },
  );
  void subscription.ready.catch(() => undefined);
  return () => subscription.unsubscribe();
}

/** Replaces the shared gateway: tests, and the homepage demo's in-browser server. */
export function setAppGateway(value: AppGateway | undefined) {
  singleton = value;
}
