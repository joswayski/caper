import {
  sequence,
  type ChatAttachmentsEvent,
  type ChatEditEvent,
  type ChatForwardEvent,
  type ChatMessage,
  type ChatPinEvent,
  type ChatReactionEvent,
  type ChatThreadSummary,
} from "./types.ts";
import { mergeEditedContent, withNewerAttachments } from "./edits.ts";
import { withEmbeds, type ChatEmbedsEvent } from "./embeds.ts";
import { callOf, laterCall, type ChatCallEvent } from "./calls.ts";

const MAX_PENDING_EVENTS = 256;
const MAX_RETAINED_MESSAGES = 2000;
const RETAINED_TRIM_THRESHOLD = 2200;
type DurableEvent =
  | ChatMessage
  | ChatReactionEvent
  | ChatAttachmentsEvent
  | ChatPinEvent
  | ChatForwardEvent
  | ChatEditEvent
  | ChatCallEvent;

export type ChatTimelineEvent = DurableEvent;

export class ChatTimeline {
  private cursorValue = 0n;
  private readonly byId = new Map<string, ChatMessage>();
  private readonly eventBuffer = new Map<bigint, DurableEvent>();
  private readonly unseenReactions = new Map<string, ChatReactionEvent>();
  private readonly unseenAttachments = new Map<string, ChatAttachmentsEvent>();
  private readonly unseenEmbeds = new Map<string, ChatEmbedsEvent>();
  private readonly forwardUpdates = new Map<string, ChatMessage>();
  private readonly pinUpdates = new Map<string, ChatMessage>();
  private readonly editUpdates = new Map<string, ChatMessage>();
  private pinSnapshotCursor = 0n;
  private pinnedById = new Map<string, ChatMessage>();
  private readonly threadSummaries = new Map<string, ChatThreadSummary>();
  /** Parents whose last reply was deleted, by that deletion's sequence, so an
   * older copy of a reply cannot bring its summary back. */
  private readonly emptiedThreads = new Map<string, bigint>();
  private sortedMessages?: ChatMessage[];
  private sortedSeqs?: bigint[];
  private sortedPinnedMessages?: ChatMessage[];

  private putVisible(message: ChatMessage) {
    const existing = this.byId.get(message.id);
    this.byId.set(message.id, message);
    if (!this.sortedMessages || !this.sortedSeqs) return;
    const seq = sequence(message.seq);
    if (existing && existing.seq === message.seq) {
      let lo = 0;
      let hi = this.sortedMessages.length - 1;
      while (lo <= hi) {
        const mid = (lo + hi) >>> 1;
        const diff = this.sortedSeqs[mid] - seq;
        const cmp = diff < 0n ? -1 : diff > 0n ? 1 : this.sortedMessages[mid].id.localeCompare(message.id);
        if (cmp === 0) {
          const next = this.sortedMessages.slice();
          next[mid] = message;
          this.sortedMessages = next;
          return;
        }
        if (cmp < 0) lo = mid + 1;
        else hi = mid - 1;
      }
      this.sortedMessages = undefined;
      this.sortedSeqs = undefined;
      return;
    }
    if (!existing) {
      const len = this.sortedMessages.length;
      if (len === 0) {
        this.sortedMessages = [message];
        this.sortedSeqs = [seq];
        return;
      }
      const lastSeq = this.sortedSeqs[len - 1];
      if (seq > lastSeq || (seq === lastSeq && message.id.localeCompare(this.sortedMessages[len - 1].id) > 0)) {
        this.sortedMessages = [...this.sortedMessages, message];
        this.sortedSeqs.push(seq);
        return;
      }
    }
    this.sortedMessages = undefined;
    this.sortedSeqs = undefined;
  }

  get cursor() {
    return this.cursorValue.toString();
  }

