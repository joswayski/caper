import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { PersonSuggestion } from "../components/PeopleSuggestions";
import type { ComposerInput } from "./MentionTextarea.tsx";
import { emojiAsset } from "./emoji.ts";
import {
  emojiToken,
  emojiSuggestions,
  loadEmojiChoices,
  type EmojiChoice,
  type EmojiToken,
} from "./emoji-autocomplete.ts";
import { formattedMessage } from "./formatting.ts";
import {
  mentionName,
  mentionSuggestions,
  mentionToken,
  specialMentionLabels,
  type MentionCandidate,
  type MentionSuggestion,
} from "./mentions.ts";

function countLessThan(sorted: readonly number[], target: number) {
  let lo = 0;
  let hi = sorted.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (sorted[mid] < target) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/**
 * `:` emoji and `@` mention suggestions for one composer textarea. The channel
 * and thread composers share this so both offer the same choices and keys.
 */
export function useComposerSuggestions({
  id,
  draft,
  input,
  people,
  specialMentions,
  onTooLong,
}: {
  /** Prefix for the popup's element IDs; unique per composer. */
  id: string;
  draft: string;
  input: RefObject<ComposerInput | null>;
  /** People `@` can suggest, without the author; undefined until loaded. */
  people?: MentionCandidate[];
  /** `@everyone` and `@here`, which DMs do not offer. */
  specialMentions: boolean;
  onTooLong: () => void;
}) {
  const [selection, setSelection] = useState({ start: 0, end: 0 });
  const [focused, setFocused] = useState(false);
  const [composing, setComposing] = useState(false);
  const [emojiChoices, setEmojiChoices] = useState<EmojiChoice[]>();
  const [emojiError, setEmojiError] = useState(false);
  const [dismissed, setDismissed] = useState<string>();
  const [selected, setSelected] = useState(0);
  const selectionKey = `${draft}:${selection.start}:${selection.end}`;
  const suggesting = focused && !composing && dismissed !== selectionKey && selection.start === selection.end;
  // Scan backwards from the caret before running `formattedMessage(draft)`:
  // drafts containing URLs (`https://`) or times (`10:30`) shouldn't re-parse
  // Markdown on every subsequent keystroke far away from any `:` or `@` token.
  const nearTrigger = (() => {
    if (!suggesting) return false;
    const caret = Math.min(selection.start, draft.length);
    for (let i = caret - 1, scanned = 0; i >= 0 && scanned < 64; i--, scanned++) {
      const ch = draft[i];
      if (ch === ":" || ch === "@") return true;
      if (ch === " " || ch === "\n" || ch === "\t" || ch === "\r") return false;
    }
    return false;
  })();
  const maySuggest = nearTrigger;
  const projection = useMemo(() => (maySuggest ? formattedMessage(draft) : undefined), [maySuggest, draft]);
  const visible = useMemo(() => (projection ? projection.runs.map((run) => run.text).join("") : ""), [projection]);
  const start = projection ? countLessThan(projection.sourceIndices, selection.start) : 0;
  const end = projection ? countLessThan(projection.sourceIndices, selection.end) : 0;
  const sourceToken = (token: EmojiToken | undefined) =>
    token &&
    projection && {
      ...token,
      start: projection.sourceIndices[token.start],
      end: projection.sourceIndices[token.end - 1] + 1,
    };
  const token = maySuggest ? sourceToken(emojiToken(visible, start, end)) : undefined;
  const emojiOpen = !!token;
  const emojiQuery = token?.query;
  const emojiOptions = useMemo(
    () => (emojiQuery !== undefined && emojiChoices ? emojiSuggestions(emojiChoices, emojiQuery) : []),
    [emojiChoices, emojiQuery],
  );
  // `:` and `@` tokens never overlap; only one popup can be open.
  const mention = maySuggest && !token ? sourceToken(mentionToken(visible, start, end)) : undefined;
  const mentionQuery = mention?.query;
  const mentionOptions = useMemo(
    () => (mentionQuery !== undefined ? mentionSuggestions(people ?? [], mentionQuery, specialMentions) : []),
    [mentionQuery, people, specialMentions],
  );
  const mentionOpen = mentionOptions.length > 0;
  const optionCount = token ? emojiOptions.length : mentionOptions.length;
  const activeOption = Math.min(selected, Math.max(0, optionCount - 1));
  const activeOptionId = token
    ? emojiOptions[activeOption] && `${id}-emoji-${emojiOptions[activeOption].id}`
    : mentionOptions[activeOption] && `${id}-mention-${mentionName(mentionOptions[activeOption])}`;
  useLayoutEffect(() => {
    if (activeOptionId) document.getElementById(activeOptionId)?.scrollIntoView({ block: "nearest" });
  }, [activeOptionId]);
  useEffect(() => {
    setSelected(0);
  }, [selectionKey]);
  useEffect(() => {
    if (!emojiOpen || emojiChoices) return;
    let active = true;
    setEmojiError(false);
    void loadEmojiChoices()
      .then((choices) => {
        if (active) setEmojiChoices(choices);
      })
      .catch(() => {
        if (active) setEmojiError(true);
      });
    return () => {
      active = false;
    };
  }, [emojiOpen, emojiChoices]);
  const lastTracked = useRef<{ value: string; start: number; end: number } | undefined>(undefined);
  const track = (element: ComposerInput) => {
    const value = element.value;
    if (!value.includes(":") && !value.includes("@")) {
      lastTracked.current = undefined;
      setDismissed((current) => (current === undefined ? current : undefined));
      return;
    }
    const start = element.selectionStart;
    const end = element.selectionEnd;
    const prev = lastTracked.current;
    if (prev && prev.value === value && prev.start === start && prev.end === end) return;
    lastTracked.current = { value, start, end };
    setSelection((cur) => (cur.start === start && cur.end === end ? cur : { start, end }));
    const nextKey = `${value}:${start}:${end}`;
    setDismissed((current) => (current === nextKey ? current : undefined));
  };
  const apply = (token: EmojiToken, text: string) => {
    if (!input.current?.replaceText(token.start, token.end, text)) onTooLong();
  };
  const chooseEmoji = (entry: EmojiChoice) => {
    if (token) apply(token, entry.emoji);
  };
  const chooseMention = (option: MentionSuggestion) => {
    if (mention) apply(mention, `@${mentionName(option)} `);
  };
  /** Handles suggestion keys; true when the composer must not act on the key. */
  const keyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    // Safari ends the composition before the Enter that confirmed it, so that
    // key arrives with isComposing false; 229 still marks it as the IME's.
    if (event.nativeEvent.isComposing || composing || event.nativeEvent.keyCode === 229) return true;
    if ((emojiOpen || mentionOpen) && event.key === "Escape") {
      event.preventDefault();
      setDismissed(selectionKey);
      return true;
    }
    if (optionCount && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      event.preventDefault();
      setSelected((activeOption + (event.key === "ArrowDown" ? 1 : optionCount - 1)) % optionCount);
      return true;
    }
    if (optionCount && !event.shiftKey && (event.key === "Enter" || event.key === "Tab")) {
      event.preventDefault();
      if (token) chooseEmoji(emojiOptions[activeOption]);
      else chooseMention(mentionOptions[activeOption]);
      return true;
    }
    if (emojiOpen && !emojiChoices && !emojiError && event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      return true;
    }
    return false;
  };
  const popup = emojiOpen ? (
    <div className="chat-emoji-suggestions">
      {emojiOptions.length > 0 ? (
        <div id={`${id}-emoji-options`} role="listbox" aria-label="Emoji suggestions">
          {emojiOptions.map((entry, index) => (
            <button
              type="button"
              role="option"
              id={`${id}-emoji-${entry.id}`}
              key={entry.id}
              tabIndex={-1}
              aria-selected={index === activeOption}
              aria-label={`Insert ${entry.name} emoji`}
              onPointerDown={(event) => event.preventDefault()}
              onMouseMove={() => setSelected(index)}
              onClick={() => chooseEmoji(entry)}
            >
              <img src={emojiAsset(entry.id)} alt="" width="24" height="24" />
              <span>:{entry.name.replaceAll(" ", "_")}:</span>
            </button>
          ))}
        </div>
      ) : (
        <p role="status">
          {emojiError
            ? "Emoji suggestions unavailable. You can still send text."
            : emojiChoices
              ? "No emoji found."
              : "Loading emoji…"}
        </p>
      )}
    </div>
  ) : mentionOpen ? (
    <div className="chat-emoji-suggestions chat-mention-suggestions">
      <div id={`${id}-mention-options`} role="listbox" aria-label="People to mention">
        {mentionOptions.map((option, index) => {
          const name = mentionName(option);
          return (
            <button
              type="button"
              role="option"
              id={`${id}-mention-${name}`}
              key={`${option.kind}:${name}`}
              tabIndex={-1}
              aria-selected={index === activeOption}
              aria-label={
                option.kind === "member"
                  ? `Mention ${option.member.displayName}, @${name}`
                  : `Mention @${name}, ${specialMentionLabels[option.kind].toLowerCase()}`
              }
              onPointerDown={(event) => event.preventDefault()}
              onMouseMove={() => setSelected(index)}
              onClick={() => chooseMention(option)}
            >
              {option.kind === "member" ? (
                <PersonSuggestion person={option.member} />
              ) : (
                <>
                  <i className="chat-mention-avatar chat-mention-special" aria-hidden="true">
                    @
                  </i>
                  <span className="person-suggestion-names">
                    <span>@{name}</span>
                    <small>{specialMentionLabels[option.kind]}</small>
                  </span>
                </>
              )}
            </button>
          );
        })}
      </div>
    </div>
  ) : null;
  return {
    popup,
    keyDown,
    /** Call from the textarea's change handler. */
    change: (element: ComposerInput) => {
      setDismissed(undefined);
      track(element);
    },
    /** Spread onto the textarea; callers that also handle blur call `blur()` themselves. */
    textarea: {
      "aria-autocomplete": "list" as const,
      "aria-controls": emojiOptions.length ? `${id}-emoji-options` : mentionOpen ? `${id}-mention-options` : undefined,
      "aria-activedescendant": activeOptionId || undefined,
      onFocus: () => {
        setFocused(true);
        if (input.current) track(input.current);
      },
      onSelect: (event: { currentTarget: ComposerInput }) => track(event.currentTarget),
      onCompositionStart: () => setComposing(true),
      onCompositionEnd: () => {
        setComposing(false);
        if (input.current) track(input.current);
      },
    },
    blur: () => setFocused(false),
  };
}
