/**
 * The homepage demo's backend: an in-memory stand-in for the Caper API and
 * gateway that runs inside the demo page. It answers the real web app's
 * requests with the same shapes (typed against the app's own client types),
 * so the demo is always the current app. Nothing leaves the browser.
 */
import type { Account } from "../account/client";
import type { ChatAuthor, ChatMessage, ChatReaction, ChatSession, GeneralChatHistory } from "../chat/types";
import type { Participant } from "../media/types";
import type {
  Channel,
  DirectConversation,
  InboxItem,
  Member,
  NotificationSettings,
  Person,
  Space,
  SpaceDetail,
  SpaceLimits,
  UnreadSpace,
} from "../spaces/client";
import type { SearchHit, SearchResponse } from "../spaces/search";
import { pickShow, shows, type DemoPerson, type ShowScenario, type Step } from "./scenario";

type Json = Record<string, unknown> | unknown[];
type Listener = (event: object) => void;

const MINUTE = 60_000;
/** Messages each demo channel keeps; older ones fall away as the script loops. */
const MAX_DEMO_MESSAGES = 200;

interface ChannelLog {
  seq: bigint;
  messages: Map<string, ChatMessage>;
  /** Sequenced events, replayed to a subscription that resumes after a cursor. */
  events: { seq: bigint; event: object }[];
}

interface ShowRuntime {
  readonly show: ShowScenario;
  readonly mainChannelId: string;
  readonly refs: Map<string, string>;
  voice: number[];
  online: Set<number>;
  voiceRevision: number;
  voiceStartedAt: number;
  loop: number;
  phase: number;
  nextStep: number;
  readonly typing: Map<number, ReturnType<typeof setTimeout>>;
}

const limits: SpaceLimits = { ownedSpaces: 20, totalSpaces: 100, channelsPerSpace: 100 };

function authorOf(person: DemoPerson): ChatAuthor {
  return { id: person.id, name: person.displayName, avatarId: person.avatarId, isGuest: false };
}

function memberOf(person: DemoPerson, owner: boolean): Member {
  return { ...person, owner };
}

function personOf(person: DemoPerson): Person {
  return { ...person };
}

function json(body: Json | object, status = 200) {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
}

const demoOnly = () => json({ error: "This is a demo. Sign in to use Caper for real." }, 403);

export class DemoServer {
  readonly activeShow: ShowScenario;
  private readonly runtimes: ShowRuntime[];
  private readonly activeRuntime: ShowRuntime;
  private readonly spaceToRuntime = new Map<string, ShowRuntime>();
  private readonly channelToRuntime = new Map<string, ShowRuntime>();
  private readonly logs = new Map<string, ChannelLog>();
  private readonly listeners = new Map<string, Set<Listener>>();
  private readonly origin: string;
  private ids = 0;
  private typingRevision = 0;
  private timer?: ReturnType<typeof setInterval>;
  private lastTick = 0;
  private started = false;
  private paused = false;

  constructor(origin: string, showSlug?: string) {
    this.origin = origin;
    this.activeShow = pickShow(showSlug);
    const ordered = [this.activeShow, ...shows.filter((show) => show !== this.activeShow)];
    const now = Date.now();

    this.runtimes = ordered.map((show) => {
      const runtime: ShowRuntime = {
        show,
        mainChannelId: show.channels[0]!.id,
        refs: new Map(),
        voice: [...show.initialVoice],
        online: new Set(show.initialOnline),
        voiceRevision: 0,
        voiceStartedAt: now - 23 * MINUTE,
        loop: 0,
        phase: 0,
        nextStep: 0,
        typing: new Map(),
      };
      this.spaceToRuntime.set(show.space.id, runtime);
      for (const channel of show.channels) {
        this.channelToRuntime.set(channel.id, runtime);
        this.logs.set(channel.id, { seq: 0n, messages: new Map(), events: [] });
      }
      return runtime;
    });
    this.activeRuntime = this.runtimes[0]!;

    for (const runtime of this.runtimes) {
      const { show } = runtime;
      for (const post of show.seed) {
        const channel = show.channels[post.channel]!;
        const message = this.append(channel.id, {
          author: authorOf(show.people[post.person]!),
          text: post.text,
          createdAt: new Date(now - post.minutesAgo * MINUTE).toISOString(),
        });
        if (post.ref) runtime.refs.set(post.ref, message.id);
        for (const [emoji, by] of post.reactions ?? []) {
          for (const index of by) this.react(runtime, message.id, index, emoji);
        }
        if (post.pinnedBy !== undefined) this.pin(runtime, message.id, post.pinnedBy);
        for (const reply of post.replies ?? []) this.reply(runtime, message.id, reply.person, reply.text);
      }
    }
  }

