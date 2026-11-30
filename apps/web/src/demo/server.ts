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
import {
  channels,
  directs,
  initialOnline,
  initialVoice,
  loopSeconds,
  ME,
  meme,
  people,
  seed,
  spaces,
  steps,
  type Step,
} from "./scenario";

type Json = Record<string, unknown> | unknown[];
type Listener = (event: object) => void;

const MINUTE = 60_000;

interface ChannelLog {
  seq: bigint;
  messages: Map<string, ChatMessage>;
  /** Sequenced events, replayed to a subscription that resumes after a cursor. */
  events: { seq: bigint; event: object }[];
}

const limits: SpaceLimits = { ownedSpaces: 20, totalSpaces: 100, channelsPerSpace: 100 };

function author(index: number): ChatAuthor {
  const person = people[index];
  return { id: person.id, name: person.displayName, avatarId: person.avatarId, isGuest: false };
}

function member(index: number): Member {
  const person = people[index];
  return { ...person, owner: index === ME };
}

function person(index: number): Person {
  return { ...people[index] };
}

function json(body: Json | object, status = 200) {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
}

const demoOnly = () => json({ error: "This is a demo. Sign in to use Caper for real." }, 403);

export class DemoServer {
  private readonly logs = new Map<string, ChannelLog>();
  private readonly listeners = new Map<string, Set<Listener>>();
  private readonly refs = new Map<string, string>();
  private readonly origin: string;
  private ids = 0;
  private typingRevision = 0;
  private voice: number[] = [...initialVoice];
  private online = new Set<number>(initialOnline);
  private voiceRevision = 0;
  private voiceStartedAt = Date.now() - 23 * MINUTE;
  private loop = 0;
  private phase = 0;
  private nextStep = 0;
  private timer?: ReturnType<typeof setInterval>;
  private lastTick = 0;
  private paused = false;
  private readonly typing = new Map<number, ReturnType<typeof setTimeout>>();

  constructor(origin: string) {
    this.origin = origin;
    for (const channel of Object.values(channels))
      this.logs.set(channel.id, { seq: 0n, messages: new Map(), events: [] });
    const now = Date.now();
    for (const post of seed) {
      const message = this.append(channels[post.channel].id, {
        author: author(post.person),
        text: post.text,
        createdAt: new Date(now - post.minutesAgo * MINUTE).toISOString(),
        image: post.meme,
      });
      if (post.ref) this.refs.set(post.ref, message.id);
      for (const [emoji, by] of post.reactions ?? []) for (const index of by) this.react(message.id, index, emoji);
      if (post.pinnedBy !== undefined) this.pin(message.id, post.pinnedBy);
      for (const reply of post.replies ?? []) this.reply(message.id, reply.person, reply.text);
    }
    // Other spaces have a little history so their unread counts are real.
    this.append(channels.iced.id, {
      author: author(4),
      text: "@maya you have to see this",
      createdAt: new Date(now - 9 * MINUTE).toISOString(),
    });
    this.append(channels.smackdown.id, {
      author: author(5),
      text: "rematch tonight?",
      createdAt: new Date(now - 4 * MINUTE).toISOString(),
    });
  }

  // ---- Scenario clock ---------------------------------------------------

  start() {
    if (this.timer) return;
    this.lastTick = performance.now();
    this.timer = setInterval(() => this.tick(), 100);
  }

  /** The homepage pauses the demo while it is off screen, as the old one did. */
  setPaused(paused: boolean) {
    this.paused = paused;
    this.lastTick = performance.now();
  }

  private tick() {
    const now = performance.now();
    const elapsed = (now - this.lastTick) / 1000;
    this.lastTick = now;
    if (this.paused || document.hidden) return;
    this.phase += Math.min(elapsed, 0.5);
    while (true) {
      const step = steps[this.nextStep];
      const typingAt = step && "post" in step ? step.at - this.typingLead(step) : undefined;
      if (step && typingAt !== undefined && typingAt <= this.phase) this.startTyping(step);
      if (!step || step.at > this.phase) break;
      this.run(step);
      this.nextStep++;
    }
    if (this.phase >= loopSeconds) {
      this.phase -= loopSeconds;
      this.nextStep = 0;
      this.loop++;
    }
  }

  private typingLead(step: Step) {
    if (!("post" in step)) return 0;
    return Math.min(2.4, 0.9 + step.post.text.length / 40);
  }