  get messages() {
    if (this.sortedMessages) return this.sortedMessages;
    const messages = [...this.byId.values()];
    // Parse each sequence once, not twice per comparison: this runs after
    // every new message, reaction or edit, over all loaded history.
    if (messages.length < 2) {
      this.sortedSeqs = messages.map((message) => sequence(message.seq));
      return (this.sortedMessages = messages);
    }
    const entries = messages
      .map((message) => ({ message, seq: sequence(message.seq) }))
      .sort((left, right) => {
        const order = left.seq - right.seq;
        return order < 0n ? -1 : order > 0n ? 1 : left.message.id.localeCompare(right.message.id);
      });
    this.sortedSeqs = entries.map(({ seq }) => seq);
    return (this.sortedMessages = entries.map(({ message }) => message));
  }

  get pinnedMessages() {
    if (this.sortedPinnedMessages) return this.sortedPinnedMessages;
    // A deleted message's unpin follows its deletion as a separate event.
    return (this.sortedPinnedMessages = [...this.pinnedById.values()]
      .filter((message) => !message.deletedAt)
      .sort((a, b) => (sequence(b.pinSeq ?? "0") > sequence(a.pinSeq ?? "0") ? 1 : -1)));
  }

  reset(messages: ChatMessage[], cursor: string, pinnedMessages: ChatMessage[] = []) {
    this.cursorValue = sequence(cursor);
    // A complete history snapshot supersedes every pin update through its
    // cursor, including pins removed while offline. Only newer HTTP acks survive.
    for (const [id, message] of this.pinUpdates) {
      if (this.cursorValue === 0n || sequence(message.pinSeq ?? "0") < this.cursorValue) this.pinUpdates.delete(id);
    }
    for (const [id, message] of this.editUpdates) {
      if (this.cursorValue === 0n || sequence(message.editSeq ?? "0") <= this.cursorValue) this.editUpdates.delete(id);
    }
    this.byId.clear();
    this.eventBuffer.clear();
    this.unseenReactions.clear();
    this.unseenAttachments.clear();
    this.unseenEmbeds.clear();
    this.threadSummaries.clear();
    this.emptiedThreads.clear();
    if (this.cursorValue === 0n) this.forwardUpdates.clear();
    this.sortedMessages = undefined;
    this.sortedSeqs = undefined;
    this.sortedPinnedMessages = undefined;
    this.pinSnapshotCursor = 0n;
    this.pinnedById = new Map();
    let inOrder = true;
    let prevSeq = -1n;
    let prevId = "";
    const orderedSeqs: bigint[] = [];
    for (const message of messages) {
      const existed = this.byId.has(message.id);
      this.merge(message);
      if (inOrder) {
        if (existed) {
          inOrder = false;
        } else {
          const seq = sequence(message.seq);
          if (seq < prevSeq || (seq === prevSeq && message.id.localeCompare(prevId) <= 0)) {
            inOrder = false;
          } else {
            orderedSeqs.push(seq);
            prevSeq = seq;
            prevId = message.id;
          }
        }
      }
    }
    if (inOrder && orderedSeqs.length === this.byId.size) {
      this.sortedMessages = [...this.byId.values()];
      this.sortedSeqs = orderedSeqs;
    }
    for (const message of pinnedMessages) {
      this.mergePinMessage(message);
      this.mergeForwardMessage(message);
    }
    for (const message of this.pinUpdates.values()) this.mergePinMessage(message);
    this.pinSnapshotCursor = this.cursorValue;
  }

  prepend(messages: ChatMessage[]) {
    for (const message of messages) this.merge(message);
  }

  mergeSent(message: ChatMessage) {
    this.merge(message);
  }

