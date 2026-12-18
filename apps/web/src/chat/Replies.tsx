import { ExternalLink, EyeOff, FileText, FileWarning, Mic, Paperclip, Play, X } from "lucide-react";
import { Reply } from "../../../../shared/message-icons.ts";
import { lazy, memo, useCallback, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import socketArtwork from "../../../../shared/reply-socket.svg";
import Avatar from "../components/Avatar";
import { LazyBoundary } from "../components/LazyBoundary.tsx";
import { embedsFrom, type ChatEmbed, type EmbedBlock } from "./embeds.ts";
import GifImage from "./GifImage.tsx";
import { gifOf, type ChatGif } from "./klipy.ts";
import { mentionSegments } from "./mentions.ts";
import { createRope, ropeAngle, ropeFeel, ropePath, settleRope, stepRope, type Point } from "./rope.ts";
import {
  attachmentsOf,
  isChatAttachment,
  type ChatAttachment,
  type ChatMessage,
  type ChatReplyReference,
} from "./types.ts";
import { formatBytes } from "./uploads.ts";
import { attachmentLabel, attachmentsExcerpt, formatVoiceDuration, isVoiceAttachment } from "./voice.ts";
import { VoicePlayer } from "./VoiceMessage.tsx";

const MediaViewer = lazy(() => import("./MediaViewer.tsx"));
const EMBED_LINK = { target: "_blank", rel: "noopener noreferrer nofollow ugc" } as const;

export function isJoinReference(reference: ChatReplyReference): boolean {
  return !reference.deleted && (reference.event === "joined" || reference.text === "joined the space.");
}

export function replyReference(message: ChatMessage): ChatReplyReference {
  const gif = gifOf(message.content);
  const text =
    message.content.text ||
    (message.forward ? "Forwarded message" : gif ? (gif.kind === "sticker" ? "Sticker" : "GIF") : "");
  const characters = Array.from(text);
  return {
    id: message.id,
    author: message.author,
    text: characters.slice(0, 200).join(""),
    ...(characters.length > 200 ? { fullText: text } : {}),
    hasAttachments: !!attachmentsOf(message).length,
    attachments: attachmentsOf(message),
    ...(message.threadRootId ? { threadRootId: message.threadRootId } : {}),
    ...(message.content.mentions ? { mentions: message.content.mentions } : {}),
    ...(gif ? { gif } : {}),
    ...(!message.content.suppressEmbeds && message.content.embeds?.length ? { embeds: message.content.embeds } : {}),
    ...(message.content.event ? { event: message.content.event } : {}),
  };
}

/** A quoted excerpt with the source's resolved mentions quietly highlighted. */
function QuotedText({ text, mentions }: { text: string; mentions: ChatReplyReference["mentions"] }) {
  return mentionSegments(text, mentions).map((segment, index) =>
    segment.mention ? (
      <span key={index} className="chat-mention chat-mention-quiet">
        {segment.text}
      </span>
    ) : (
      segment.text
    ),
  );
}

function gifAsAttachment(gif: ChatGif): ChatAttachment {
  const image = gif.webp || gif.gif || gif.still || "";
  const useVideo = !!gif.mp4 && !gif.webp;
  return {
    id: `klipy:${gif.slug}`,
    kind: useVideo ? "video" : "image",
    contentType: useVideo ? "video/mp4" : gif.webp ? "image/webp" : "image/gif",
    name: gif.title || (gif.kind === "sticker" ? "Sticker" : "GIF"),
    size: 0,
    width: gif.width,
    height: gif.height,
    url: useVideo ? gif.mp4 : image,
    previewUrl: gif.still,
    animated: true,
  };
}

function embedSummary(embed: ChatEmbed) {
  const find = <T extends EmbedBlock["type"]>(type: T) =>
    embed.blocks.find((block): block is Extract<EmbedBlock, { type: T }> => block.type === type);
  const images = embed.blocks.filter((block) => block.type === "images");
  const author = find("author");
  const media = find("player") ?? find("video");
  const image = (images.find((block) => block.thumbnail) ?? images[0])?.items[0]?.url ?? media?.poster ?? author?.icon;
  const title = find("title")?.text ?? author?.name ?? embed.site.name;
  return { image, title, site: embed.site.name, domain: embed.site.domain, url: embed.url };
}

function ReplyVisualTile({
  file,
  onInspect,
}: {
  file: ChatAttachment;
  onInspect?: (attachmentId: string, anchor: HTMLElement) => void;
}) {
  const [failed, setFailed] = useState(false);
  const ready = !file.unavailable && (!file.status || file.status === "ready");
  const concealed = file.spoiler || !ready;
  const source =
    !concealed && (file.kind === "image" || file.kind === "video")
      ? file.previewUrl ||
        (file.kind === "image" && !file.animated && file.contentType !== "image/gif" ? file.url : undefined)
      : undefined;
  const label = file.spoiler
    ? "Spoiler attachment"
    : file.unavailable
      ? "Unavailable attachment"
      : attachmentLabel(file);
  const canOpen = !!onInspect && ready && !!file.url;
  const content = (
    <>
      {source && !failed ? (
        <img src={source} alt={label} loading="lazy" decoding="async" onError={() => setFailed(true)} />
      ) : file.spoiler ? (
        <span className="chat-reply-thumb-fallback">
          <EyeOff size={15} aria-hidden="true" />
          <span>Spoiler</span>
        </span>
      ) : file.unavailable ? (
        <FileWarning size={16} aria-hidden="true" />
      ) : file.kind === "video" ? (
        <Play size={16} fill="currentColor" aria-hidden="true" />
      ) : (
        <FileText size={16} aria-hidden="true" />
      )}
      {!concealed && file.kind === "video" && source && !failed && (
        <span className="chat-reply-thumb-play" aria-hidden="true">
          <Play size={10} fill="currentColor" />
        </span>
      )}
      {!concealed && file.animated && (
        <span className="chat-reply-thumb-badge" aria-hidden="true">
          GIF
        </span>
      )}
    </>
  );
  if (canOpen) {
    return (
      <button
        type="button"
        className="chat-reply-thumb"
        title={`View ${label}`}
        aria-label={`View ${label}`}
        aria-haspopup="dialog"
        onClick={(event) => {
          event.stopPropagation();
          onInspect(file.id, event.currentTarget);
        }}
      >
        {content}
      </button>
    );
  }
  return (
    <span className="chat-reply-thumb chat-reply-thumb-static" title={label} aria-label={label}>
      {content}
    </span>
  );
}

function ReplyGifTile({
  gif,
  onInspect,
}: {
  gif: ChatGif;
  onInspect: (attachmentId: string, anchor: HTMLElement) => void;
}) {
  const [failed, setFailed] = useState(false);
  const label = gif.title || (gif.kind === "sticker" ? "Sticker" : "GIF");
  const preview = gif.still || gif.webp || gif.gif;
  return (
    <button
      type="button"
      className="chat-reply-thumb"
      title={`View ${label}`}
      aria-label={`View ${label}`}
      aria-haspopup="dialog"
      onClick={(event) => {
        event.stopPropagation();
        onInspect(`klipy:${gif.slug}`, event.currentTarget);
      }}
    >
      {preview && !failed ? (
        gif.still ? (
          <img
            src={gif.still}
            alt={label}
            loading="lazy"
            decoding="async"
            referrerPolicy="origin"
            onError={() => setFailed(true)}
          />
        ) : (
          <GifImage
            src={preview}
            alt={label}
            referrerPolicy="origin"
            decoding="async"
            onError={() => setFailed(true)}
          />
        )
      ) : (
        <span className="chat-reply-thumb-fallback">{gif.kind === "sticker" ? "Sticker" : "GIF"}</span>
      )}
      <span className="chat-reply-thumb-badge" aria-hidden="true">
        {gif.kind === "sticker" ? "Sticker" : "GIF"}
      </span>
    </button>
  );
}

/**
 * Clickable bottom attachment, voice, GIF and embed shelf shared by the
 * composer's reply draft and sent reply quotes. Shows every item without +N
 * truncation so the reader can inspect photos, listen to voice notes, or open
 * files and link previews directly without losing their place or draft.
 */
function ReplyMediaShelf({ reference, hidden }: { reference: ChatReplyReference; hidden: boolean }) {
  const [viewer, setViewer] = useState<{ attachmentId: string; anchor: HTMLElement }>();
  const closeViewer = useCallback(() => setViewer(undefined), []);
  const files = useMemo(
    () => (hidden || reference.deleted ? [] : (reference.attachments ?? []).filter(isChatAttachment)),
    [hidden, reference.attachments, reference.deleted],
  );
  const gif = useMemo(
    () => (hidden || reference.deleted ? undefined : gifOf({ gif: reference.gif })),
    [hidden, reference.deleted, reference.gif],
  );
  const embeds = useMemo(
    () => (hidden || reference.deleted ? [] : embedsFrom(reference.embeds)),
    [hidden, reference.deleted, reference.embeds],
  );
  const visualFiles = useMemo(() => files.filter((file) => file.kind === "image" || file.kind === "video"), [files]);
  const voiceFiles = useMemo(() => files.filter((file) => isVoiceAttachment(file)), [files]);
  const otherFiles = useMemo(
    () => files.filter((file) => file.kind !== "image" && file.kind !== "video" && !isVoiceAttachment(file)),
    [files],
  );
  const viewerAttachments = useMemo(() => {
    const items = visualFiles.filter(
      (file) => !file.unavailable && (!file.status || file.status === "ready") && !!file.url,
    );
    if (gif) items.push(gifAsAttachment(gif));
    return items;
  }, [gif, visualFiles]);
  const inspect = useCallback((attachmentId: string, anchor: HTMLElement) => {
    setViewer({ attachmentId, anchor });
  }, []);

  if (!visualFiles.length && !gif && !voiceFiles.length && !otherFiles.length && !embeds.length) return null;

  return (
    <div className="chat-reply-shelf" onClick={(event) => event.stopPropagation()}>
      {(visualFiles.length > 0 || !!gif) && (
        <div className="chat-reply-media-grid" role="group" aria-label="Original message media">
          {visualFiles.map((file) => (
            <ReplyVisualTile key={file.id} file={file} onInspect={inspect} />
          ))}
          {gif && <ReplyGifTile gif={gif} onInspect={inspect} />}
        </div>
      )}
      {(voiceFiles.length > 0 || otherFiles.length > 0) && (
        <div className="chat-reply-chips" role="group" aria-label="Original message attachments">
          {voiceFiles.map((file) => {
            const playable =
              !file.spoiler && !file.unavailable && (!file.status || file.status === "ready") && !!file.url;
            if (playable) {
              return (
                <div key={file.id} className="chat-reply-voice-chip">
                  <VoicePlayer attachment={file} compact />
                </div>
              );
            }
            const label = file.spoiler
              ? "Spoiler voice message"
              : file.unavailable
                ? "Unavailable voice message"
                : file.durationMs
                  ? `Voice message · ${formatVoiceDuration(file.durationMs)}`
                  : "Voice message";
            return (
              <span key={file.id} className="chat-reply-file-chip chat-reply-file-chip-static" title={label}>
                {file.spoiler ? <EyeOff size={13} aria-hidden="true" /> : <Mic size={13} aria-hidden="true" />}
                <span className="chat-reply-file-name">{label}</span>
              </span>
            );
          })}
          {otherFiles.map((file) => {
            const name = file.spoiler
              ? "Spoiler attachment"
              : file.unavailable
                ? "Unavailable attachment"
                : attachmentLabel(file);
            const openable =
              !!file.url && !file.unavailable && !file.spoiler && (!file.status || file.status === "ready");
            const body = (
              <>
                {file.spoiler ? (
                  <EyeOff size={13} aria-hidden="true" />
                ) : file.unavailable ? (
                  <FileWarning size={13} aria-hidden="true" />
                ) : (
                  <FileText size={13} aria-hidden="true" />
                )}
                <span className="chat-reply-file-name">{name}</span>
                {!file.spoiler && !file.unavailable && file.size > 0 && (
                  <span className="chat-reply-file-size">{formatBytes(file.size)}</span>
                )}
              </>
            );
            return openable ? (
              <a
                key={file.id}
                className="chat-reply-file-chip"
                href={file.url}
                target="_blank"
                rel="noopener noreferrer"
                title={name}
              >
                {body}
              </a>
            ) : (
              <span key={file.id} className="chat-reply-file-chip chat-reply-file-chip-static" title={name}>
                {body}
              </span>
            );
          })}
        </div>
      )}
      {embeds.length > 0 && (
        <div className="chat-reply-embeds" role="group" aria-label="Original message link previews">
          {embeds.map((embed) => {
            const summary = embedSummary(embed);
            return (
              <a
                key={embed.url}
                className="chat-reply-embed-chip"
                href={summary.url}
                {...EMBED_LINK}
                title={`${summary.site}: ${summary.title}`}
              >
                {summary.image && (
                  <img
                    className="chat-reply-embed-thumb"
                    src={summary.image}
                    alt=""
                    loading="lazy"
                    decoding="async"
                    referrerPolicy="no-referrer"
                  />
                )}
                <span className="chat-reply-embed-text">
                  <span className="chat-reply-embed-site">
                    <strong>{summary.site}</strong>
                    {summary.site !== summary.domain && <span> · {summary.domain}</span>}
                  </span>
                  <span className="chat-reply-embed-title">{summary.title}</span>
                </span>
                <ExternalLink size={12} className="chat-reply-embed-ext" aria-hidden="true" />
              </a>
            );
          })}
        </div>
      )}
      {viewer && viewerAttachments.length > 0 && (
        <LazyBoundary resetKey={`${reference.id}:${viewer.attachmentId}`}>
          <MediaViewer
            attachments={viewerAttachments}
            attachmentId={viewer.attachmentId}
            anchor={viewer.anchor}
            author={reference.author.name}
            onClose={closeViewer}
          />
        </LazyBoundary>
      )}
    </div>
  );
}

interface RopeEntry {
  element: HTMLElement;
  active: boolean;
  wake(): void;
  rest(): void;
  step(dt: number, rawVelocity: number): boolean;
}

/** Coordinates all mounted reply ropes inside one scroller using a single scroll
 * listener and a single requestAnimationFrame pass (batching DOM reads first). */
class RopeCoordinator {
  private readonly entries = new Set<RopeEntry>();
  private readonly motion = window.matchMedia("(prefers-reduced-motion: reduce)");
  private frame = 0;
  private scrollCheck = 0;
  private previousTime = 0;
  private previousScroll = 0;

  constructor(private readonly scroller: HTMLElement) {
    this.previousScroll = scroller.scrollTop;
    scroller.addEventListener("scroll", this.onScroll, { passive: true });
    this.motion.addEventListener("change", this.onMotionChange);
  }

  add(entry: RopeEntry) {
    this.entries.add(entry);
    return () => {
      entry.rest();
      this.entries.delete(entry);
      if (this.entries.size === 0) this.destroy();
    };
  }

  private readonly onMotionChange = () => {
    if (!this.motion.matches) return;
    this.stop();
    for (const entry of this.entries) entry.rest();
  };

  private readonly onScroll = () => {
    if (this.motion.matches) {
      if (this.frame) {
        this.stop();
        for (const entry of this.entries) entry.rest();
      }
      return;
    }
    this.scrollCheck ||= requestAnimationFrame(this.checkScroll);
  };

  private readonly checkScroll = () => {
    this.scrollCheck = 0;
    const viewport = this.scroller.getBoundingClientRect();
    const visible: RopeEntry[] = [];
    const hidden: RopeEntry[] = [];
    // Batch every layout read before stepping or resetting any SVG attribute.
    for (const entry of this.entries) {
      const bounds = entry.element.getBoundingClientRect();
      if (bounds.bottom + 35 < viewport.top || bounds.top > viewport.bottom) hidden.push(entry);
      else visible.push(entry);
    }
    for (const entry of hidden) entry.rest();
    for (const entry of visible) entry.wake();
    if (visible.length && !this.frame) {
      this.previousScroll = this.scroller.scrollTop;
      this.previousTime = performance.now();
      this.frame = requestAnimationFrame(this.step);
    }
  };

  private readonly step = (time: number) => {
    const dt = Math.max(Math.min((time - this.previousTime) / 1000, 0.05), 1 / 240);
    this.previousTime = time;
    const position = this.scroller.scrollTop;
    // Scrolling down moves the content, and so the cups, up the screen.
    const raw = -(position - this.previousScroll) / dt;
    this.previousScroll = position;
    let anyActive = false;
    for (const entry of this.entries) {
      if (entry.active && entry.step(dt, raw)) anyActive = true;
    }
    this.frame = anyActive ? requestAnimationFrame(this.step) : 0;
  };

  private stop() {
    cancelAnimationFrame(this.frame);
    this.frame = 0;
    cancelAnimationFrame(this.scrollCheck);
    this.scrollCheck = 0;
  }

  private destroy() {
    this.stop();
    this.scroller.removeEventListener("scroll", this.onScroll);
    this.motion.removeEventListener("change", this.onMotionChange);
    ropeCoordinators.delete(this.scroller);
  }
}

const ropeCoordinators = new WeakMap<HTMLElement, RopeCoordinator>();

function registerRope(scroller: HTMLElement, entry: RopeEntry) {
  let coordinator = ropeCoordinators.get(scroller);
  if (!coordinator) {
    coordinator = new RopeCoordinator(scroller);
    ropeCoordinators.set(scroller, coordinator);
  }
  return coordinator.add(entry);
}

type RopeRestPose = {
  x: Float64Array;
  y: Float64Array;
  restTarget: number;
  restSource: number;
  path: string;
};

/** Bounded cache of settled reply-rope rest poses so Virtuoso remounts and scroll-off resets skip simulation. */
const SETTLED_ROPES = new Map<string, RopeRestPose>();
const SETTLED_ROPES_MAX = 256;

const DEFAULT_CONNECTION = {
  sourceX: 57,
  sourceY: 21,
  sourceR: 0,
  targetX: 0,
  height: 117,
  targetR: 0,
};

export const ReplyContext = memo(function ReplyContext({
  motionKey,
  reference,
  hidden,
  onOpen,
}: {
  motionKey: string;
  reference: ChatReplyReference;
  hidden: boolean;
  onOpen: (reference: ChatReplyReference) => void;
}) {
  const root = useRef<HTMLDivElement>(null);
  const excerpt = useRef<HTMLSpanElement>(null);
  const wire = useRef<SVGPathElement>(null);
  const sourceCup = useRef<SVGGElement>(null);
  const targetCup = useRef<SVGGElement>(null);
  const excerptId = useId();
  const [expanded, setExpanded] = useState(false);
  const [clipped, setClipped] = useState(false);
  const [connection, setConnection] = useState<typeof DEFAULT_CONNECTION | undefined>(undefined);
  const text =
    (reference.fullText ?? reference.text) ||
    (reference.hasAttachments ? attachmentsExcerpt(reference.attachments) : "Message");
  const canExpand = !reference.deleted && clipped;
  const Source = reference.deleted ? "div" : "button";
  useLayoutEffect(() => {
    const element = root.current!;
    let lastActionsTop = "";
    const update = () => {
      const parent = element.parentElement!;
      const bounds = element.getBoundingClientRect();
      const parentBounds = parent.getBoundingClientRect();
      const avatar = parent.querySelector<HTMLElement>(":scope > .chat-avatar");
      const target = avatar?.getBoundingClientRect();
      const sourceElement = element.querySelector<HTMLElement>(".chat-reply-avatar, .chat-reply-heading")!;
      const source = sourceElement.getBoundingClientRect();
      // The same context appears in the timeline, threads, pending rows and Pins.
      const actions = parent.querySelector<HTMLElement>(":scope > .chat-pin-marker")?.getBoundingClientRect() ?? target;
      const content = excerpt.current;
      const nextClipped = !!content && content.scrollHeight > parseFloat(getComputedStyle(content).lineHeight) * 3 + 1;
      const next = {
        sourceX: source.left - bounds.left,
        sourceY: source.top + source.height / 2 - bounds.top,
        // The avatars are solid: the rope drapes around them, never through.
        sourceR: sourceElement.classList.contains("chat-reply-avatar") ? source.width / 2 : 0,
        targetX: target ? target.left - bounds.left : 0,
        height: target ? target.top + target.height / 2 - bounds.top : bounds.height + 35,
        targetR: target ? target.width / 2 : 0,
      };
      const nextActionsTop = `${(actions?.top ?? bounds.bottom + 18) - parentBounds.top - 6}px`;
      if (nextActionsTop !== lastActionsTop) {
        lastActionsTop = nextActionsTop;
        parent.style.setProperty("--reply-actions-top", nextActionsTop);
      }
      setConnection((previous) =>
        previous &&
        previous.sourceX === next.sourceX &&
        previous.sourceY === next.sourceY &&
        previous.sourceR === next.sourceR &&
        previous.targetX === next.targetX &&
        previous.height === next.height &&
        previous.targetR === next.targetR
          ? previous
          : next,
      );
      setClipped(nextClipped);
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(element);
    observer.observe(element.parentElement!);
    return () => {
      observer.disconnect();
      element.parentElement?.style.removeProperty("--reply-actions-top");
    };
  }, [hidden, text]);
  const { sourceX, sourceY, sourceR, targetX, height, targetR } = connection ?? DEFAULT_CONNECTION;
  useLayoutEffect(() => {
    if (hidden || !connection) return;
    const element = root.current!;
    const scroller = element.closest<HTMLElement>(".chat-scroller, .chat-thread-messages, .chat-pins");
    // Seeded by the replying message, not its quoted source: even replies to the
    // same original hang, stretch and settle in their own way.
    const feel = ropeFeel(motionKey);
    // Both cup mouths stay on their avatars; the rope hangs from their backs.
    const sourceMouth = { x: sourceX, y: sourceY };
    const targetMouth = { x: targetX, y: height };
    const back = (mouth: Point, turn: number) => ({
      x: mouth.x - 12 * Math.cos(turn),
      y: mouth.y - 12 * Math.sin(turn),
    });
    const avatars = [
      { x: targetX + targetR, y: height, r: targetR + 1.5 },
      { x: sourceX + sourceR, y: sourceY, r: sourceR + 1.5 },
    ].filter((avatar) => avatar.r > 1.5);
    let sourceTurn = 0;
    let targetTurn = 0;
    const rope = createRope(back(targetMouth, 0), back(sourceMouth, 0), feel);
    const poseKey = `${motionKey}:${Math.round(sourceX * 2)}:${Math.round(sourceY * 2)}:${Math.round(sourceR * 2)}:${Math.round(targetX * 2)}:${Math.round(height * 2)}:${Math.round(targetR * 2)}`;
    let pose = SETTLED_ROPES.get(poseKey);
    if (pose) {
      // Refresh LRU recency and restore settled coordinates directly.
      SETTLED_ROPES.delete(poseKey);
      SETTLED_ROPES.set(poseKey, pose);
      rope.x.set(pose.x);
      rope.px.set(pose.x);
      rope.y.set(pose.y);
      rope.py.set(pose.y);
    } else {
      settleRope(rope, back(targetMouth, 0), back(sourceMouth, 0), avatars);
      pose = {
        x: rope.x.slice(),
        y: rope.y.slice(),
        restTarget: ropeAngle(rope, false),
        restSource: ropeAngle(rope, true),
        path: ropePath(rope),
      };
      if (SETTLED_ROPES.size >= SETTLED_ROPES_MAX) {
        SETTLED_ROPES.delete(SETTLED_ROPES.keys().next().value!);
      }
      SETTLED_ROPES.set(poseKey, pose);
    }
    const { restTarget, restSource } = pose;
    // A cup pivots on its mouth toward the rope's pull, a little and with lag.
    const pivot = (current: number, angle: number, rest: number) => {
      const away = Math.atan2(Math.sin(angle - rest), Math.cos(angle - rest));
      return current + (Math.max(-0.45, Math.min(0.45, away * 0.45)) - current) * 0.25;
    };
    let velocity = 0;
    let quiet = 0;
    const draw = (path = ropePath(rope)) => {
      wire.current?.setAttribute("d", path);
      sourceCup.current?.setAttribute(
        "transform",
        `translate(${sourceX} ${sourceY}) rotate(${(sourceTurn * 180) / Math.PI})`,
      );
      targetCup.current?.setAttribute(
        "transform",
        `translate(${targetX} ${height}) rotate(${(targetTurn * 180) / Math.PI})`,
      );
    };
    const rest = () => {
      velocity = 0;
      quiet = 0;
      sourceTurn = targetTurn = 0;
      rope.pending = 0;
      rope.x.set(pose.x);
      rope.px.set(pose.x);
      rope.y.set(pose.y);
      rope.py.set(pose.y);
      draw(pose.path);
    };
    const entry: RopeEntry = {
      element,
      active: false,
      wake() {
        quiet = 0;
        if (!entry.active) {
          velocity = 0;
          entry.active = true;
        }
      },
      rest() {
        if (entry.active) {
          entry.active = false;
          rest();
        }
      },
      step(dt: number, rawVelocity: number) {
        const previousVelocity = velocity;
        velocity += (rawVelocity - velocity) * (1 - Math.exp(-dt / 0.12));
        const acceleration = (velocity - previousVelocity) / dt;
        const moved = stepRope(rope, back(targetMouth, targetTurn), back(sourceMouth, sourceTurn), dt, avatars, {
          x: 0,
          y: acceleration,
        });
        targetTurn = pivot(targetTurn, ropeAngle(rope, false), restTarget);
        sourceTurn = pivot(sourceTurn, ropeAngle(rope, true), restSource);
        draw();
        quiet =
          moved < 0.003 && Math.abs(velocity) < 1 && Math.abs(sourceTurn) + Math.abs(targetTurn) < 0.002
            ? quiet + 1
            : 0;
        if (quiet > 20) entry.active = false;
        return entry.active;
      },
    };
    draw(pose.path);
    if (!scroller) return;
    return registerRope(scroller, entry);
  }, [connection, hidden, motionKey]);
  return (
    <div
      ref={root}
      className="chat-reply-context"
      data-expanded={expanded && !hidden}
      data-clipped={canExpand && !hidden}
    >
      {!hidden && (
        <svg
          className="chat-reply-connector"
          style={{ width: sourceX + 1, height }}
          viewBox={`0 0 ${sourceX + 1} ${height}`}
          aria-hidden="true"
        >
          <path ref={wire} className="chat-reply-line chat-reply-route" />
          <g ref={sourceCup} className="chat-reply-socket chat-reply-socket-source">
            <image href={socketArtwork} x="-14" y="-6" width="16" height="12" />
          </g>
          <g ref={targetCup} className="chat-reply-socket chat-reply-socket-target">
            <image href={socketArtwork} x="-14" y="-6" width="16" height="12" />
          </g>
        </svg>
      )}
      <div className="chat-reply-body">
        <Source
          type={reference.deleted ? undefined : "button"}
          className="chat-reply-source"
          onClick={reference.deleted ? undefined : () => onOpen(reference)}
          aria-label={
            reference.deleted
              ? undefined
              : hidden
                ? "View original blocked message"
                : `View original message from ${reference.author.name}`
          }
          aria-describedby={hidden ? undefined : excerptId}
        >
          <span className="chat-reply-heading">
            {hidden ? (
              <span>Blocked message</span>
            ) : (
              <>
                <span className="chat-reply-avatar">
                  <Avatar person={reference.author} name={reference.author.name} />
                </span>
                <strong>{reference.author.name}</strong>
                {reference.hasAttachments && <Paperclip size={13} aria-label="Has attachments" />}
              </>
            )}
            {!reference.deleted && <span className="chat-reply-view">View original</span>}
          </span>
          {!hidden && (
            <span
              ref={excerpt}
              id={excerptId}
              className={`chat-reply-excerpt${reference.deleted ? " chat-reply-excerpt-deleted" : ""}`}
            >
              {reference.deleted ? (
                "Original message was deleted."
              ) : (
                <QuotedText text={text} mentions={reference.mentions} />
              )}
            </span>
          )}
        </Source>
        <ReplyMediaShelf reference={reference} hidden={hidden} />
        {!hidden && canExpand && (
          <button
            type="button"
            className="chat-reply-expand"
            aria-expanded={expanded}
            aria-controls={excerptId}
            onClick={() => setExpanded(!expanded)}
          >
            {expanded ? "Show less" : "Show more"}
          </button>
        )}
      </div>
    </div>
  );
});

export function ReplyDraft({
  reference,
  hidden,
  onCancel,
}: {
  reference: ChatReplyReference;
  hidden: boolean;
  onCancel: () => void;
}) {
  const join = !hidden && isJoinReference(reference);
  const rawText = reference.fullText ?? reference.text;
  const fallback = reference.hasAttachments ? attachmentsExcerpt(reference.attachments) : "Message";
  const hasRichShelf =
    !hidden &&
    !reference.deleted &&
    ((reference.attachments ?? []).some(isChatAttachment) ||
      !!gifOf({ gif: reference.gif }) ||
      embedsFrom(reference.embeds).length > 0);
  // Show typed text, voice transcript/status fallback, or a plain fallback when there is no media shelf.
  const showExcerpt = !hidden && !join && (!!rawText || !hasRichShelf || !!fallback);
  return (
    <div className="chat-reply-draft" role="status" data-join={join || undefined}>
      <div className="chat-reply-draft-head">
        <Reply size={14} strokeWidth={2.5} className="chat-reply-arrow" aria-hidden="true" />
        {!hidden && (
          <span className="chat-reply-avatar">
            <Avatar person={reference.author} name={reference.author.name} />
          </span>
        )}
        <span className="chat-reply-draft-heading">
          {join ? (
            <>
              <strong>{reference.author.name}</strong>{" "}
              <span className="chat-reply-draft-inline-text">{rawText || "joined the space."}</span>
            </>
          ) : (
            <>
              Replying to <strong>{hidden ? "blocked message" : reference.author.name}</strong>
            </>
          )}
        </span>
        <button
          type="button"
          className="chat-reply-draft-cancel"
          aria-label="Cancel reply"
          title="Cancel reply"
          onClick={onCancel}
        >
          <X size={15} />
        </button>
      </div>
      {showExcerpt && (
        <span className="chat-reply-draft-excerpt">
          {rawText ? <QuotedText text={rawText} mentions={reference.mentions} /> : fallback}
        </span>
      )}
      <ReplyMediaShelf reference={reference} hidden={hidden} />
    </div>
  );
}
