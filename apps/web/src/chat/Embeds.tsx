import { Play } from "lucide-react";
import { memo, useEffect, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import { useReducedMotion } from "../components/Picture.tsx";
import { dateFormatter } from "./dates.ts";
import LinkedText from "./LinkedText.tsx";
import { useMediaContextMenu, type MediaMenuTarget } from "./MediaContextMenu.tsx";
import type { ChatEmbed, EmbedBlock } from "./embeds.ts";

const MAX_WIDTH = 400;
const MAX_HEIGHT = 300;
const LINK = { target: "_blank", rel: "noopener noreferrer nofollow ugc" } as const;

/** Display size that reserves layout space before media loads; media of
 * unknown size gets the full width at 16:9. */
export function fit(width?: number, height?: number) {
  if (!width || !height) return { width: MAX_WIDTH, aspectRatio: "16 / 9" };
  const scale = Math.min(1, MAX_WIDTH / width, MAX_HEIGHT / height);
  return { width: Math.round(width * scale), aspectRatio: `${width} / ${height}` };
}

/** Each provider's own player, loaded only after Play. The browser keeps it in
 * its own origin and process; it gets no access to Caper. */
export function playerUrl(block: Extract<EmbedBlock, { type: "player" }>, host: string) {
  const id = encodeURIComponent(block.id);
  if (block.provider === "youtube") {
    const start = block.start ? `&start=${Math.floor(block.start)}` : "";
    return `https://www.youtube-nocookie.com/embed/${id}?autoplay=1&playsinline=1${start}`;
  }
  if (block.provider === "vimeo") return `https://player.vimeo.com/video/${id}?autoplay=1`;
  const [kind, value = ""] = block.id.split(":");
  const target = encodeURIComponent(value);
  const parent = `parent=${encodeURIComponent(host)}&autoplay=true`;
  if (kind === "clip") return `https://clips.twitch.tv/embed?clip=${target}&${parent}`;
  if (kind === "video") return `https://player.twitch.tv/?video=v${target}&${parent}`;
  return `https://player.twitch.tv/?channel=${target}&${parent}`;
}

/** A player shows only black until its own script loads (YouTube's is over
 * half a megabyte), so after Play the poster stays over it, with a spinner in
 * place of Play, until its frame has loaded. */
function Player({ block, title }: { block: Extract<EmbedBlock, { type: "player" }>; title: string }) {
  const [state, setState] = useState<"poster" | "loading" | "playing">("poster");
  const size = fit(block.width, block.height);
  return (
    <div className="chat-embed-media chat-embed-player" style={size}>
      {state !== "poster" && (
        <iframe
          src={playerUrl(block, location.hostname)}
          title={title}
          allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
          allowFullScreen
          referrerPolicy="strict-origin-when-cross-origin"
          sandbox="allow-scripts allow-same-origin allow-presentation allow-popups allow-popups-to-escape-sandbox"
          onLoad={() => setState("playing")}
        />
      )}
      {state !== "playing" && (
        <button
          type="button"
          onClick={() => setState("loading")}
          disabled={state === "loading"}
          aria-label={state === "loading" ? `Loading ${title}` : `Play ${title}`}
        >
          {block.poster && (
            <img src={block.poster} alt="" loading="lazy" decoding="async" referrerPolicy="no-referrer" />
          )}
          <span className="chat-embed-play" aria-hidden="true">
            {state === "loading" ? <span className="chat-spinner" /> : <Play size={22} fill="currentColor" />}
          </span>
        </button>
      )}
    </div>
  );
}

function LoopingEmbedVideo({
  block,
  title,
  onContextMenu,
}: {
  block: Extract<EmbedBlock, { type: "video" }>;
  title: string;
  onContextMenu?: (event: ReactMouseEvent, target: MediaMenuTarget) => void;
}) {
  const ref = useRef<HTMLVideoElement>(null);
  const still = useReducedMotion();
  const size = fit(block.width, block.height);
  useEffect(() => {
    const video = ref.current;
    if (!video) return;
    video.muted = true;
    let visible = true;
    const apply = () => {
      if (still || document.hidden || !visible) video.pause();
      else void video.play().catch(() => undefined);
    };
    let observer: IntersectionObserver | undefined;
    if (typeof IntersectionObserver !== "undefined") {
      observer = new IntersectionObserver(
        (entries) => {
          visible = entries.some((entry) => entry.isIntersecting);
          apply();
        },
        { threshold: 0.01 },
      );
      observer.observe(video);
    }
    apply();
    document.addEventListener("visibilitychange", apply);
    return () => {
      observer?.disconnect();
      document.removeEventListener("visibilitychange", apply);
    };
  }, [block.url, still]);
  return (
    <div
      className="chat-embed-media"
      style={size}
      onContextMenu={(event) => onContextMenu?.(event, { kind: "video", url: block.url, name: title })}
    >
      <video
        ref={ref}
        src={block.url}
        poster={block.poster}
        autoPlay={!still}
        controls={still}
        loop
        muted
        playsInline
        preload="metadata"
        aria-label={title}
      />
    </div>
  );
}

function Video({
  block,
  title,
  onContextMenu,
}: {
  block: Extract<EmbedBlock, { type: "video" }>;
  title: string;
  onContextMenu?: (event: ReactMouseEvent, target: MediaMenuTarget) => void;
}) {
  if (block.gif) return <LoopingEmbedVideo block={block} title={title} onContextMenu={onContextMenu} />;
  const size = fit(block.width, block.height);
  return (
    <div
      className="chat-embed-media"
      style={size}
      onContextMenu={(event) => onContextMenu?.(event, { kind: "video", url: block.url, name: title })}
    >
      <video src={block.url} poster={block.poster} controls playsInline preload="none" aria-label={title} />
    </div>
  );
}

function footerTime(timestamp?: string) {
  if (!timestamp) return null;
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) return null;
  return (
    <time dateTime={date.toISOString()} suppressHydrationWarning>
      {dateFormatter({ dateStyle: "medium" }).format(date)}
    </time>
  );
}

