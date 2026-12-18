import { memo } from "react";
import { Forward } from "lucide-react";
import Avatar from "../components/Avatar";
import { MessageText } from "./MessageRow.tsx";
import ReactionEmoji from "./ReactionEmoji.tsx";
import { reactionLabel } from "./custom-emoji.ts";
import { fullTimestamp } from "./dates.ts";
import { attachmentsOf, type ChatMessage } from "./types.ts";
import { MessageAttachments } from "./Attachments.tsx";
import MessageGif from "./MessageGif.tsx";
import type { ViewAttachment } from "./MediaViewer.tsx";

export { forwardedConversation, type ForwardedConversation, type ForwardTarget } from "./forwarding-api.ts";

export function OriginalMessage({ message, onView }: { message: ChatMessage; onView?: ViewAttachment }) {
  return (
    <article className="chat-forward-original">
      <header>
        <span className="chat-avatar">
          <Avatar person={message.author} name={message.author.name} />
        </span>
        <strong>{message.author.name}</strong>
        {message.editedAt && <small title={`Edited ${fullTimestamp(message.editedAt)}`}>edited</small>}
      </header>
      {message.content.text && (
        <div className="chat-message-text">
          <MessageText text={message.content.text} mentions={message.content.mentions} />
        </div>
      )}
      <MessageGif content={message.content} />
      <MessageAttachments attachments={attachmentsOf(message)} onView={onView} />
      {!!message.reactions?.length && (
        <div className="chat-forward-reactions" aria-label="Original reactions">
          {message.reactions.map(({ emoji, authorIds, custom }) => (
            <span
              key={emoji}
              aria-label={`${reactionLabel(emoji, custom)}, ${authorIds.length} ${authorIds.length === 1 ? "reaction" : "reactions"}`}
            >
              <ReactionEmoji emoji={emoji} custom={custom} size={18} />
              <span>{authorIds.length}</span>
            </span>
          ))}
        </div>
      )}
    </article>
  );
}

export const ForwardCard = memo(function ForwardCard({
  message,
  onOpen,
  onView,
}: {
  message: ChatMessage;
  onOpen: (anchor: HTMLElement) => void;
  onView?: ViewAttachment;
}) {
  if (!message.forward) return null;
  const original = message.forward.message;
  return (
    <div className="chat-forward-card">
      <small className="chat-forward-label">
        <Forward size={12} aria-hidden="true" />
        Forwarded
      </small>
      {original ? (
        <>
          <OriginalMessage message={original} onView={onView} />
          <button type="button" onClick={(event) => onOpen(event.currentTarget)}>
            {original.thread?.replyCount
              ? `${original.thread.replyCount} ${original.thread.replyCount === 1 ? "reply" : "replies"} · `
              : ""}
            View conversation
          </button>
        </>
      ) : (
        <p className="chat-forward-unavailable">Original conversation unavailable.</p>
      )}
    </div>
  );
});