  private startTyping(step: Step) {
    if (!("post" in step)) return;
    const who = step.post.person;
    if (this.typing.has(who) || this.voice.includes(who)) return;
    this.sendTyping(who, true);
    this.typing.set(
      who,
      setTimeout(() => this.typing.delete(who), 6_000),
    );
  }

  private sendTyping(index: number, typing: boolean) {
    this.emit(`chat:${channels.general.id}`, {
      type: "typing.updated",
      channelId: channels.general.id,
      author: author(index),
      typing,
      revision: String(++this.typingRevision),
    });
  }

  private run(step: Step) {
    if ("post" in step) {
      const { person: who, text, ref, forward } = step.post;
      if (this.typing.has(who)) {
        clearTimeout(this.typing.get(who));
        this.typing.delete(who);
        this.sendTyping(who, false);
      }
      const original = forward ? this.messageByRef(forward) : undefined;
      const message = this.append(channels.general.id, {
        author: author(who),
        text,
        image: step.post.meme,
        forward: original,
      });
      if (ref) this.refs.set(ref, message.id);
    } else if ("react" in step) {
      const id = this.refs.get(step.react.ref);
      if (id) this.react(id, step.react.person, step.react.emoji);
    } else if ("reply" in step) {
      const id = this.refs.get(step.reply.ref);
      if (id) this.reply(id, step.reply.person, step.reply.text);
    } else if ("edit" in step) {
      const id = this.refs.get(step.edit.ref);
      if (id && this.loop === 0) this.edit(id, step.edit.text);
    } else if ("voice" in step) {
      const { person: who, joined } = step.voice;
      this.voice = joined
        ? [...this.voice.filter((index) => index !== who), who]
        : this.voice.filter((index) => index !== who);
      if (joined) this.online.add(who);
      this.voiceRevision++;
      this.emit(`media:${channels.general.id}`, this.mediaSnapshot());
      this.emit(`presence:${spaces.caper.id}`, this.presenceSnapshot());
    } else if ("presence" in step) {
      if (step.presence.online) this.online.add(step.presence.person);
      else this.online.delete(step.presence.person);
      this.emit(`presence:${spaces.caper.id}`, this.presenceSnapshot());
    }
  }

  // ---- Chat store -------------------------------------------------------