  // ---- Scenario clock ---------------------------------------------------

  start() {
    if (this.started) return;
    this.started = true;
    document.addEventListener("visibilitychange", () => this.syncClock());
    this.syncClock();
  }

  /** The homepage pauses the demo while it is off screen, as the old one did. */
  setPaused(paused: boolean) {
    this.paused = paused;
    this.syncClock();
  }

  /** The clock runs only while the demo is shown, so a paused or hidden one never wakes. */
  private syncClock() {
    const running = this.started && !this.paused && !document.hidden;
    if (running && !this.timer) {
      this.lastTick = performance.now();
      this.timer = setInterval(() => this.tick(), 100);
    } else if (!running && this.timer) {
      clearInterval(this.timer);
      this.timer = undefined;
    }
  }

  private tick() {
    const now = performance.now();
    const dt = Math.min((now - this.lastTick) / 1000, 0.5);
    this.lastTick = now;
    for (const runtime of this.runtimes) {
      const subscribed = (this.listeners.get(`chat:${runtime.mainChannelId}`)?.size ?? 0) > 0;
      if (!subscribed) continue;
      this.advance(runtime, dt);
    }
  }

  private advance(runtime: ShowRuntime, dt: number) {
    const { show } = runtime;
    runtime.phase += dt;
    while (true) {
      const step = show.steps[runtime.nextStep];
      const typingAt = step && "post" in step ? step.at - this.typingLead(step) : undefined;
      if (step && typingAt !== undefined && typingAt <= runtime.phase) this.startTyping(runtime, step);
      if (!step || step.at > runtime.phase) break;
      this.run(runtime, step);
      runtime.nextStep++;
    }
    if (runtime.phase >= show.loopSeconds) {
      runtime.phase -= show.loopSeconds;
      runtime.nextStep = 0;
      runtime.loop++;
      // Each loop posts its script again; keep only recent history so a page left open stays small.
      for (const channel of show.channels) {
        const { messages } = this.log(channel.id);
        for (const id of messages.keys()) {
          if (messages.size <= MAX_DEMO_MESSAGES) break;
          messages.delete(id);
        }
      }
    }
  }

  private typingLead(step: Step) {
    if (!("post" in step)) return 0;
    return Math.min(2.2, 0.8 + step.post.text.length / 45);
  }

  private startTyping(runtime: ShowRuntime, step: Step) {
    if (!("post" in step)) return;
    const who = step.post.person;
    if (runtime.typing.has(who) || runtime.voice.includes(who)) return;
    this.sendTyping(runtime, who, true);
    runtime.typing.set(
      who,
      setTimeout(() => runtime.typing.delete(who), 6_000),
    );
  }

  private sendTyping(runtime: ShowRuntime, index: number, typing: boolean) {
    this.emit(`chat:${runtime.mainChannelId}`, {
      type: "typing.updated",
      channelId: runtime.mainChannelId,
      author: authorOf(runtime.show.people[index]!),
      typing,
      revision: String(++this.typingRevision),
    });
  }

  private run(runtime: ShowRuntime, step: Step) {
    const { show, mainChannelId } = runtime;
    if ("post" in step) {
      const { person: who, text, ref, forward } = step.post;
      if (runtime.typing.has(who)) {
        clearTimeout(runtime.typing.get(who));
        runtime.typing.delete(who);
        this.sendTyping(runtime, who, false);
      }
      const original = forward ? this.messageByRef(runtime, forward) : undefined;
      const message = this.append(mainChannelId, {
        author: authorOf(show.people[who]!),
        text,
        forward: original,
      });
      if (ref) runtime.refs.set(ref, message.id);
    } else if ("react" in step) {
      const id = runtime.refs.get(step.react.ref);
      if (id) this.react(runtime, id, step.react.person, step.react.emoji);
    } else if ("reply" in step) {
      const id = runtime.refs.get(step.reply.ref);
      if (id) this.reply(runtime, id, step.reply.person, step.reply.text);
    } else if ("edit" in step) {
      const id = runtime.refs.get(step.edit.ref);
      if (id && runtime.loop === 0) this.edit(id, step.edit.text);
    } else if ("voice" in step) {
      const { person: who, joined } = step.voice;
      runtime.voice = joined
        ? [...runtime.voice.filter((index) => index !== who), who]
        : runtime.voice.filter((index) => index !== who);
      if (joined) runtime.online.add(who);
      runtime.voiceRevision++;
      this.emit(`media:${mainChannelId}`, this.mediaSnapshot(runtime));
      this.emit(`presence:${show.space.id}`, this.presenceSnapshot(runtime));
    } else if ("presence" in step) {
      if (step.presence.online) runtime.online.add(step.presence.person);
      else runtime.online.delete(step.presence.person);
      this.emit(`presence:${show.space.id}`, this.presenceSnapshot(runtime));
    }
  }