function EmbedCard({
  embed,
  arrive,
  onContextMenu,
}: {
  embed: ChatEmbed;
  arrive: boolean;
  onContextMenu?: (event: ReactMouseEvent, target: MediaMenuTarget) => void;
}) {
  const heading =
    embed.blocks.find((block) => block.type === "title")?.text ??
    embed.blocks.find((block) => block.type === "author")?.name ??
    embed.site.name;
  const thumbnail = embed.blocks.find(
    (block): block is Extract<EmbedBlock, { type: "images" }> => block.type === "images" && !!block.thumbnail,
  );
  const body = embed.blocks.map((block, index) => {
    switch (block.type) {
      case "author":
        return (
          <div key={index} className="chat-embed-author">
            {block.icon && <img src={block.icon} alt="" loading="lazy" decoding="async" referrerPolicy="no-referrer" />}
            {block.url ? (
              <a href={block.url} {...LINK}>
                <strong>{block.name}</strong>
                {block.handle && <span>{block.handle}</span>}
              </a>
            ) : (
              <span>
                <strong>{block.name}</strong>
                {block.handle && <span>{block.handle}</span>}
              </span>
            )}
          </div>
        );
      case "title":
        return (
          <p key={index} className="chat-embed-title">
            {block.url ? (
              <a href={block.url} {...LINK}>
                {block.text}
              </a>
            ) : (
              block.text
            )}
          </p>
        );
      case "text":
        return (
          <p key={index} className="chat-embed-text">
            <LinkedText text={block.text} />
          </p>
        );
      case "images":
        if (block.thumbnail) return null;
        return (
          <div key={index} className="chat-embed-images" data-count={block.items.length}>
            {block.items.map((image, item) => (
              <a
                key={item}
                href={image.url}
                {...LINK}
                className="chat-embed-media"
                style={block.items.length === 1 ? fit(image.width, image.height) : undefined}
                onContextMenu={(event) =>
                  onContextMenu?.(event, { kind: "image", url: image.url, name: image.alt || heading })
                }
              >
                <img
                  src={image.url}
                  alt={image.alt ?? ""}
                  loading="lazy"
                  decoding="async"
                  referrerPolicy="no-referrer"
                />
              </a>
            ))}
          </div>
        );
      case "video":
        return <Video key={index} block={block} title={heading} onContextMenu={onContextMenu} />;
      case "player":
        return <Player key={index} block={block} title={heading} />;
      case "footer":
        return (
          <p key={index} className="chat-embed-footer">
            {block.text}
            {block.text && block.timestamp && " · "}
            {footerTime(block.timestamp)}
          </p>
        );
      default:
        return null;
    }
  });
  return (
    <article className="chat-embed" data-arrive={arrive || undefined} aria-label={`${embed.site.name}: ${heading}`}>
      <div className="chat-embed-body">
        <a className="chat-embed-site" href={embed.url} {...LINK}>
          {embed.site.name}
          {embed.site.name !== embed.site.domain && <span>{embed.site.domain}</span>}
        </a>
        {body}
      </div>
      {thumbnail && (
        <a
          className="chat-embed-thumbnail"
          href={embed.url}
          {...LINK}
          onContextMenu={(event) =>
            onContextMenu?.(event, {
              kind: "image",
              url: thumbnail.items[0].url,
              name: thumbnail.items[0].alt || heading,
            })
          }
        >
          <img
            src={thumbnail.items[0].url}
            alt={thumbnail.items[0].alt ?? ""}
            loading="lazy"
            decoding="async"
            referrerPolicy="no-referrer"
          />
        </a>
      )}
    </article>
  );
}

