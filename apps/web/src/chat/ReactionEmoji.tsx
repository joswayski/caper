import { useState } from "react";
import Picture from "../components/Picture.tsx";
import { pictureSource } from "../account/pictures.ts";
import { emojiAsset, emojiCode } from "./emoji.ts";
import { isCustomKey, reactionLabel, type CustomEmoji } from "./custom-emoji.ts";

/**
 * A reaction's emoji at `size` px: Twemoji artwork, or a space's custom emoji
 * (animated like profile pictures, a still frame under reduced motion). A
 * custom emoji shows its `:name:` until its picture loads, and if it can't.
 */
export default function ReactionEmoji({
  emoji,
  custom,
  size,
  alt = "",
  lazy,
}: {
  emoji: string;
  custom?: CustomEmoji;
  size: number;
  /** Accessible text; empty when a surrounding label already names the emoji. */
  alt?: string;
  lazy?: boolean;
}) {
  const [failed, setFailed] = useState(false);
  if (!isCustomKey(emoji))
    return (
      <img
        src={emojiAsset(emojiCode(emoji))}
        width={size}
        height={size}
        alt={alt}
        loading={lazy ? "lazy" : undefined}
        decoding="async"
      />
    );
  const label = reactionLabel(emoji, custom);
  const source = custom && pictureSource(custom.emojiAsset, custom.emojiUrl);
  if (!source || failed)
    return (
      <span
        className="chat-custom-emoji-name"
        role={alt ? "img" : undefined}
        aria-label={alt || undefined}
        aria-hidden={alt ? undefined : true}
      >
        {label}
      </span>
    );
  return (
    <span
      className="chat-custom-emoji"
      style={{ width: size, height: size }}
      role={alt ? "img" : undefined}
      aria-label={alt || undefined}
      aria-hidden={alt ? undefined : true}
      title={alt ? label : undefined}
    >
      <Picture
        asset={custom.emojiAsset}
        url={custom.emojiUrl}
        className="caper-emoji"
        onFailed={() => setFailed(true)}
      />
    </span>
  );
}