  // ---- Chat store -------------------------------------------------------

  private messageByRef(runtime: ShowRuntime, ref: string) {
    const id = runtime.refs.get(ref);
    if (!id) return undefined;
    for (const channel of runtime.show.channels) {
      const message = this.logs.get(channel.id)?.messages.get(id);
      if (message) return message;
    }
  }

  private nextId() {
    // Message IDs are 15 alphanumeric characters, as the API issues them.
    return `demomsg${(++this.ids).toString(36).padStart(8, "0")}`;
  }

  private log(channelId: string) {
    return this.logs.get(channelId)!;
  }

  private sequenced(channelId: string, build: (seq: string) => object) {
    const log = this.log(channelId);
    log.seq++;
    const event = build(log.seq.toString());
    log.events.push({ seq: log.seq, event });
    if (log.events.length > 400) log.events.splice(0, log.events.length - 400);
    this.emit(`chat:${channelId}`, event);
  }

  private append(
    channelId: string,
    input: {
      author: ChatAuthor;
      text: string;
      createdAt?: string;
      forward?: ChatMessage;
      threadRootId?: string;
    },
  ) {
    const log = this.log(channelId);
    const id = this.nextId();
    const seq = (log.seq + 1n).toString();
    const message: ChatMessage = {
      id,
      channelId,
      seq,
      author: input.author,
      content: {
        version: 1,
        type: "text",
        text: input.text,
      },
      createdAt: input.createdAt ?? new Date().toISOString(),
      clientMessageId: crypto.randomUUID(),
      ...(input.forward ? { forward: { message: input.forward, seq }, forwardSeq: seq } : {}),
      ...(input.threadRootId ? { threadRootId: input.threadRootId } : {}),
    };
    log.messages.set(id, message);
    this.sequenced(channelId, () => ({ type: "message.created", channelId, seq, message }));
    return message;
  }

  private find(id: string) {
    for (const [channelId, log] of this.logs) {
      const message = log.messages.get(id);
      if (message) return { channelId, log, message };
    }
  }

  private react(runtime: ShowRuntime, id: string, index: number, emoji: string, active = true) {
    const found = this.find(id);
    if (!found) return;
    const who = runtime.show.people[index]!.id;
    const reactions: ChatReaction[] = (found.message.reactions ?? [])
      .map((item) => ({ ...item, authorIds: item.authorIds.filter((author) => author !== who) }))
      .filter((item) => item.authorIds.length || item.emoji === emoji);
    const existing = reactions.find((item) => item.emoji === emoji);
    if (active) {
      if (existing) existing.authorIds.push(who);
      else reactions.push({ emoji, authorIds: [who] });
    }
    let event: object | undefined;
    this.sequenced(found.channelId, (seq) => {
      found.log.messages.set(id, {
        ...found.message,
        reactions: reactions.filter((item) => item.authorIds.length),
        reactionSeq: seq,
      });
      return (event = {
        type: "message.reactions",
        schemaVersion: 1,
        channelId: found.channelId,
        seq,
        messageId: id,
        reactions: reactions.filter((item) => item.authorIds.length),
      });
    });
    return event;
  }

  private pin(runtime: ShowRuntime, id: string, index: number) {
    const found = this.find(id);
    if (!found) return;
    this.sequenced(found.channelId, (seq) => {
      const message = {
        ...found.message,
        pin: { author: authorOf(runtime.show.people[index]!), createdAt: new Date().toISOString() },
        pinSeq: seq,
      };
      found.log.messages.set(id, message);
      return { type: "message.pin", schemaVersion: 1, channelId: found.channelId, seq, message };
    });
  }

  private edit(id: string, text: string) {
    const found = this.find(id);
    if (!found) return;
    this.sequenced(found.channelId, (seq) => {
      const message: ChatMessage = {
        ...found.message,
        content: { ...found.message.content, text },
        revision: (found.message.revision ?? 1) + 1,
        editedAt: new Date().toISOString(),
        editSeq: seq,
      };
      found.log.messages.set(id, message);
      return { type: "message.edited", schemaVersion: 1, channelId: found.channelId, seq, message };
    });
  }