  private messageByRef(ref: string) {
    const id = this.refs.get(ref);
    if (!id) return undefined;
    for (const log of this.logs.values()) {
      const message = log.messages.get(id);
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
      image?: boolean;
      forward?: ChatMessage;
      threadRootId?: string;
      clientMessageId?: string;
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
        ...(input.image
          ? {
              attachments: [
                {
                  id: `${id}a`,
                  kind: "image",
                  contentType: "image/webp",
                  name: meme.name,
                  size: 24_000,
                  width: meme.width,
                  height: meme.height,
                  status: "ready",
                  url: `${this.origin}${meme.path}`,
                  previewUrl: `${this.origin}${meme.path}`,
                },
              ],
            }
          : {}),
      },
      createdAt: input.createdAt ?? new Date().toISOString(),
      clientMessageId: input.clientMessageId ?? crypto.randomUUID(),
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

  private react(id: string, index: number, emoji: string, active = true) {
    const found = this.find(id);
    if (!found) return;
    const who = people[index].id;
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

  private pin(id: string, index: number) {
    const found = this.find(id);
    if (!found) return;
    this.sequenced(found.channelId, (seq) => {
      const message = {
        ...found.message,
        pin: { author: author(index), createdAt: new Date().toISOString() },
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

  private reply(rootId: string, index: number, text: string, clientMessageId?: string) {
    const found = this.find(rootId);
    if (!found) return;
    const replies = [...found.log.messages.values()].filter((message) => message.threadRootId === rootId);
    const participants = [
      ...new Map([...replies.map((reply) => reply.author), author(index)].map((who) => [who.id, who])).values(),
    ];
    const reply = this.append(found.channelId, { author: author(index), text, threadRootId: rootId, clientMessageId });
    const thread = { replyCount: replies.length + 1, participants, seq: reply.seq };
    // The root carries the summary in history; the reply carries it live.
    found.log.messages.set(rootId, { ...this.find(rootId)!.message, thread });
    const withThread = { ...reply, thread };
    found.log.messages.set(reply.id, withThread);
    (found.log.events.at(-1)!.event as { message: ChatMessage }).message = withThread;
    return withThread;
  }

  /** The visitor's own messages stay in this tab's memory. */
  private async send(channelId: string, request: Request) {
    if (!this.logs.has(channelId)) return json({ error: "Channel not found." }, 404);
    const body = (await request.json().catch(() => ({}))) as {
      text?: unknown;
      clientMessageId?: unknown;
      threadRootId?: unknown;
      attachmentIds?: unknown;
      gif?: unknown;
    };
    if (body.attachmentIds || body.gif) return json({ error: "Sign in to share files and GIFs." }, 422);
    const text = typeof body.text === "string" ? body.text.slice(0, 4000) : "";
    if (!text.trim()) return json({ error: "Write a message first." }, 400);
    const clientMessageId = typeof body.clientMessageId === "string" ? body.clientMessageId : undefined;
    const message =
      typeof body.threadRootId === "string"
        ? this.reply(body.threadRootId, ME, text, clientMessageId)
        : this.append(channelId, { author: author(ME), text, clientMessageId });
    return message ? json(message) : json({ error: "Message not found." }, 404);
  }

  private history(channelId: string, after?: string): GeneralChatHistory {
    const log = this.log(channelId);
    const channel = Object.values(channels).find((item) => item.id === channelId)!;
    const space = Object.values(spaces).find((item) => item.id === channel.spaceId)!;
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

  private mediaSnapshot() {
    if (!this.voice.length) this.voiceStartedAt = Date.now();
    const participants: Omit<Participant, "tracks">[] = this.voice.map((index) => ({
      id: people[index].id,
      name: people[index].displayName,
      avatarId: people[index].avatarId,
      muted: false,
      deafened: false,
    }));
    return {
      type: "snapshot",
      revision: this.voiceRevision,
      participants,
      sessionStartedAt: participants.length ? this.voiceStartedAt : null,
    };
  }

  private presenceSnapshot() {
    return {
      type: "snapshot",
      members: people.map((item, index) => ({
        userId: item.id,
        status: this.online.has(index) ? "online" : "offline",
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
      initial.push(
        request.channelId === channels.general.id
          ? this.mediaSnapshot()
          : { type: "snapshot", revision: 0, participants: [] },
      );
    } else if (request.kind === "presence") {
      initial.push(this.presenceSnapshot());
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

  private account(): Account {
    return { ...people[ME], quickReactions: ["😂", "❤️", "🔥"] };
  }

  private space(key: keyof typeof spaces): Space {
    const item = spaces[key];
    return {
      id: item.id,
      name: item.name,
      ownerId: people[key === "caper" ? ME : 3].id,
      iconAsset: `demo-${key}`,
      iconUrl: `${this.origin}${item.icon}`,
    };
  }

  private detail(spaceId: string): SpaceDetail | undefined {
    const key = (Object.keys(spaces) as (keyof typeof spaces)[]).find((item) => spaces[item].id === spaceId);
    if (!key) return;
    const list: Channel[] = Object.values(channels)
      .filter((channel) => channel.spaceId === spaceId)
      .map((channel) => ({ ...channel, private: false, joined: true }));
    return { space: this.space(key), channels: list, members: people.map((_, index) => member(index)) };
  }

  private directList(): DirectConversation[] {
    return Object.values(directs).map((item) => ({
      id: item.id,
      lastSeq: String(10 + ("unread" in item ? item.unread : 0)),
      readSeq: "10",
      unreadCount: "unread" in item ? item.unread : 0,
      status: "accepted",
      peer: { ...people[item.peer] },
    }));
  }

  private unread(): { spaces: UnreadSpace[]; badgeCount: number } {
    const state = (id: string, unread: number, mentions = 0) => {
      const seq = this.log(id).seq;
      return {
        id,
        lastSeq: seq.toString(),
        readSeq: (seq - BigInt(unread)).toString(),
        unreadCount: unread,
        mentionCount: mentions,
      };
    };
    return {
      spaces: [
        { id: spaces.caper.id, channels: [state(channels.general.id, 0), state(channels.feedback.id, 1)] },
        { id: spaces.iced.id, channels: [state(channels.iced.id, 1, 2)] },
        { id: spaces.smackdown.id, channels: [state(channels.smackdown.id, 1)] },
      ],
      badgeCount: 3,
    };
  }

  private inbox(): { items: InboxItem[]; unreadCount: number; nextCursor: null } {
    const item = (
      id: string,
      index: number,
      kind: InboxItem["kind"],
      body: string,
      minutesAgo: number,
      emoji: string | null = null,
    ): InboxItem => ({
      id,
      kind,
      actorId: people[index].id,
      actorName: people[index].displayName,
      avatarId: people[index].avatarId,
      body,
      createdAt: new Date(Date.now() - minutesAgo * MINUTE).toISOString(),
      unread: true,
      spaceId: spaces.caper.id,
      spaceName: spaces.caper.name,
      channelId: channels.general.id,
      channelName: channels.general.name,
      conversationId: null,
      messageId: null,
      threadRootId: null,
      emoji,
    });
    return {
      items: [
        item("demoinbox001", 3, "reply", "the HAT. i can’t", 5),
        item("demoinbox002", 1, "reaction", "okay, this made my entire morning", 4, "😂"),
        item("demoinbox003", 2, "reaction", "okay, this made my entire morning", 4, "😂"),
      ],
      unreadCount: 3,
      nextCursor: null,
    };
  }

  private notificationSettings(): NotificationSettings {
    return { level: "all", mobile: "whenInactive", voiceStarted: true, pausedUntil: null, overrides: [] };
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
          spaces: [this.space("caper"), this.space("iced"), this.space("smackdown")],
          invitations: [],
          limits,
        });
      if (path === "/api/spaces/unread") return json(this.unread());
      if (path === "/api/spaces/voice-activity") return json({ spaceIds: this.voice.length ? [spaces.caper.id] : [] });
      if (path === "/api/dms") return json({ conversations: this.directList() });
      if (path === "/api/people") return json({ people: people.map((_, index) => person(index)) });
      if (path === "/api/notifications/inbox") return json(this.inbox());
      if (path === "/api/notifications/settings") return json(this.notificationSettings());
      if (path === "/api/drafts") return json({ drafts: [] });
      if (path === "/api/blocks") return json({ blocks: [] });
      if (path === "/api/assets/usage") return json({});
      if (/^\/api\/(channels\/[A-Za-z0-9]{12}\/)?media\/status$/.test(path)) return json({ enabled: true });
      if ((match = /^\/api\/spaces\/([A-Za-z0-9]{12})$/.exec(path))) {
        const detail = this.detail(match[1]);
        return detail ? json(detail) : json({ error: "Space not found." }, 404);
      }
      if ((match = /^\/api\/chat\/channels\/([A-Za-z0-9]{12})\/messages$/.exec(path))) {
        if (!this.logs.has(match[1])) return json({ error: "Channel not found." }, 404);
        return json(this.history(match[1], url.searchParams.get("after") ?? undefined));
      }
      if ((match = /^\/api\/chat\/channels\/([A-Za-z0-9]{12})\/messages\/([A-Za-z0-9]+)\/thread$/.exec(path)))
        return this.threadHistory(match[1], match[2]);
      if ((match = /^\/api\/chat\/channels\/([A-Za-z0-9]{12})\/threads\/unread$/.exec(path)))
        return json({ threads: [] });
    }
    if (method === "POST" && path === "/api/chat/session") {
      const session: ChatSession = { token: "demo-session", author: author(ME) };
      return json(session);
    }
    if (method === "POST" && (match = /^\/api\/chat\/channels\/([A-Za-z0-9]{12})\/messages$/.exec(path)))
      return this.send(match[1], request);
    if (
      method === "PUT" &&
      (match = /^\/api\/chat\/channels\/[A-Za-z0-9]{12}\/messages\/([A-Za-z0-9]+)\/reactions$/.exec(path))
    ) {
      const body = (await request.json().catch(() => ({}))) as { emoji?: unknown; active?: unknown };
      if (typeof body.emoji !== "string") return json({ error: "Choose a reaction." }, 400);
      const event = this.react(match[1], ME, body.emoji, body.active !== false);
      return event ? json(event) : json({ error: "Message not found." }, 404);
    }
    // Read receipts and other bookkeeping succeed without changing anything.
    if (path.endsWith("/read") && (method === "PUT" || method === "POST")) return new Response(null, { status: 204 });
    if (method !== "GET") return demoOnly();
    console.debug(`[demo] no fixture for ${method} ${path}`);
    return json({ error: "Not available in the demo." }, 404);
  }
}
