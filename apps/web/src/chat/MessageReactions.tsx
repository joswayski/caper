import { useEffect, useRef, useState } from "react";
import { SmilePlus } from "lucide-react";
import {
  autoUpdate,
  flip,
  FloatingPortal,
  offset,
  shift,
  useDismiss,
  useFloating,
  useFocus,
  useHover,
  useInteractions,
  useRole,
} from "@floating-ui/react";
import type { ChatMessage, ChatReaction } from "./types.ts";
import ReactionEmoji from "./ReactionEmoji.tsx";
import { customOf, reactionLabel } from "./custom-emoji.ts";
import {
  cachedReactors,
  emojiLabel,
  emojiName,
  fallbackSummary,
  loadReactors,
  reactionPeople,
  reactionSummary,
  type ReactionList,
} from "./reactors.ts";

export interface ReactionSave {
  emoji: string;
  active: boolean;
  error?: string;
}

const HOLD_MS = 500;

function ReactionChip({
  message,
  reaction,
  channelId,
  authorId,
  canReact,
  onReact,
  onShowReactors,
}: {
  message: ChatMessage;
  reaction: ChatReaction;
  channelId?: string;
  authorId?: string;
  canReact: boolean;
  onReact: (messageId: string, emoji: string, active: boolean) => Promise<void>;
  onShowReactors: (emoji: string, anchor: HTMLElement) => void;
}) {
  const { emoji, authorIds } = reaction;
  const mine = !!authorId && authorIds.includes(authorId);
  const [open, setOpen] = useState(false);
  const [name, setName] = useState<string>();
  const [list, setList] = useState<ReactionList>();
  const custom = customOf(reaction);
  // A custom emoji's name comes with it; a standard one's loads from the catalog.
  const label = custom ? reactionLabel(emoji, custom) : emojiLabel(emoji, name);
  const summary = open
    ? (() => {
        const people = reactionPeople(
          reaction,
          authorId,
          (channelId ? cachedReactors(channelId, message.id, message.reactionSeq) : undefined) ?? list,
        );
        return people ? reactionSummary(people, authorId, label) : fallbackSummary(reaction, authorId, label);
      })()
    : undefined;
  const hold = useRef<{ timer: ReturnType<typeof setTimeout>; x: number; y: number }>(undefined);
  const held = useRef(false);
  const { refs, floatingStyles, context } = useFloating({
    open,
    onOpenChange: setOpen,
    placement: "top",
    strategy: "fixed",
    middleware: [offset(8), flip(), shift({ padding: 12 })],
    whileElementsMounted: autoUpdate,
  });
  // Mouse hover and keyboard focus only; touch uses press-and-hold instead.
  const { getReferenceProps, getFloatingProps } = useInteractions([
    useHover(context, { delay: { open: 400, close: 0 }, mouseOnly: true }),
    useFocus(context, { visibleOnly: true }),
    useDismiss(context),
    useRole(context, { role: "tooltip" }),
  ]);

  useEffect(() => {
    if (!open) return;
    let active = true;
    if (!custom)
      void emojiName(emoji).then((found) => {
        if (active) setName(found);
      });
    if (channelId) {
      loadReactors(channelId, message.id, message.reactionSeq).then(
        (loaded) => {
          if (active) setList(loaded);
        },
        () => {},
      );
    }
    return () => {
      active = false;
    };
  }, [open, emoji, custom, channelId, message.id, message.reactionSeq]);

  const cancelHold = () => {
    clearTimeout(hold.current?.timer);
    hold.current = undefined;
  };
  // A chip removed live mid-hold must not open reactors for a detached anchor.
  useEffect(() => () => clearTimeout(hold.current?.timer), []);
  const show = (anchor: HTMLElement) => {
    setOpen(false);
    onShowReactors(emoji, anchor);
  };

  return (
    <>
      <button
        type="button"
        ref={refs.setReference}
        className="chat-reaction"
        aria-pressed={mine}
        aria-disabled={!canReact}
        aria-label={`${reactionLabel(emoji, custom)}, ${authorIds.length} ${authorIds.length === 1 ? "reaction" : "reactions"}${mine ? ", including you" : ""}`}
        aria-description="Press and hold, or right-click, to see who reacted"
        {...getReferenceProps({
          onClick: () => {
            if (held.current) {
              held.current = false;
              return;
            }
            if (canReact) void onReact(message.id, emoji, !mine);
          },
          onPointerDown: (event) => {
            cancelHold();
            held.current = false;
            if (event.pointerType === "mouse" || !event.isPrimary) return;
            const anchor = event.currentTarget as HTMLElement;
            hold.current = {
              x: event.clientX,
              y: event.clientY,
              timer: setTimeout(() => {
                held.current = true;
                show(anchor);
              }, HOLD_MS),
            };
          },
          onPointerMove: (event) => {
            const current = hold.current;
            if (current && Math.hypot(event.clientX - current.x, event.clientY - current.y) > 10) cancelHold();
          },
          onPointerUp: cancelHold,
          onPointerCancel: cancelHold,
          onContextMenu: (event) => {
            // Right-click with a mouse; some touch browsers also send this on hold.
            event.preventDefault();
            if (held.current) return;
            cancelHold();
            show(event.currentTarget as HTMLElement);
          },
        })}
      >
        <ReactionEmoji emoji={emoji} custom={custom} size={18} lazy />
        <span>{authorIds.length}</span>
      </button>
      {open && summary && (
        <FloatingPortal>
          <div className="chat-reaction-tooltip" ref={refs.setFloating} style={floatingStyles} {...getFloatingProps()}>
            <ReactionEmoji emoji={emoji} custom={custom} size={36} />
            <span>{summary}</span>
          </div>
        </FloatingPortal>
      )}
    </>
  );
}

export default function MessageReactions({
  message,
  channelId,
  authorId,
  readOnly = false,
  save,
  onReact,
  onShowReactors,
  onAddReaction,
  pickerOpen,
  onDismissError,
}: {
  message: ChatMessage;
  channelId?: string;
  authorId?: string;
  readOnly?: boolean;
  save?: ReactionSave;
  onReact: (messageId: string, emoji: string, active: boolean) => Promise<void>;
  onShowReactors: (emoji: string, anchor: HTMLElement) => void;
  onAddReaction: (anchor: HTMLElement) => void;
  pickerOpen: boolean;
  onDismissError: () => void;
}) {
  const canReact = !!authorId && !readOnly;

  return (
    <>
      {!!message.reactions?.length && (
        <div className="chat-reactions" aria-label="Reactions">
          {message.reactions.map((reaction) => (
            <ReactionChip
              key={reaction.emoji}
              message={message}
              reaction={reaction}
              channelId={channelId}
              authorId={authorId}
              canReact={canReact}
              onReact={onReact}
              onShowReactors={onShowReactors}
            />
          ))}
          {canReact && (
            <button
              type="button"
              className="chat-reaction chat-reaction-add"
              aria-label="Add reaction"
              title="Add reaction"
              aria-haspopup="dialog"
              aria-expanded={pickerOpen}
              onClick={(event) => onAddReaction(event.currentTarget)}
            >
              <SmilePlus size={18} aria-hidden="true" />
            </button>
          )}
        </div>
      )}
      {save?.error && (
        <div className="chat-send-status chat-send-error" role="alert">
          <span>{save.error}</span>
          <button type="button" disabled={!canReact} onClick={() => void onReact(message.id, save.emoji, save.active)}>
            Retry reaction
          </button>
          <button type="button" onClick={onDismissError}>
            Dismiss
          </button>
        </div>
      )}
    </>
  );
}