  private reply(runtime: ShowRuntime, rootId: string, index: number, text: string) {
    const found = this.find(rootId);
    if (!found) return;
    const replies = [...found.log.messages.values()].filter((message) => message.threadRootId === rootId);
    const person = authorOf(runtime.show.people[index]!);
    const participants = [
      ...new Map([...replies.map((reply) => reply.author), person].map((who) => [who.id, who])).values(),
    ];
    const reply = this.append(found.channelId, { author: person, text, threadRootId: rootId });
    const thread = { replyCount: replies.length + 1, participants, seq: reply.seq };
    // The root carries the summary in history; the reply carries it live.
    found.log.messages.set(rootId, { ...this.find(rootId)!.message, thread });
    const withThread = { ...reply, thread };
    found.log.messages.set(reply.id, withThread);
    (found.log.events.at(-1)!.event as { message: ChatMessage }).message = withThread;
  }

  private history(channelId: string, after?: string): GeneralChatHistory {
    const log = this.log(channelId);
    const runtime = this.channelToRuntime.get(channelId)!;
    const channel = runtime.show.channels.find((item) => item.id === channelId)!;
    const space = runtime.show.space;
    const main = [...log.messages.values()].filter(
      (message) => !message.threadRootId && (after === undefined || BigInt(message.seq) > BigInt(after)),
    );
    return {
      messages: main.slice(-100),
      cursor: log.seq.toString(),
      hasMore: false,
      hasNewer: false,
      pinnedMessages: main.filter((message) => message.pin),
      space: { id: space.id, name: space.name },
      channel: { id: channel.id, name: channel.name },
    };
  }

  private threadHistory(channelId: string, rootId: string) {
    const log = this.log(channelId);
    const root = log.messages.get(rootId);
    if (!root) return json({ error: "Message not found." }, 404);
    const messages = [...log.messages.values()].filter((message) => message.threadRootId === rootId);
    return json({ root, messages, cursor: log.seq.toString(), hasMore: false });
  }

  // ---- Voice and presence ------------------------------------------------

  private mediaSnapshot(runtime: ShowRuntime) {
    if (!runtime.voice.length) runtime.voiceStartedAt = Date.now();
    const participants: Omit<Participant, "tracks">[] = runtime.voice.map((index) => {
      const person = runtime.show.people[index]!;
      return {
        id: person.id,
        name: person.displayName,
        avatarId: person.avatarId,
        muted: false,
        deafened: false,
      };
    });
    return {
      type: "snapshot",
      revision: runtime.voiceRevision,
      participants,
      sessionStartedAt: participants.length ? runtime.voiceStartedAt : null,
    };
  }

  private presenceSnapshot(runtime: ShowRuntime) {
    return {
      type: "snapshot",
      members: runtime.show.people.map((item, index) => ({
        userId: item.id,
        status: runtime.online.has(index) ? "online" : "offline",
      })),
    };
  }

  // ---- Gateway ----------------------------------------------------------

  /** A gateway subscription: the first events it receives, then live ones. */
  subscribe(request: { kind: string; channelId?: string; spaceId?: string; after?: string }, listener: Listener) {
    const topic = `${request.kind}:${request.channelId ?? request.spaceId ?? ""}`;
    const initial: object[] = [];
    if (request.kind === "chat") {
      const log = request.channelId ? this.logs.get(request.channelId) : undefined;
      if (!log) return { error: { status: 404, error: "Channel not found." } };
      const after = request.after === undefined ? log.seq : BigInt(request.after);
      if (after < log.seq && (log.events[0]?.seq ?? 1n) > after + 1n) initial.push({ type: "resync_required" });
      else initial.push(...log.events.filter((item) => item.seq > after).map((item) => item.event));
      initial.push({ type: "ready", cursor: log.seq.toString() });
    } else if (request.kind === "media") {
      const runtime = request.channelId ? this.channelToRuntime.get(request.channelId) : undefined;
      initial.push(
        runtime && request.channelId === runtime.mainChannelId
          ? this.mediaSnapshot(runtime)
          : { type: "snapshot", revision: 0, participants: [] },
      );
    } else if (request.kind === "presence") {
      const runtime = (request.spaceId ? this.spaceToRuntime.get(request.spaceId) : undefined) ?? this.activeRuntime;
      initial.push(this.presenceSnapshot(runtime));
    } else if (request.kind === "notifications") {
      initial.push({ type: "ready", cursor: "0" });
    }
    let listeners = this.listeners.get(topic);
    if (!listeners) this.listeners.set(topic, (listeners = new Set()));
    listeners.add(listener);
    return { initial, unsubscribe: () => listeners.delete(listener) };
  }