/** The draft's compact card inside the composer: thumbnail, site, title and
 * the first line of text, with × to send the message without previews. */
export function DraftEmbed({ embed, onRemove }: { embed: ChatEmbed; onRemove: () => void }) {
  const find = <T extends EmbedBlock["type"]>(type: T) =>
    embed.blocks.find((block): block is Extract<EmbedBlock, { type: T }> => block.type === type);
  const images = embed.blocks.filter((block) => block.type === "images");
  const author = find("author");
  const media = find("player") ?? find("video");
  const image = (images.find((block) => block.thumbnail) ?? images[0])?.items[0]?.url ?? media?.poster ?? author?.icon;
  const title = find("title")?.text ?? author?.name ?? embed.site.name;
  const text = find("text")?.text;
  return (
    <div className="chat-draft-embed" aria-label={`Link preview: ${embed.site.name}: ${title}`} role="group">
      {image && <img src={image} alt="" decoding="async" referrerPolicy="no-referrer" />}
      <div>
        <p className="chat-draft-embed-site">
          {embed.site.name}
          {embed.site.name !== embed.site.domain && <span>{embed.site.domain}</span>}
        </p>
        <p className="chat-draft-embed-title">{title}</p>
        {text && <p className="chat-draft-embed-text">{text}</p>}
      </div>
      <button
        type="button"
        className="chat-embed-remove"
        onClick={onRemove}
        aria-label="Remove link preview"
        title="Remove preview"
      >
        ×
      </button>
    </div>
  );
}

const EMPTY_URLS: ReadonlySet<string> = new Set();

function MessageEmbedsBody({ embeds, initiallyEmpty }: { embeds: ChatEmbed[]; initiallyEmpty: boolean }) {
  const [initial] = useState<ReadonlySet<string>>(() =>
    initiallyEmpty ? EMPTY_URLS : new Set(embeds.map((embed) => embed.url)),
  );
  const mediaMenu = useMediaContextMenu();
  return (
    // The row opens message actions on click; playing or following a card only does that.
    <div className="chat-embeds" onClick={(event) => event.stopPropagation()}>
      {embeds.map((embed) => (
        <EmbedCard key={embed.url} embed={embed} arrive={!initial.has(embed.url)} onContextMenu={mediaMenu.open} />
      ))}
      {mediaMenu.node}
    </div>
  );
}

/** A message's link preview cards, drawn from blocks; unknown blocks are skipped.
 * Cards the row had when it was first drawn (history, a row scrolled back into
 * view, a send that carried its composer card) appear in place; cards that load
 * while it is on screen fade in. */
export const MessageEmbeds = memo(function MessageEmbeds({ embeds }: { embeds: ChatEmbed[] }) {
  const hadEmbedsOnMount = useRef(embeds.length > 0);
  if (!embeds.length) return null;
  return <MessageEmbedsBody embeds={embeds} initiallyEmpty={!hadEmbedsOnMount.current} />;
});
