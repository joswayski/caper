import { EyeOff, File, Mic, Paperclip, X } from "lucide-react";
import { Reply } from "../../../../shared/message-icons.ts";
import { useId, useLayoutEffect, useRef, useState } from "react";
import socketArtwork from "../../../../shared/reply-socket.svg";
import Avatar from "../components/Avatar";
import { gifOf } from "./klipy.ts";
import {
  attachmentsOf,
  isChatAttachment,
  type ChatAttachment,
  type ChatMessage,
  type ChatReplyReference,
} from "./types.ts";
import { attachmentLabel, attachmentsExcerpt, isVoiceAttachment } from "./voice.ts";
import { mentionSegments } from "./mentions.ts";
import { createRope, ropeAngle, ropeFeel, ropePath, settleRope, stepRope, type Point } from "./rope.ts";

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

function ReplyThumbnail({ file }: { file: ChatAttachment }) {
  const [failed, setFailed] = useState(false);
  const concealed = file.spoiler || file.unavailable || (file.status && file.status !== "ready");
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
  return (
    <span className="chat-reply-thumbnail" title={label}>
      {source && !failed ? (
        <img src={source} alt={label} loading="lazy" onError={() => setFailed(true)} />
      ) : file.spoiler ? (
        <EyeOff size={18} aria-label={label} />
      ) : isVoiceAttachment(file) ? (
        <Mic size={18} aria-label={label} />
      ) : (
        <File size={18} aria-label={label} />
      )}
    </span>
  );
}