  command(method: string): { status: number; body: object } {
    if (method === "typing") return { status: 200, body: {} };
    return { status: 403, body: { error: "This is a demo. Sign in to use Caper for real." } };
  }

  private emit(topic: string, event: object) {
    for (const listener of this.listeners.get(topic) ?? []) listener(event);
  }

  // ---- HTTP -------------------------------------------------------------

  private viewer(): DemoPerson {
    return this.activeRuntime.show.people[this.activeRuntime.show.viewerIndex]!;
  }

  private account(): Account {
    return { ...this.viewer(), quickReactions: ["😂", "❤️", "🔥"] };
  }

  private space(runtime: ShowRuntime): Space {
    const { show } = runtime;
    return {
      id: show.space.id,
      name: show.space.name,
      ownerId: show.people[show.viewerIndex]!.id,
      iconAsset: `demo-${show.slug}`,
      iconUrl: `${this.origin}${show.space.icon}`,
    };
  }

  private detail(spaceId: string): SpaceDetail | undefined {
    const runtime = this.spaceToRuntime.get(spaceId);
    if (!runtime) return;
    const { show } = runtime;
    const list: Channel[] = show.channels.map((channel) => ({
      ...channel,
      spaceId: show.space.id,
      private: false,
      joined: true,
    }));
    return {
      space: this.space(runtime),
      channels: list,
      members: show.people.map((person, index) => memberOf(person, index === show.viewerIndex)),
    };
  }

  private directList(): DirectConversation[] {
    const { show } = this.activeRuntime;
    return show.directs.map((item) => ({
      id: item.id,
      lastSeq: String(10 + (item.unread ?? 0)),
      readSeq: "10",
      unreadCount: item.unread ?? 0,
      status: "accepted",
      peer: { ...show.people[item.peer]! },
    }));
  }

  private unread(): { spaces: UnreadSpace[]; badgeCount: number } {
    const state = (id: string, unread: number, mentions = 0) => {
      const seq = this.log(id).seq;
      const count = BigInt(unread) > seq ? Number(seq) : unread;
      return {
        id,
        lastSeq: seq.toString(),
        readSeq: (seq - BigInt(count)).toString(),
        unreadCount: count,
        mentionCount: mentions,
      };
    };
    return {
      spaces: this.runtimes.map((runtime, index) => ({
        id: runtime.show.space.id,
        channels: runtime.show.channels.map((channel, channelIndex) => {
          if (index === 0) return state(channel.id, channelIndex === 0 ? 0 : 1);
          return state(channel.id, channelIndex === 0 ? 1 : 0, index === 1 && channelIndex === 0 ? 2 : 0);
        }),
      })),
      badgeCount: 3,
    };
  }

  private inbox(): { items: InboxItem[]; unreadCount: number; nextCursor: null } {
    const { show } = this.activeRuntime;
    const main = show.channels[0]!;
    return {
      items: show.inbox.map((entry) => {
        const actor = show.people[entry.person]!;
        return {
          id: entry.id,
          kind: entry.kind,
          actorId: actor.id,
          actorName: actor.displayName,
          avatarId: actor.avatarId,
          body: entry.body,
          createdAt: new Date(Date.now() - entry.minutesAgo * MINUTE).toISOString(),
          unread: true,
          spaceId: show.space.id,
          spaceName: show.space.name,
          channelId: main.id,
          channelName: main.name,
          conversationId: null,
          messageId: null,
          threadRootId: null,
          emoji: entry.emoji ?? null,
        };
      }),
      unreadCount: show.inbox.length,
      nextCursor: null,
    };
  }

  private notificationSettings(): NotificationSettings {
    return {
      level: "all",
      mobile: "whenInactive",
      voiceStarted: true,
      pausedUntil: null,
      presence: "online",
      overrides: [],
    };
  }

