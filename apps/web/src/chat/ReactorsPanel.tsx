import { useEffect, useId, useRef, useState, useSyncExternalStore } from "react";
import {
  autoUpdate,
  flip,
  FloatingFocusManager,
  FloatingOverlay,
  FloatingPortal,
  offset,
  shift,
  useDismiss,
  useFloating,
  useInteractions,
  useRole,
} from "@floating-ui/react";
import { X } from "lucide-react";
import Avatar from "../components/Avatar";
import { getRememberedAccount, subscribeAccount, withLatestProfile } from "../account/client";
import { getProfiles, getServerProfiles, subscribeProfiles } from "../account/profiles";
import type { ChatMessage } from "./types.ts";
import ReactionEmoji from "./ReactionEmoji.tsx";
import { customOf, isCustomKey, reactionLabel } from "./custom-emoji.ts";
import { cachedReactors, emojiLabel, emojiName, loadReactors, reactorName, type ReactionList } from "./reactors.ts";

export interface ReactorsTarget {
  messageId: string;
  emoji: string;
  anchor: HTMLElement;
  drawer: boolean;
}

/** Who reacted, by emoji: a bottom sheet on touch, a popover with a pointer. */
export default function ReactorsPanel({
  channelId,
  message,
  target,
  onClose,
}: {
  channelId: string;
  message: ChatMessage;
  target: ReactorsTarget;
  onClose: () => void;
}) {
  const account = useSyncExternalStore(subscribeAccount, getRememberedAccount, () => undefined);
  const profiles = useSyncExternalStore(subscribeProfiles, getProfiles, getServerProfiles);
  const reactions = message.reactions ?? [];
  const [selected, setSelected] = useState(target.emoji);
  const [list, setList] = useState<ReactionList | undefined>(() =>
    cachedReactors(channelId, message.id, message.reactionSeq),
  );
  const [error, setError] = useState<string>();
  const [attempt, setAttempt] = useState(0);
  const [name, setName] = useState<string>();
  const id = useId();
  const returnFocus = useRef(target.anchor);
  const { refs, floatingStyles, context } = useFloating({
    open: true,
    onOpenChange: (open) => {
      if (!open) onClose();
    },
    placement: "top-start",
    strategy: "fixed",
    middleware: [offset(8), flip(), shift({ padding: 12, crossAxis: true })],
    whileElementsMounted: autoUpdate,
  });
  const { getFloatingProps } = useInteractions([useDismiss(context), useRole(context)]);
  // The anchor is a reaction chip, which goes when its last reaction is removed
  // or its row leaves the rendered window. Keep its last position instead of
  // anchoring at (0, 0), as the message actions do.
  const anchorRect = useRef<DOMRect | undefined>(undefined);
  useEffect(() => {
    refs.setReference(target.anchor);
    refs.setPositionReference({
      contextElement: target.anchor,
      getBoundingClientRect: () => {
        if (target.anchor.isConnected) anchorRect.current = target.anchor.getBoundingClientRect();
        return anchorRect.current ?? target.anchor.getBoundingClientRect();
      },
    });
  }, [target.anchor, refs.setReference, refs.setPositionReference]);

  // Follow the live snapshot: a removed emoji moves the selection; none closes.
  const current = reactions.some((reaction) => reaction.emoji === selected) ? selected : reactions[0]?.emoji;
  useEffect(() => {
    if (!current) onClose();
    else if (current !== selected) setSelected(current);
  }, [current, selected, onClose]);

  useEffect(() => {
    let active = true;
    setList(cachedReactors(channelId, message.id, message.reactionSeq));
    setError(undefined);
    loadReactors(channelId, message.id, message.reactionSeq).then(
      (loaded) => {
        if (active) setList(loaded);
      },
      (reason: unknown) => {
        if (active) setError(reason instanceof Error ? reason.message : "Reactions are unavailable.");
      },
    );
    return () => {
      active = false;
    };
  }, [channelId, message.id, message.reactionSeq, attempt]);

  useEffect(() => {
    let active = true;
    setName(undefined);
    if (current && !isCustomKey(current))
      void emojiName(current).then((found) => {
        if (active) setName(found);
      });
    return () => {
      active = false;
    };
  }, [current]);

  if (!current) return null;
  const authors = list?.reactions
    .find((reaction) => reaction.emoji === current)
    ?.authors.map((author) => withLatestProfile(author, account, profiles));
  const panel = (
    <FloatingFocusManager context={context} returnFocus={returnFocus}>
      <div
        className={`chat-reactors${target.drawer ? " chat-reactors-drawer" : ""}`}
        ref={refs.setFloating}
        style={target.drawer ? undefined : floatingStyles}
        aria-label="Reactions"
        {...getFloatingProps()}
      >
        {target.drawer && <div className="chat-drawer-handle" aria-hidden="true" />}
        <div className="chat-reaction-picker-heading">
          <strong>Reactions</strong>
          <button type="button" aria-label="Close reactions" title="Close" onClick={onClose}>
            <X size={18} />
          </button>
        </div>
        <div className="chat-reactors-tabs" role="tablist" aria-label="Reactions by emoji">
          {reactions.map((reaction, index) => (
            <button
              type="button"
              role="tab"
              key={reaction.emoji}
              id={`${id}-tab-${index}`}
              aria-controls={`${id}-panel`}
              aria-selected={reaction.emoji === current}
              tabIndex={reaction.emoji === current ? 0 : -1}
              aria-label={`${reactionLabel(reaction.emoji, customOf(reaction))}, ${reaction.authorIds.length}`}
              onClick={() => setSelected(reaction.emoji)}
              onKeyDown={(event) => {
                let next: number;
                if (event.key === "ArrowRight") next = (index + 1) % reactions.length;
                else if (event.key === "ArrowLeft") next = (index + reactions.length - 1) % reactions.length;
                else if (event.key === "Home") next = 0;
                else if (event.key === "End") next = reactions.length - 1;
                else return;
                event.preventDefault();
                setSelected(reactions[next].emoji);
                event.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[next]?.focus();
              }}
            >
              <ReactionEmoji emoji={reaction.emoji} custom={customOf(reaction)} size={20} />
              <span>{reaction.authorIds.length}</span>
            </button>
          ))}
        </div>
        <div className="chat-reactors-label">
          {isCustomKey(current)
            ? reactionLabel(
                current,
                list?.reactions.find((reaction) => reaction.emoji === current)?.custom ??
                  customOf(reactions.find((reaction) => reaction.emoji === current) ?? { emoji: current }),
              )
            : emojiLabel(current, name)}
        </div>
        <div
          id={`${id}-panel`}
          className="chat-reactors-panel"
          role="tabpanel"
          aria-labelledby={`${id}-tab-${reactions.findIndex((reaction) => reaction.emoji === current)}`}
          tabIndex={0}
        >
          {authors ? (
            <ul className="chat-reactors-list">
              {authors.map((author) => (
                <li key={author.id}>
                  <span className="chat-avatar chat-reactors-avatar">
                    <Avatar person={author} name={reactorName(author)} />
                  </span>
                  <span>
                    <strong>{reactorName(author)}</strong>
                    {author.username && <span className="chat-reactors-username">@{author.username}</span>}
                  </span>
                </li>
              ))}
            </ul>
          ) : error ? (
            <div className="chat-reactors-status" role="alert">
              <span>Couldn’t load reactions.</span>
              <button type="button" onClick={() => setAttempt((count) => count + 1)}>
                Retry
              </button>
            </div>
          ) : (
            <p className="chat-reactors-status" role="status">
              Loading reactions…
            </p>
          )}
        </div>
      </div>
    </FloatingFocusManager>
  );

  return (
    <FloatingPortal root={target.anchor.closest<HTMLElement>(".live-scene") ?? undefined}>
      {target.drawer ? (
        <FloatingOverlay lockScroll className="chat-actions-overlay">
          {panel}
        </FloatingOverlay>
      ) : (
        panel
      )}
    </FloatingPortal>
  );
}