  applyEvent(message: DurableEvent): "applied" | "buffered" | "duplicate" | "overflow" {
    const next = sequence(message.seq);
    if (next <= this.cursorValue) {
      this.merge(message);
      return "duplicate";
    }
    if (next > this.cursorValue + 1n) {
      if (this.eventBuffer.size >= MAX_PENDING_EVENTS) return "overflow";
      this.eventBuffer.set(next, message);
      return "buffered";
    }
    this.applyContiguous(next, message);
    if (this.byId.size > RETAINED_TRIM_THRESHOLD) {
      this.trimOldest(MAX_RETAINED_MESSAGES);
    }
    let unloadedEdits = 0;
    for (const id of this.editUpdates.keys()) {
      if (!this.byId.has(id) && !this.pinnedById.has(id) && ++unloadedEdits > MAX_PENDING_EVENTS) return "overflow";
    }
    if (this.unseenReactions.size > MAX_PENDING_EVENTS || this.unseenAttachments.size > MAX_PENDING_EVENTS)
      return "overflow";
    return "applied";
  }

  /** Drops the oldest retained messages above `max` so multi-day sessions stay bounded. */
  private trimOldest(max: number) {
    const ordered = this.messages;
    const drop = ordered.length - max;
    if (drop <= 0) return;
    for (let i = 0; i < drop; i += 1) {
      const id = ordered[i].id;
      this.byId.delete(id);
      this.threadSummaries.delete(id);
      this.emptiedThreads.delete(id);
      if (!this.pinnedById.has(id)) {
        this.editUpdates.delete(id);
        this.pinUpdates.delete(id);
      }
    }
    this.sortedMessages = ordered.slice(drop);
    this.sortedSeqs = this.sortedSeqs?.slice(drop);
  }

  private applyContiguous(next: bigint, message: DurableEvent) {
    this.merge(message);
    this.cursorValue = next;
    while (true) {
      const sequenceNumber = this.cursorValue + 1n;
      const buffered = this.eventBuffer.get(sequenceNumber);
      if (!buffered) break;
      this.eventBuffer.delete(sequenceNumber);
      this.merge(buffered);
      this.cursorValue = sequenceNumber;
    }
  }

  // HTTP acknowledgements update the snapshot, never the replay cursor.
  mergeReactions(event: ChatReactionEvent) {
    for (const collection of [this.byId, this.pinnedById, this.pinUpdates]) {
      const existing = collection.get(event.messageId);
      if (existing && sequence(event.seq) > sequence(existing.reactionSeq ?? "0")) {
        const updated = { ...existing, reactions: event.reactions, reactionSeq: event.seq };
        if (collection === this.byId) this.putVisible(updated);
        else {
          collection.set(existing.id, updated);
          if (collection === this.pinnedById) this.sortedPinnedMessages = undefined;
        }
      }
    }
    if (!this.byId.has(event.messageId)) {
      const previous = this.unseenReactions.get(event.messageId);
      if (!previous || sequence(event.seq) > sequence(previous.seq)) this.unseenReactions.set(event.messageId, event);
    }
  }

  /** Link previews for one revision; ignored for any other revision. A message
   * not loaded yet takes them when it arrives. Returns whether anything changed. */
  applyEmbeds(event: ChatEmbedsEvent): boolean {
    let changed = false;
    for (const collection of [this.byId, this.pinnedById, this.pinUpdates, this.editUpdates]) {
      const existing = collection.get(event.messageId);
      if (!existing) continue;
      const next = withEmbeds(existing, event.revision, event.embeds);
      if (next !== existing) {
        changed = true;
        if (collection === this.byId) this.putVisible(next);
        else {
          collection.set(existing.id, next);
          if (collection === this.pinnedById) this.sortedPinnedMessages = undefined;
        }
      }
    }
    if (!this.byId.has(event.messageId)) {
      if (this.unseenEmbeds.size >= MAX_PENDING_EVENTS)
        this.unseenEmbeds.delete(this.unseenEmbeds.keys().next().value!);
      this.unseenEmbeds.set(event.messageId, event);
    }
    return changed;
  }

  /** A call ended. Unloaded records are left to history, which carries the end. */
  private mergeCall(messageId: string, update: ChatCallEvent["call"]) {
    const existing = this.byId.get(messageId);
    if (!existing) return;
    const call = laterCall(callOf(existing), update);
    if (call === callOf(existing)) return;
    this.putVisible({ ...existing, call });
  }

