import { lazy, useCallback, useContext, useEffect, useRef, useState } from "react";
import { LazyBoundary } from "../components/LazyBoundary.tsx";
import { useReducedMotion } from "../components/Picture.tsx";
import GifImage from "./GifImage.tsx";
import { gifLabel, gifOf, type ChatGif } from "./klipy.ts";
import { MediaPreviewContext } from "./MediaPreviewContext.ts";
import { useMediaContextMenu } from "./MediaContextMenu.tsx";
import type { ChatAttachment } from "./types.ts";

const MediaViewer = lazy(() => import("./MediaViewer.tsx"));

/** Longer-edge caps: GIFs share the inline media size, stickers stay small. */
const GIF_EDGE = 300;
const STICKER_EDGE = 160;

/**
 * A message's KLIPY GIF or sticker, loaded straight from KLIPY as its terms
 * require. GIFs prefer the silent looping MP4; stickers keep WebP for their
 * transparency. Reduced motion shows KLIPY's still (or the first frame).
 */
export default function MessageGif({ content }: { content: { gif?: unknown } }) {
  const gif = gifOf(content);
  if (!gif) return null;
  return <MessageGifBody gif={gif} />;
}

function MessageGifBody({ gif }: { gif: ChatGif }) {
  const video = useRef<HTMLVideoElement>(null);
  const preview = useContext(MediaPreviewContext);
  const [failed, setFailed] = useState(false);
  const [videoFailed, setVideoFailed] = useState(false);
  const [anchor, setAnchor] = useState<HTMLElement>();
  const close = useCallback(() => setAnchor(undefined), []);
  const mediaMenu = useMediaContextMenu();
  const reduced = useReducedMotion();
  const still = reduced || preview;
  useEffect(() => {
    const element = video.current;
    if (!element) return;
    element.muted = true;
    let visible = true;
    const apply = () => {
      if (still || anchor || document.hidden || !visible) element.pause();
      else void element.play().catch(() => undefined);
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
      observer.observe(element);
    }
    apply();
    document.addEventListener("visibilitychange", apply);
    return () => {
      observer?.disconnect();
      document.removeEventListener("visibilitychange", apply);
    };
  }, [still, gif.mp4, anchor]);
  const label = gifLabel(gif);
  const edge = gif.kind === "sticker" ? STICKER_EDGE : GIF_EDGE;
  const scale = Math.min(1, edge / Math.max(gif.width, gif.height));
  const size = { width: Math.round(gif.width * scale), aspectRatio: `${gif.width} / ${gif.height}` };
  if (failed)
    return (
      <div className="chat-message-gif chat-message-gif-failed" style={size}>
        GIF unavailable
      </div>
    );
  const image = gif.kind === "sticker" ? (gif.webp ?? gif.gif) : (gif.gif ?? gif.webp);
  const useVideo = gif.kind === "gif" && !!gif.mp4 && !videoFailed;
  const attachment: ChatAttachment = {
    id: `klipy:${gif.slug}`,
    kind: useVideo ? "video" : "image",
    contentType: useVideo ? "video/mp4" : "image/*",
    name: label,
    size: 0,
    width: gif.width,
    height: gif.height,
    url: useVideo ? gif.mp4 : image,
    previewUrl: gif.still,
    animated: true,
  };
  return (
    <>
      <button
        type="button"
        className="chat-message-gif"
        data-kind={gif.kind}
        style={size}
        title={gif.title || undefined}
        aria-label={`Open ${label} in viewer`}
        aria-haspopup="dialog"
        disabled={preview}
        onClick={(event) => setAnchor(event.currentTarget)}
        onContextMenu={(event) => {
          if (preview || !attachment.url) return;
          mediaMenu.open(event, {
            kind: attachment.kind === "video" ? "video" : "image",
            url: attachment.url,
            name: attachment.name,
          });
        }}
      >
        {still && gif.still ? (
          <img
            src={gif.still}
            alt={label}
            loading="lazy"
            decoding="async"
            referrerPolicy="origin"
            onError={() => setFailed(true)}
          />
        ) : useVideo ? (
          <video
            ref={video}
            src={gif.mp4}
            poster={gif.still}
            muted
            loop
            playsInline
            autoPlay={!still && !anchor}
            preload="metadata"
            aria-label={label}
            onError={() => setVideoFailed(true)}
          />
        ) : (
          <GifImage
            src={image}
            alt={label}
            loading="lazy"
            decoding="async"
            referrerPolicy="origin"
            onError={() => setFailed(true)}
          />
        )}
      </button>
      {anchor && (
        <LazyBoundary resetKey={attachment.id}>
          <MediaViewer attachments={[attachment]} attachmentId={attachment.id} anchor={anchor} onClose={close} />
        </LazyBoundary>
      )}
      {mediaMenu.node}
    </>
  );
}