  private search(url: URL): SearchResponse {
    const q = (url.searchParams.get("q") ?? "").trim().toLowerCase();
    const scope = url.searchParams.get("scope") ?? "all";
    const spaceId = url.searchParams.get("spaceId");
    const limit = Math.min(25, Math.max(1, Number(url.searchParams.get("limit")) || 20));
    const terms = q.split(/\s+/).filter(Boolean);
    const hits: SearchHit[] = [];

    for (const runtime of this.runtimes) {
      if (scope === "space" && spaceId && runtime.show.space.id !== spaceId) continue;
      for (const channel of runtime.show.channels) {
        const log = this.logs.get(channel.id);
        if (!log) continue;
        for (const message of log.messages.values()) {
          const text = message.content.text ?? "";
          const haystack = `${text} ${message.author.name} ${channel.name} ${runtime.show.space.name}`.toLowerCase();
          if (terms.length > 0 && !terms.every((t) => haystack.includes(t))) continue;
          hits.push({
            message,
            spaceId: runtime.show.space.id,
            spaceName: runtime.show.space.name,
            channelId: channel.id,
            channelName: channel.name,
            channelKind: "space",
            matchKind: "message",
            matchSource: "hybrid",
            matchedAssetId: null,
            snippet: text,
            score: 1,
          });
        }
      }
    }

    hits.sort((a, b) => b.message.createdAt.localeCompare(a.message.createdAt));
    return {
      results: hits.slice(0, limit),
      hasMore: hits.length > limit,
      nextOffset: hits.length > limit ? limit : null,
      engine: "turbopuffer",
      sort: "relevant",
    };
  }

  async handle(request: Request): Promise<Response> {
    const url = new URL(request.url);
    const path = url.pathname;
    const method = request.method;
    let match: RegExpExecArray | null;

    if (method === "GET") {
      if (path === "/api/account/me") return json(this.account());
      if (path === "/api/spaces")
        return json({
          spaces: this.runtimes.map((runtime) => this.space(runtime)),
          invitations: [],
          limits,
        });
      if (path === "/api/spaces/unread") return json(this.unread());
      if (path === "/api/spaces/voice-activity")
        return json({
          spaceIds: this.runtimes.filter((runtime) => runtime.voice.length > 0).map((runtime) => runtime.show.space.id),
        });
      if (path === "/api/dms") return json({ conversations: this.directList() });
      if (path === "/api/people") return json({ people: this.activeRuntime.show.people.map(personOf) });
      if (path === "/api/notifications/inbox") return json(this.inbox());
      if (path === "/api/notifications/settings") return json(this.notificationSettings());
      if (path === "/api/search") return json(this.search(url));
      if (path === "/api/search/history") return json({ items: [] });
      if (path === "/api/drafts") return json({ drafts: [] });
      if (path === "/api/blocks") return json({ blocks: [] });
      if (path === "/api/assets/usage") return json({});
      if (/^\/api\/(channels\/[A-Za-z0-9]{12}\/)?media\/status$/.test(path)) return json({ enabled: true });
      if ((match = /^\/api\/spaces\/([A-Za-z0-9]{12})$/.exec(path))) {
        const detail = this.detail(match[1]!);
        return detail ? json(detail) : json({ error: "Space not found." }, 404);
      }
      if ((match = /^\/api\/chat\/channels\/([A-Za-z0-9]{12})\/messages$/.exec(path))) {
        if (!this.logs.has(match[1]!)) return json({ error: "Channel not found." }, 404);
        return json(this.history(match[1]!, url.searchParams.get("after") ?? undefined));
      }
      if ((match = /^\/api\/chat\/channels\/([A-Za-z0-9]{12})\/messages\/([A-Za-z0-9]+)\/thread$/.exec(path)))
        return this.threadHistory(match[1]!, match[2]!);
      if ((match = /^\/api\/chat\/channels\/([A-Za-z0-9]{12})\/threads\/unread$/.exec(path)))
        return json({ threads: [] });
    }
    if (method === "POST" && path === "/api/chat/session") {
      const session: ChatSession = { token: "demo-session", author: authorOf(this.viewer()) };
      return json(session);
    }
    // Read receipts and other bookkeeping succeed without changing anything.
    if (method === "POST" && path === "/api/search/history") return json({ ok: true });
    if (method === "DELETE" && path.startsWith("/api/search/history")) return new Response(null, { status: 204 });
    if (method === "POST" && path === "/api/squishes") return new Response(null, { status: 204 });
    if (path.endsWith("/read") && (method === "PUT" || method === "POST")) return new Response(null, { status: 204 });
    if (method !== "GET") return demoOnly();
    console.debug(`[demo] no fixture for ${method} ${path}`);
    return json({ error: "Not available in the demo." }, 404);
  }
}