export function ReplyContext({
  motionKey,
  reference,
  hidden,
  onOpen,
}: {
  motionKey: string;
  reference: ChatReplyReference;
  hidden: boolean;
  onOpen: () => void;
}) {
  const root = useRef<HTMLDivElement>(null);
  const excerpt = useRef<HTMLSpanElement>(null);
  const wire = useRef<SVGPathElement>(null);
  const sourceCup = useRef<SVGGElement>(null);
  const targetCup = useRef<SVGGElement>(null);
  const excerptId = useId();
  const [expanded, setExpanded] = useState(false);
  const [clipped, setClipped] = useState(false);
  const [connection, setConnection] = useState({
    sourceX: 57,
    sourceY: 21,
    sourceR: 0,
    targetX: 0,
    height: 117,
    targetR: 0,
  });
  const text =
    (reference.fullText ?? reference.text) ||
    (reference.hasAttachments ? attachmentsExcerpt(reference.attachments) : "Message");
  const files = hidden || reference.deleted ? [] : (reference.attachments ?? []).filter(isChatAttachment);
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
  const { sourceX, sourceY, sourceR, targetX, height, targetR } = connection;
  useLayoutEffect(() => {
    if (hidden) return;
    const element = root.current!;
    const scroller = element.closest<HTMLElement>(".chat-scroller, .chat-thread-messages, .chat-pins");
    const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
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
    settleRope(rope, back(targetMouth, 0), back(sourceMouth, 0), avatars);
    const restTarget = ropeAngle(rope, false);
    const restSource = ropeAngle(rope, true);
    // A cup pivots on its mouth toward the rope's pull, a little and with lag.
    const pivot = (current: number, angle: number, rest: number) => {
      const away = Math.atan2(Math.sin(angle - rest), Math.cos(angle - rest));
      return current + (Math.max(-0.45, Math.min(0.45, away * 0.45)) - current) * 0.25;
    };
    let frame = 0;
    let scrollCheck = 0;
    let previousTime = 0;
    let previousScroll = scroller?.scrollTop ?? 0;
    // Content velocity on screen (px/s, smoothed: wheel ticks arrive as steps,
    // not as motion) and the acceleration the rope feels from it.
    let velocity = 0;
    let quiet = 0;
    const draw = () => {
      wire.current!.setAttribute("d", ropePath(rope));
      sourceCup.current!.setAttribute(
        "transform",
        `translate(${sourceX} ${sourceY}) rotate(${(sourceTurn * 180) / Math.PI})`,
      );
      targetCup.current!.setAttribute(
        "transform",
        `translate(${targetX} ${height}) rotate(${(targetTurn * 180) / Math.PI})`,
      );
    };
    const stop = () => {
      cancelAnimationFrame(frame);
      frame = 0;
      cancelAnimationFrame(scrollCheck);
      scrollCheck = 0;
    };
    const rest = () => {
      stop();
      sourceTurn = targetTurn = 0;
      settleRope(rope, back(targetMouth, 0), back(sourceMouth, 0), avatars);
      draw();
    };
    const step = (time: number) => {
      const dt = Math.max(Math.min((time - previousTime) / 1000, 0.05), 1 / 240);
      previousTime = time;
      const position = scroller?.scrollTop ?? previousScroll;
      // Scrolling down moves the content, and so the cups, up the screen.
      const raw = -(position - previousScroll) / dt;
      previousScroll = position;
      const previousVelocity = velocity;
      velocity += (raw - velocity) * (1 - Math.exp(-dt / 0.12));
      // Only a change of speed is felt, as real inertia; each thread caps what it
      // feels below its own weight, so a hard stop gives a small bounce, not a float.
      const acceleration = (velocity - previousVelocity) / dt;
      const moved = stepRope(rope, back(targetMouth, targetTurn), back(sourceMouth, sourceTurn), dt, avatars, {
        x: 0,
        y: acceleration,
      });
      targetTurn = pivot(targetTurn, ropeAngle(rope, false), restTarget);
      sourceTurn = pivot(sourceTurn, ropeAngle(rope, true), restSource);
      draw();
      quiet =
        moved < 0.003 && Math.abs(velocity) < 1 && Math.abs(sourceTurn) + Math.abs(targetTurn) < 0.002 ? quiet + 1 : 0;
      frame = quiet > 20 ? 0 : requestAnimationFrame(step);
    };
    const checkScroll = () => {
      scrollCheck = 0;
      const bounds = element.getBoundingClientRect();
      const viewport = scroller!.getBoundingClientRect();
      if (motion.matches || bounds.bottom + 35 < viewport.top || bounds.top > viewport.bottom) {
        if (frame) rest();
        return;
      }
      quiet = 0;
      if (!frame) {
        // Each frame samples the scroll position itself; restart from here.
        previousScroll = scroller!.scrollTop;
        velocity = 0;
        previousTime = performance.now();
        frame = requestAnimationFrame(step);
      }
    };
    const scroll = () => {
      if (motion.matches) {
        if (frame) rest();
        return;
      }
      scrollCheck ||= requestAnimationFrame(checkScroll);
    };
    draw();
    scroller?.addEventListener("scroll", scroll, { passive: true });
    motion.addEventListener("change", rest);
    return () => {
      stop();
      scroller?.removeEventListener("scroll", scroll);
      motion.removeEventListener("change", rest);
    };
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
          onClick={reference.deleted ? undefined : onOpen}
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
          {!!files.length && (
            <span className="chat-reply-attachments" aria-label="Original message attachments">
              {files.slice(0, 3).map((file) => (
                <ReplyThumbnail key={file.id} file={file} />
              ))}
              {files.length > 3 && <span className="chat-reply-thumbnail">+{files.length - 3}</span>}
            </span>
          )}
        </Source>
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
}

export function ReplyDraft({
  reference,
  hidden,
  onCancel,
}: {
  reference: ChatReplyReference;
  hidden: boolean;
  onCancel: () => void;
}) {
  return (
    <div className="chat-reply-draft" role="status">
      <Reply size={14} aria-hidden="true" />
      <div className="chat-reply-draft-content">
        <span className="chat-reply-draft-heading">
          Replying to <strong>{hidden ? "blocked message" : reference.author.name}</strong>
        </span>
        {!hidden && (
          <span className="chat-reply-draft-excerpt">
            {(reference.fullText ?? reference.text) ? (
              <QuotedText text={reference.fullText ?? reference.text} mentions={reference.mentions} />
            ) : reference.hasAttachments ? (
              attachmentsExcerpt(reference.attachments)
            ) : (
              "Message"
            )}
          </span>
        )}
      </div>
      <button type="button" aria-label="Cancel reply" title="Cancel reply" onClick={onCancel}>
        <X size={16} />
      </button>
    </div>
  );
}
