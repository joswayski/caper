import { useEffect, useRef, useState } from "react";
import { chatErrorMessage } from "./client.ts";
import { dialogKeyDown } from "../components/dialogKeyboard";
import { appleKeyboard } from "../spaces/shortcuts.ts";
import { useComposerSuggestions } from "./ComposerSuggestions.tsx";
import { COUNTER_START, counterColor } from "./counter.ts";
import EmojiButton from "./EmojiButton.tsx";
import { focusReturn } from "./focus-return.ts";
import type { MentionCandidate } from "./mentions.ts";
import { attachmentsOf, type ChatMessage } from "./types.ts";
import MentionTextarea, { type ComposerInput } from "./MentionTextarea.tsx";

export default function MessageEditor({
  message,
  people,
  specialMentions = false,
  onSave,
  onReload,
  onClose,
}: {
  message: ChatMessage;
  people?: MentionCandidate[];
  specialMentions?: boolean;
  onSave: (text: string, expectedRevision: number, attachments?: { id: string; spoiler: boolean }[]) => Promise<void>;
  onReload: () => Promise<ChatMessage>;
  onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const textarea = useRef<ComposerInput>(null);
  const [baseline, setBaseline] = useState(message);
  const [draft, setDraft] = useState(message.content.text);
  const [removedIds, setRemovedIds] = useState<ReadonlySet<string>>(() => new Set());
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string>();
  const [errorConflict, setErrorConflict] = useState(false);
  const existingAttachments = attachmentsOf(baseline);
  const keptAttachments = existingAttachments.filter((file) => !removedIds.has(file.id));
  const hasAttachments = keptAttachments.length > 0;
  const count = Array.from(draft).length;
  // Like the composers: the count appears only as the draft nears the limit.
  const showCount = count >= COUNTER_START;
  const suggestions = useComposerSuggestions({
    id: "chat-edit",
    draft,
    input: textarea,
    people,
    specialMentions,
    onTooLong: () => setError("Messages must be 4,000 characters or fewer."),
  });
  useEffect(() => {
    const restore = focusReturn(message.clientMessageId);
    dialog.current?.showModal();
    // Continue editing where the message ends, not before its first character.
    const input = textarea.current;
    if (input) {
      input.focus();
      input.setSelectionRange(input.value.length, input.value.length);
      input.scrollTop = input.scrollHeight;
    }
    return restore;
  }, []);
  const canSave = !saving && (Boolean(draft.trim()) || hasAttachments) && count <= 4_000;
  const save = async () => {
    if (!canSave) return;
    setSaving(true);
    setError(undefined);
    setErrorConflict(false);
    try {
      const attachments =
        removedIds.size > 0 ? keptAttachments.map((file) => ({ id: file.id, spoiler: !!file.spoiler })) : undefined;
      await onSave(draft, baseline.revision ?? 1, attachments);
      onClose();
    } catch (failure) {
      setErrorConflict((failure as { status?: number } | undefined)?.status === 409);
      setError(chatErrorMessage(failure, "Edit could not be saved. Your draft is kept."));
    } finally {
      setSaving(false);
      requestAnimationFrame(() => textarea.current?.focus());
    }
  };
  const reload = async () => {
    setSaving(true);
    setError(undefined);
    setErrorConflict(false);
    try {
      const latest = await onReload();
      setBaseline(latest);
      setDraft(latest.content.text);
      setRemovedIds(new Set());
    } catch (failure) {
      setError(chatErrorMessage(failure, "Couldn’t load the latest version."));
    } finally {
      setSaving(false);
      requestAnimationFrame(() => textarea.current?.focus());
    }
  };
  const insertEmoji = (emoji: string) => {
    const input = textarea.current;
    const start = input?.selectionStart ?? draft.length;
    if (!input?.replaceText(start, input.selectionEnd, emoji)) {
      setError("Messages must be 4,000 characters or fewer.");
    }
  };
  return (
    <dialog
      ref={dialog}
      className="chat-edit-dialog"
      aria-labelledby="chat-edit-heading"
      onKeyDown={dialogKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        if (!saving) onClose();
      }}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void save();
        }}
      >
        <h2 id="chat-edit-heading">Edit message</h2>
        <p className="chat-edit-notice">Previous versions remain visible to people who can read this message.</p>
        <div className="chat-edit-label-row">
          <span id="chat-edit-text-label" className="chat-edit-label" onClick={() => textarea.current?.focus()}>
            Message
          </span>
          <EmojiButton disabled={saving} onSelect={insertEmoji} returnFocus={textarea} />
        </div>
        <div className="chat-edit-field">
          {suggestions.popup}
          <MentionTextarea
            ref={textarea}
            id="chat-edit-text"
            aria-labelledby="chat-edit-text-label"
            people={people}
            specialMentions={specialMentions}
            value={draft}
            disabled={saving}
            rows={5}
            aria-describedby={showCount ? "chat-edit-count" : undefined}
            aria-invalid={count > 4_000 || undefined}
            {...suggestions.textarea}
            onValueChange={(value, input) => {
              setDraft(value);
              suggestions.change(input);
            }}
            onBlur={suggestions.blur}
            onKeyDown={(event) => {
              if (suggestions.keyDown(event)) return;
              if (
                event.key === "Enter" &&
                (event.ctrlKey || event.metaKey) &&
                !event.nativeEvent.isComposing &&
                event.nativeEvent.keyCode !== 229
              ) {
                event.preventDefault();
                void save();
              }
            }}
          />
        </div>
        {showCount && (
          <small id="chat-edit-count" style={{ color: counterColor(count) }}>
            {count.toLocaleString()} / 4,000
          </small>
        )}
        {existingAttachments.length > 0 && (
          <ul className="chat-edit-attachments" aria-label="Message attachments">
            {existingAttachments.map((file) => {
              const removed = removedIds.has(file.id);
              return (
                <li key={file.id} data-removed={removed || undefined}>
                  <span className="chat-edit-attachment-name">{file.name}</span>
                  <button
                    type="button"
                    disabled={saving}
                    onClick={() =>
                      setRemovedIds((prev) => {
                        const next = new Set(prev);
                        if (next.has(file.id)) next.delete(file.id);
                        else next.add(file.id);
                        return next;
                      })
                    }
                  >
                    {removed ? "Restore" : "Remove"}
                  </button>
                </li>
              );
            })}
          </ul>
        )}
        {error && (
          <div role="alert" className="chat-action-error">
            <p>{error}</p>
            {errorConflict && (
              <button type="button" disabled={saving} onClick={() => void reload()}>
                Discard draft and load latest
              </button>
            )}
          </div>
        )}
        <div className="chat-edit-buttons">
          <button type="button" disabled={saving} onClick={onClose}>
            Cancel
          </button>
          <button
            type="submit"
            className="chat-edit-save"
            disabled={!canSave}
            title={`Save changes (${appleKeyboard ? "⌘Return" : "Ctrl+Enter"})`}
          >
            {saving ? "Saving…" : "Save changes"}
          </button>
        </div>
      </form>
    </dialog>
  );
}