  /** Same revision rule as reactions: a replayed older event (for example a
   * stale "processing") never overwrites a newer snapshot. */
  private mergeAttachments(event: ChatAttachmentsEvent) {
    const update = { content: { attachments: event.attachments }, attachmentsSeq: event.seq };
    const existing = this.byId.get(event.messageId);
    if (existing) {
      const next = withNewerAttachments(existing, update);
      if (next !== existing) {
        this.putVisible(next);
      }
    } else {
      const previous = this.unseenAttachments.get(event.messageId);
      if (!previous || sequence(event.seq) > sequence(previous.seq)) this.unseenAttachments.set(event.messageId, event);
    }
    // Pinned copies (including pins outside loaded history) show the same files.
    for (const collection of [this.pinnedById, this.pinUpdates]) {
      const current = collection.get(event.messageId);
      if (current) {
        const next = withNewerAttachments(current, update);
        if (next !== current) {
          collection.set(event.messageId, next);
          if (collection === this.pinnedById) this.sortedPinnedMessages = undefined;
        }
      }
    }
  }

  private withReactions(message: ChatMessage) {
    const unseen = this.unseenReactions.get(message.id);
    for (const snapshot of [
      this.byId.get(message.id),
      this.pinnedById.get(message.id),
      unseen && { reactions: unseen.reactions, reactionSeq: unseen.seq },
    ]) {
      if (snapshot && sequence(snapshot.reactionSeq ?? "0") > sequence(message.reactionSeq ?? "0"))
        message = { ...message, reactions: snapshot.reactions, reactionSeq: snapshot.reactionSeq };
    }
    return message;
  }

  mergePin(event: ChatPinEvent) {
    this.mergePinMessage(event.message);
  }

  private mergeForwardMessage(message: ChatMessage) {
    message = this.withEdit(message);
    if (!message.forward) return;
    const previous = this.forwardUpdates.get(message.id);
    // Source snapshots may be fresher than the asynchronous projection. Its
    // source cursor and the destination replay revision are independent.
    const snapshot =
      previous &&
      previous.forward &&
      message.forward.message !== null &&
      (previous.forward.message === null || sequence(previous.forward.seq) > sequence(message.forward.seq))
        ? previous
        : message;
    const forwardSeq =
      sequence(previous?.forwardSeq ?? "0") > sequence(message.forwardSeq ?? "0")
        ? previous?.forwardSeq
        : message.forwardSeq;
    const updated = { ...snapshot, forwardSeq };
    this.forwardUpdates.delete(message.id);
    this.forwardUpdates.set(message.id, updated);
    // Updates to unloaded forwards must not insert old messages into the list.
    if (this.forwardUpdates.size > MAX_PENDING_EVENTS)
      this.forwardUpdates.delete(this.forwardUpdates.keys().next().value!);
    const visible = this.byId.get(message.id);
    if (visible && (visible.forward !== updated.forward || visible.forwardSeq !== forwardSeq)) {
      this.putVisible({ ...visible, forward: updated.forward, forwardSeq });
    }
    const pinned = this.pinnedById.get(message.id);
    if (pinned && (pinned.forward !== updated.forward || pinned.forwardSeq !== forwardSeq)) {
      this.pinnedById.set(message.id, { ...pinned, forward: updated.forward, forwardSeq });
      this.sortedPinnedMessages = undefined;
    }
  }

  // A mutation is not an insertion into channel/thread pagination.
  mergeEdit(message: ChatMessage) {
    if ((message.revision ?? 1) <= 1) return;
    const previous = this.editUpdates.get(message.id);
    if (!previous || (message.revision ?? 1) > (previous.revision ?? 1)) this.editUpdates.set(message.id, message);
    for (const collection of [this.byId, this.pinnedById, this.pinUpdates]) {
      if (message.deletedAt) {
        for (const [id, item] of collection) {
          if (item.replyTo?.id !== message.id) continue;
          const updatedReply = this.withEdit(item);
          if (collection === this.byId) this.putVisible(updatedReply);
          else {
            collection.set(id, updatedReply);
            if (collection === this.pinnedById) this.sortedPinnedMessages = undefined;
          }
        }
      }
      const current = collection.get(message.id);
      if (!current) continue;
      const updated = mergeEditedContent(current, message);
      if (updated !== current) {
        if (collection === this.byId) this.putVisible(updated);
        else {
          collection.set(message.id, updated);
          if (collection === this.pinnedById) this.sortedPinnedMessages = undefined;
        }
      }
    }
    if (message.deletedAt) this.mergeForwardMessage(message);
    if (message.deletedAt && message.threadRootId) this.mergeDeletedReply(message.threadRootId, message);
  }

  private mergeThreadSummary(rootId: string, summary: ChatThreadSummary) {
    const previous = this.threadSummaries.get(rootId);
    const emptied = this.emptiedThreads.get(rootId);
    const seq = sequence(summary.seq);
    if ((emptied !== undefined && seq <= emptied) || (previous && seq <= sequence(previous.seq))) return;
    this.threadSummaries.set(rootId, summary);
    const root = this.byId.get(rootId);
    if (root) {
      this.putVisible({ ...root, thread: summary });
    }
  }

  // A deleted reply carries its thread's summary without it. The last one
  // carries none, and takes the summary off the parent.
  private mergeDeletedReply(rootId: string, reply: ChatMessage) {
    if (reply.thread) return this.mergeThreadSummary(rootId, reply.thread);
    const seq = sequence(reply.editSeq ?? "0");
    const previous = this.threadSummaries.get(rootId);
    if (seq <= (this.emptiedThreads.get(rootId) ?? 0n) || (previous && seq <= sequence(previous.seq))) return;
    this.emptiedThreads.set(rootId, seq);
    this.threadSummaries.delete(rootId);
    const root = this.byId.get(rootId);
    if (root?.thread) {
      const { thread: _, ...rest } = root;
      this.putVisible(rest);
    }
  }

  private withEdit(message: ChatMessage) {
    const reference = message.replyTo;
    if (reference && this.editUpdates.get(reference.id)?.deletedAt) {
      message = {
        ...message,
        replyTo: {
          ...reference,
          text: "",
          fullText: undefined,
          hasAttachments: false,
          attachments: undefined,
          mentions: undefined,
          gif: undefined,
          embeds: undefined,
          event: undefined,
          deleted: true,
        },
      };
    }
    const edit = this.editUpdates.get(message.id);
    return edit ? mergeEditedContent(message, edit) : message;
  }

  private mergePinMessage(message: ChatMessage) {
    this.mergeEdit(message);
    if (message.reactionSeq !== undefined)
      this.mergeReactions({
        type: "message.reactions",
        schemaVersion: 1,
        channelId: message.channelId,
        messageId: message.id,
        seq: message.reactionSeq,
        reactions: message.reactions ?? [],
      });
    message = this.withEdit(message);
    const previous = this.pinUpdates.get(message.id);
    if (this.pinSnapshotCursor > 0n && sequence(message.pinSeq ?? "0") <= this.pinSnapshotCursor) {
      // The complete collection also governs messages outside loaded history.
      // Overlay old pages, but ignore acknowledgements already covered by it.
      const visible = this.byId.get(message.id);
      const pin = previous?.pin ?? null;
      const pinSeq = previous?.pinSeq ?? this.pinSnapshotCursor.toString();
      if (visible && (previous || visible.pin) && (visible.pin !== pin || visible.pinSeq !== pinSeq)) {
        this.putVisible({ ...visible, pin, pinSeq });
      }
      return;
    }
    // Pin revisions and reaction revisions are independent. A delayed pin
    // response must not replace newer reactions, including on unloaded pins.
    const snapshot = this.withReactions(
      this.withEdit(
        previous && sequence(previous.pinSeq ?? "0") > sequence(message.pinSeq ?? "0") ? previous : message,
      ),
    );
    if (snapshot.pinSeq !== undefined) this.pinUpdates.set(snapshot.id, snapshot);
    if (snapshot.pin) {
      const forward = this.forwardUpdates.get(snapshot.id);
      const pinned = withNewerAttachments(
        snapshot,
        this.byId.get(snapshot.id) ?? this.pinnedById.get(snapshot.id) ?? snapshot,
      );
      this.pinnedById.set(
        snapshot.id,
        forward ? { ...pinned, forward: forward.forward, forwardSeq: forward.forwardSeq } : pinned,
      );
      this.sortedPinnedMessages = undefined;
    } else if (this.pinnedById.delete(snapshot.id)) {
      this.sortedPinnedMessages = undefined;
    }
    const visible = this.byId.get(snapshot.id);
    if (visible && sequence(snapshot.pinSeq ?? "0") > sequence(visible.pinSeq ?? "0")) {
      this.putVisible({ ...visible, pin: snapshot.pin, pinSeq: snapshot.pinSeq });
    }
  }

  private merge(message: DurableEvent) {
    if ("type" in message) {
      if (message.type === "message.pin") this.mergePin(message);
      else if (message.type === "message.forward") this.mergeForwardMessage(message.message);
      else if (message.type === "message.edited") this.mergeEdit(message.message);
      else if (message.type === "message.attachments") this.mergeAttachments(message);
      else if (message.type === "message.call") this.mergeCall(message.messageId, message.call);
      else this.mergeReactions(message);
      return;
    }
    this.mergeEdit(message);
    message = this.withReactions(this.withEdit(message));
    const rootId = message.threadRootId ?? message.id;
    if (message.thread) this.mergeThreadSummary(rootId, message.thread);
    const summary = this.threadSummaries.get(rootId);
    if (summary) message = { ...message, thread: summary };
    else if (message.thread) {
      // Only a summary older than the deletion that emptied the thread.
      const { thread: _, ...rest } = message;
      message = rest;
    }
    const existing = this.byId.get(message.id);
    if (!existing) {
      this.putVisible(message);
    } else {
      // reset puts fresh rows first; retain their author metadata even when a
      // cached row carries a more recent reaction, attachment or thread snapshot.
      let next = withNewerAttachments(existing, message);
      if (sequence(message.reactionSeq ?? "0") > sequence(existing.reactionSeq ?? "0")) {
        next = { ...next, reactions: message.reactions, reactionSeq: message.reactionSeq };
      }
      if (summary && summary !== existing.thread) next = { ...next, thread: summary };
      const call = laterCall(callOf(next), callOf(message));
      if (call !== callOf(next)) next = { ...next, call };
      // A replay or refetch of the same revision may carry cards it lacked.
      if (
        (message.revision ?? 1) === (next.revision ?? 1) &&
        message.content.embeds !== undefined &&
        message.content.embeds !== next.content.embeds
      )
        next = withEmbeds(next, message.revision ?? 1, message.content.embeds);
      if (next !== existing) {
        this.putVisible(next);
      }
    }
    const unseen = this.unseenReactions.get(message.id);
    if (unseen) {
      this.mergeReactions(unseen);
      this.unseenReactions.delete(message.id);
    }
    const unseenAttachments = this.unseenAttachments.get(message.id);
    if (unseenAttachments) {
      this.mergeAttachments(unseenAttachments);
      this.unseenAttachments.delete(message.id);
    }
    const unseenEmbeds = this.unseenEmbeds.get(message.id);
    if (unseenEmbeds) {
      this.unseenEmbeds.delete(message.id);
      this.applyEmbeds(unseenEmbeds);
    }
    this.mergePinMessage(message);
    this.mergeForwardMessage(message);
  }
}
