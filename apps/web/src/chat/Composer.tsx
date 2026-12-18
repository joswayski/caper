import {
  lazy,
  memo,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
  type Ref,
} from "react";
import { LazyBoundary } from "../components/LazyBoundary.tsx";
import { Check, Pencil, Send, X } from "lucide-react";
import { Reply } from "../../../../shared/message-icons.ts";
import AttachmentPicker from "./AttachmentPicker.tsx";
import { DraftAttachments, type DraftAttachment, type DraftEditing } from "./Attachments.tsx";
import { useComposerSuggestions } from "./ComposerSuggestions.tsx";
import { COUNTER_START, counterColor } from "./counter.ts";
import { editDraft, flushDraftSync, readDraft, saveDraft, watchServerDrafts } from "./drafts.ts";
import { DraftEmbed } from "./Embeds.tsx";
import { fetchPreview, previewLink, type ChatEmbed } from "./embeds.ts";
import EmojiButton from "./EmojiButton.tsx";
import { haptics } from "../haptics.ts";
import { gifOf, type ChatGif } from "./klipy.ts";
import MentionTextarea, { type ComposerInput } from "./MentionTextarea.tsx";
import type { MentionCandidate } from "./mentions.ts";
import type { ChatReplyReference } from "./types.ts";
import { MAX_ATTACHMENTS } from "./uploads.ts";
import { useVoiceRecorder, type VoiceComposer } from "./VoiceRecorder.tsx";

const EMPTY_DRAFTS: DraftAttachment[] = [];

const ScheduleDialogModal = lazy(() =>
  import("./ScheduleMessage.tsx").then((module) => ({ default: module.ScheduleDialogModal })),
);

/** Active inline message edit in a composer; keeps the unsent compose draft untouched. */
export interface ComposerEdit {
  messageId: string;
  /** Bumped on reload so the composer refocuses at the end of the latest text. */
  focusKey: number;
  text: string;
  saving: boolean;
  error?: string;
  hasFailedUpload: boolean;
  hasMedia: boolean;
  /** Existing reply target of the message being edited (read-only context). */
  replyTo?: ChatReplyReference;
  replyHidden?: boolean;
  /** Staged KLIPY GIF/sticker on the message being edited. */
  gif?: ChatGif;
  onSelectGif?: (gif: ChatGif, query: string) => void;
  onRemoveGif?: () => void;
  onJumpToMessage?: () => void;
  onJumpToReply?: (reference: ChatReplyReference) => void;
  onSave: (text: string) => Promise<void>;
  onReload: () => Promise<void>;
  onCancel: () => void;
}

export function EditDraftBanner({ edit }: { edit: ComposerEdit }) {
  const reply = edit.replyTo;
  const replyText = reply ? (reply.fullText ?? reply.text).trim() : "";
  const replyGif = reply ? gifOf({ gif: reply.gif }) : undefined;
  const replyExcerpt =
    !reply || edit.replyHidden
      ? ""
      : replyText ||
        (replyGif
          ? replyGif.kind === "sticker"
            ? "Sticker"
            : "GIF"
          : reply.hasAttachments
            ? "Attachment"
            : "Message");
  return (
    <div className="chat-reply-draft chat-edit-draft" role="status">
      <div className="chat-reply-draft-head">
        {edit.onJumpToMessage ? (
          <button
            type="button"
            className="chat-edit-draft-locate"
            title="Jump to message"
            onClick={edit.onJumpToMessage}
          >
            <Pencil size={13} className="chat-edit-draft-icon" aria-hidden="true" />
            <span className="chat-reply-draft-heading">
              <strong>Editing message</strong>
              <span className="chat-reply-draft-inline-text"> · Previous versions remain visible</span>
            </span>
          </button>
        ) : (
          <>
            <Pencil size={13} className="chat-edit-draft-icon" aria-hidden="true" />
            <span className="chat-reply-draft-heading">
              <strong>Editing message</strong>
              <span className="chat-reply-draft-inline-text"> · Previous versions remain visible</span>
            </span>
          </>
        )}
        <button
          type="button"
          className="chat-reply-draft-cancel"
          aria-label="Cancel editing"
          title="Cancel (Esc)"
          disabled={edit.saving}
          onClick={edit.onCancel}
        >
          <X size={15} aria-hidden="true" />
        </button>
      </div>
      {reply &&
        (edit.onJumpToReply ? (
          <button
            type="button"
            className="chat-edit-reply-row"
            title="Jump to replied message"
            onClick={() => edit.onJumpToReply?.(reply)}
          >
            <Reply size={13} strokeWidth={2.4} className="chat-reply-arrow" aria-hidden="true" />
            <span className="chat-edit-reply-text">
              Replying to <strong>{edit.replyHidden ? "blocked message" : reply.author.name}</strong>
              {replyExcerpt && <span className="chat-reply-draft-inline-text"> · {replyExcerpt}</span>}
            </span>
          </button>
        ) : (
          <div className="chat-edit-reply-row">
            <Reply size={13} strokeWidth={2.4} className="chat-reply-arrow" aria-hidden="true" />
            <span className="chat-edit-reply-text">
              Replying to <strong>{edit.replyHidden ? "blocked message" : reply.author.name}</strong>
              {replyExcerpt && <span className="chat-reply-draft-inline-text"> · {replyExcerpt}</span>}
            </span>
          </div>
        ))}
    </div>
  );
}

/** Files picked for the next message; the conversation owns their uploads. */
export interface ComposerAttachments {
  /** Whether new files can be added (uploads configured, conversation writable). */
  enabled: boolean;
  /** Why the stable attachment control cannot be used yet. */
  disabledReason?: string;
  drafts: DraftAttachment[];
  /** A problem adding files, such as too many. */
  error?: string;
  /** Send was pressed and the message goes once these files have uploaded. */
  sendWaiting?: boolean;
  onAdd: (files: File[]) => void;
  onRemove: (key: string) => void;
  onRetry: (key: string) => void;
  onToggleSpoiler?: (key: string) => void;
  /** Opens images and videos in the editor before sending. */
  editing?: DraftEditing;
  /** Recording and sending voice messages, where attachments can be sent. */
  voice?: VoiceComposer;
}

export interface ComposerHandle {
  focus(): void;
  /** Puts a rejected message back into the composer to edit. */
  restore(text: string): void;
  /** Sends the draft, or resends an unconfirmed message. */
  submit(): void;
}

interface ComposerProps {
  ref?: Ref<ComposerHandle>;
  channelName: string;
  /** Keeps unsent text for this conversation across channel and DM switches. */
  draftKey?: string;
  direct: boolean;
  disabled: boolean;
  identityReady: boolean;
  sending: boolean;
  sendRejected: boolean;
  /** The pending send, if any. A new one clears the draft it was sent from. */
  pendingSend?: {
    clientMessageId: string;
    text: string;
    threadRootId?: string;
  };
  authorId?: string;
  mentionMembers?: MentionCandidate[];
  /** `embeds` is the card already shown for the draft, for the pending row. */
  onSend: (text: string, options?: { suppressEmbeds?: boolean; embeds?: ChatEmbed[] }) => Promise<unknown> | undefined;
  /** Shows the first link's preview card under the draft (signed-in accounts). */
  linkPreviews?: boolean;
  /** Sends a KLIPY GIF on its own; the draft stays. */
  onSendGif?: (gif: ChatGif, query: string) => Promise<unknown> | undefined;
  /** Schedules the draft for later; resolves once the server has it. Absent
   * where scheduling isn't offered (guests, or while replying). */
  onSchedule?: (text: string, at: number, timeZone: string, options: { suppressEmbeds?: boolean }) => Promise<unknown>;
  /** The conversation, for the recipients' time zones. */
  channelId?: string;
  onTyping: (active: boolean) => void;
  /** Wraps each resize, which reports whether the height changed, so the
   * conversation can measure its position first and stay on the newest message. */
  onResize: (resize: () => boolean) => void;
  /** Runs as the link preview card appears or goes, before the conversation measures its new size. */
  onPreviewChange?: () => void;
  /** Whether a draft exists, for actions that would replace it. */
  onDraftPresence: (hasDraft: boolean) => void;
  /** Up in an empty composer: opens the viewer's newest message to edit, if any. */
  onEditLast?: () => boolean;
  attachments?: ComposerAttachments;
  /** Recessed quote card docked inside the top of the composer shell while replying. */
  replyDraft?: ReactNode;
  /** Escape while replying dismisses the active reply target before mark-as-read. */
  onCancelReply?: () => void;
  /** Active inline message edit in this composer. */
  edit?: ComposerEdit;
}

/**
 * The channel composer owns its draft, caret and suggestion state, so typing
 * re-renders only this form rather than the whole conversation.
 */
/** The first link's card while composing. Removing it means the message is
 * sent without previews; the choice lasts while that link stays in the draft. */
export function useLinkPreview(draft: string) {
  const link = previewLink(draft);
  const [shown, setShown] = useState<{ url: string; embed: ChatEmbed | null }>();
  const [removed, setRemoved] = useState<string>();
  // A sent or cleared draft starts over: the next link gets its card again.
  if (!draft && removed) setRemoved(undefined);
  useEffect(() => {
    if (!link || link === removed) return;
    const controller = new AbortController();
    const timer = setTimeout(() => {
      fetchPreview(link, controller.signal)
        .then((embed) => setShown({ url: link, embed }))
        .catch(() => undefined);
    }, 400);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [link, removed]);
  return {
    embed: link && link !== removed && shown?.url === link ? shown.embed : null,
    remove: () => setRemoved(link),
    removed: (text: string) => !!removed && previewLink(text) === removed,
  };
}

/** A bare Up in a composer with no text and no files, as in Discord and Slack. */
export function editLastKey(event: KeyboardEvent<HTMLElement>, draft: string, hasFiles: boolean) {
  return (
    event.key === "ArrowUp" &&
    !event.shiftKey &&
    !event.altKey &&
    !event.ctrlKey &&
    !event.metaKey &&
    !event.nativeEvent.isComposing &&
    !draft &&
    !hasFiles
  );
}

/** Shown from Send until the staged files have uploaded and the message goes. */
/**
 * Enter pressed while the previous message is still on its way is not lost: it
 * sends once that message is confirmed. Editing the draft cancels it, and so
 * does the earlier message failing, so only text the sender saw when pressing
 * Enter goes out. Set `submit.current` to the composer's submit on each render.
 */
export function useQueuedSubmit(busy: boolean, failed: boolean) {
  const waiting = useRef(false);
  const submit = useRef<() => void>(() => undefined);
  useEffect(() => {
    if (failed) waiting.current = false;
    if (busy || failed || !waiting.current) return;
    waiting.current = false;
    submit.current();
  }, [busy, failed]);
  return useMemo(
    () => ({
      submit,
      queue: () => void (waiting.current = true),
      cancel: () => void (waiting.current = false),
    }),
    [],
  );
}

export function UploadWaitNotice({ editing = false }: { editing?: boolean }) {
  return (
    <p className="chat-send-status chat-upload-wait" role="status">
      {editing
        ? "Uploading… Your edit saves when every file is ready."
        : "Uploading… Your message sends when every file is ready."}
    </p>
  );
}

/** Counts Unicode code points without allocating a temporary array of single-character strings. */
export function countCodePoints(text: string): number {
  let count = 0;
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    if (code >= 0xd800 && code <= 0xdbff && i + 1 < text.length) {
      const next = text.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) i++;
    }
    count++;
  }
  return count;
}

const Composer = memo(function Composer({
  ref,
  channelName,
  draftKey,
  direct,
  disabled,
  identityReady,
  sending,
  sendRejected,
  pendingSend,
  authorId,
  mentionMembers,
  onSend,
  onSendGif,
  onSchedule,
  channelId,
  onTyping,
  onResize,
  onPreviewChange,
  onDraftPresence,
  onEditLast,
  attachments,
  replyDraft,
  onCancelReply,
  edit: activeEdit,
  linkPreviews = false,
}: ComposerProps) {
  const editing = !!activeEdit;
  const editKey = activeEdit ? `${activeEdit.messageId}:${activeEdit.focusKey}` : undefined;
  const [editInput, setEditInput] = useState<{ key?: string; text: string }>(() => ({
    key: editKey,
    text: activeEdit?.text ?? "",
  }));
  const editText = editKey ? (editInput.key === editKey ? editInput.text : activeEdit!.text) : "";
  const [draft, setDraft] = useState(() => (draftKey ? readDraft(draftKey) : ""));
  const value = activeEdit ? editText : draft;
  const [validationError, setValidationError] = useState<string>();
  const [scheduleOpen, setScheduleOpen] = useState(false);
  const sendHoldTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const sendLongPressed = useRef(false);
  const composerRef = useRef<ComposerInput>(null);
  const people = useMemo(() => mentionMembers?.filter((member) => member.id !== authorId), [mentionMembers, authorId]);
  const suggestions = useComposerSuggestions({
    id: "chat",
    draft: value,
    input: composerRef,
    people,
    specialMentions: !direct,
    onTooLong: () => setValidationError("Messages must be 4,000 characters or fewer."),
  });

  // `edit` already stored what was typed here; skip writing it again.
  const storedKeyRef = useRef<string | undefined>(draftKey);
  const stored = useRef<{ key: string; text: string } | undefined>(
    draftKey ? { key: draftKey, text: draft } : undefined,
  );
  useEffect(() => {
    if (draftKey !== storedKeyRef.current) {
      storedKeyRef.current = draftKey;
      if (!draftKey) {
        stored.current = undefined;
        return;
      }
      const loaded = readDraft(draftKey);
      stored.current = { key: draftKey, text: loaded };
      setDraft(loaded);
      return;
    }
    if (!draftKey || (stored.current?.key === draftKey && stored.current.text === draft)) return;
    saveDraft(draftKey, draft);
    stored.current = { key: draftKey, text: draft };
  }, [draftKey, draft]);
  // Typed here: kept on the device and synced to the account's other devices.
  const edit = (text: string) => {
    setDraft(text);
    if (!draftKey || draftKey !== storedKeyRef.current) return;
    editDraft(draftKey, text);
    stored.current = { key: draftKey, text };
  };
  // Typed on another device: shown with the cursor at the end, without a typing indicator.
  const latestDraft = useRef(draft);
  latestDraft.current = draft;
  const cursorToEnd = useRef(false);
  useEffect(() => {
    if (!draftKey) return;
    const stop = watchServerDrafts((applied) => {
      if (applied.threadRootId || `${applied.accountId}:${applied.channelId}` !== draftKey) return;
      if (applied.text === latestDraft.current) return;
      cursorToEnd.current = true;
      setDraft(applied.text);
    });
    // Leaving the conversation saves what is still waiting for typing to stop.
    return () => {
      stop();
      flushDraftSync();
    };
  }, [draftKey]);
  useLayoutEffect(() => {
    if (!cursorToEnd.current) return;
    cursorToEnd.current = false;
    composerRef.current?.setSelectionRange(draft.length, draft.length);
  }, [draft]);
  const editFocusId = editKey;
  useLayoutEffect(() => {
    if (!editFocusId) return;
    const input = composerRef.current;
    if (!input) return;
    input.focus();
    input.setSelectionRange(input.value.length, input.value.length);
    input.scrollTop = input.scrollHeight;
  }, [editFocusId]);
  const hasDraft = draft !== "" || editing;
  useEffect(() => {
    onDraftPresence(hasDraft);
  }, [hasDraft, onDraftPresence]);
  // A new local send clears the draft it came from, before the next paint.
  const pendingId = pendingSend && !pendingSend.threadRootId ? pendingSend.clientMessageId : undefined;
  const previousPending = useRef<string | undefined>(undefined);
  useLayoutEffect(() => {
    // Sending clears the synced draft too, at once.
    if (pendingId && pendingSend && !previousPending.current && draft && draft === pendingSend.text) edit("");
    // Renewing a pending upload changes its wire UUID, not the user's next draft.
    previousPending.current = pendingId;
  }, [pendingId]);

  const baseHeightRef = useRef(0);
  const lastMeasuredRef = useRef({ value: "", width: 0 });
  const resize = () =>
    onResize(() => {
      const composer = composerRef.current;
      if (!composer) return false;
      const height = composer.offsetHeight;
      const clientHeight = composer.clientHeight;
      const scrollHeight = composer.scrollHeight;
      const clientWidth = composer.clientWidth;
      const border = height - clientHeight;
      const prev = lastMeasuredRef.current;
      // Record initial 1-line base height when freshly mounted without an explicit inline height.
      if (baseHeightRef.current === 0 && composer.style.height === "" && scrollHeight <= clientHeight && height > 0) {
        baseHeightRef.current = height;
      }
      // Single-line typing that does not overflow needs no style writes or reflow.
      if (scrollHeight <= clientHeight && baseHeightRef.current > 0 && height <= baseHeightRef.current) {
        lastMeasuredRef.current = { value, width: clientWidth };
        return false;
      }
      // Growing drafts already expose their needed scrollHeight without collapsing to 0px.
      if (scrollHeight > clientHeight) {
        const nextHeight = scrollHeight + border;
        composer.style.height = `${nextHeight}px`;
        lastMeasuredRef.current = { value, width: clientWidth };
        return composer.offsetHeight !== height;
      }
      // Inserting non-breaking characters at the same width cannot shrink a wrapped textarea,
      // so skip the height = "0px" shrink probe (avoids 2 forced synchronous layouts per keystroke).
      if (clientWidth === prev.width && prev.value.length > 0 && value.length > prev.value.length) {
        let start = 0;
        while (start < prev.value.length && prev.value.charCodeAt(start) === value.charCodeAt(start)) start++;
        let end = 0;
        const maxEnd = prev.value.length - start;
        while (
          end < maxEnd &&
          prev.value.charCodeAt(prev.value.length - 1 - end) === value.charCodeAt(value.length - 1 - end)
        ) {
          end++;
        }
        if (start + end >= prev.value.length) {
          let hasBreak = false;
          for (let i = start, limit = value.length - end; i < limit; i++) {
            const ch = value.charCodeAt(i);
            if (ch <= 32 || ch === 45 || ch === 47 || ch === 92) {
              hasBreak = true;
              break;
            }
          }
          if (!hasBreak) {
            lastMeasuredRef.current = { value, width: clientWidth };
            return false;
          }
        }
      }
      // Collapsing the textarea to measure shrinking multi-line drafts must not shrink the form
      // for that moment: the conversation would grow and clamp its scroll position.
      const form = composer.closest("form");
      if (form) form.style.minHeight = `${form.offsetHeight}px`;
      composer.style.height = "0px";
      composer.style.height = `${composer.scrollHeight + composer.offsetHeight - composer.clientHeight}px`;
      if (form) form.style.minHeight = "";
      const next = composer.offsetHeight;
      if (value === "" && next > 0) baseHeightRef.current = next;
      lastMeasuredRef.current = { value, width: clientWidth };
      return next !== height;
    });
  const resizeRef = useRef(resize);
  resizeRef.current = resize;
  useLayoutEffect(resize, [value]);

  const preview = useLinkPreview(linkPreviews && !editing ? draft : "");
  const hasPreview = !!preview.embed;
  const shownPreview = useRef(hasPreview);
  useLayoutEffect(() => {
    if (shownPreview.current !== hasPreview) onPreviewChange?.();
    shownPreview.current = hasPreview;
  }, [hasPreview]);
  // UTF-16 length is always >= code-point count, so short drafts never reach COUNTER_START.
  const characterCount = value.length < COUNTER_START ? value.length : countCodePoints(value);
  const editCanSave = activeEdit
    ? !activeEdit.saving &&
      !activeEdit.hasFailedUpload &&
      (Boolean(editText.trim()) || activeEdit.hasMedia) &&
      characterCount <= 4_000
    : false;
  const submit = async (overrideText?: string) => {
    if (activeEdit) {
      if (activeEdit.saving || !editCanSave) return;
      setValidationError(undefined);
      await activeEdit.onSave(editText);
      return;
    }
    if (!identityReady || sending || sendRejected || pendingSend?.threadRootId) return;
    setValidationError(undefined);
    const submitted = overrideText ?? (draft.trim() ? draft : (pendingSend?.text ?? draft));
    try {
      await onSend(submitted, {
        suppressEmbeds: preview.removed(submitted),
        embeds: preview.embed && submitted === draft ? [preview.embed] : undefined,
      });
    } catch (error) {
      setValidationError(error instanceof Error ? error.message : "Message could not be sent.");
    }
  };
  const queued = useQueuedSubmit(sending, !!pendingSend && !sending);
  queued.submit.current = () => void submit();
  useImperativeHandle(ref, () => ({
    focus() {
      composerRef.current?.focus();
    },
    restore(text: string) {
      edit(text);
      composerRef.current?.focus();
    },
    submit() {
      void submit();
    },
  }));

  const chooseEmoji = (emoji: string) => {
    const input = composerRef.current;
    const start = input?.selectionStart ?? value.length;
    if (!input?.replaceText(start, input.selectionEnd, emoji)) {
      setValidationError("Messages must be 4,000 characters or fewer.");
    }
  };
  /** Send shows only with something to send: text, files, a voice message or a send to retry. */
  const sendable = editing
    ? editCanSave
    : !!draft.trim() || !!attachments?.drafts.length || !!(pendingSend && !pendingSend.threadRootId);
  const showsSchedule = !editing && !!onSchedule;
  const schedulable =
    showsSchedule &&
    identityReady &&
    !pendingSend &&
    !sending &&
    !sendRejected &&
    (!!draft.trim() || !!attachments?.drafts.length);
  const schedule = async (at: number, timeZone: string) => {
    setValidationError(undefined);
    const submitted = draft;
    try {
      await onSchedule?.(submitted, at, timeZone, { suppressEmbeds: preview.removed(submitted) });
    } catch (failure) {
      const message = failure instanceof Error ? failure.message : "Message could not be scheduled.";
      setValidationError(message);
      throw new Error(message);
    }
    // Text typed meanwhile stays; what was scheduled leaves the composer and its synced draft.
    if (latestDraft.current === submitted) edit("");
    onTyping(false);
  };
  const error = validationError ?? attachments?.error;
  const canAttach = !!attachments?.enabled;
  const showsPlus = !!attachments || showsSchedule;
  const voice = useVoiceRecorder({
    voice: attachments?.voice,
    // One send at a time: a voice message waits for the pending one.
    disabled:
      !canAttach ||
      disabled ||
      !!activeEdit?.saving ||
      (!editing && (!identityReady || sending || sendRejected || !!pendingSend)),
    hasDraft: !!value.trim(),
    returnFocus: composerRef,
    onSendText: editing ? undefined : (text) => void submit(text),
  });
  // Width changes rewrap the draft; re-attach if voicePill unmounted the textarea.
  const hasVoicePill = !!voice.voicePill;
  useLayoutEffect(() => {
    const composer = composerRef.current;
    if (!composer) return;
    let width = composer.clientWidth;
    const observer = new ResizeObserver(() => {
      if (composer.clientWidth === width) return;
      width = composer.clientWidth;
      resizeRef.current();
    });
    observer.observe(composer);
    return () => observer.disconnect();
  }, [hasVoicePill]);

  const clearSendHold = () => {
    if (sendHoldTimer.current !== undefined) {
      clearTimeout(sendHoldTimer.current);
      sendHoldTimer.current = undefined;
    }
  };

  useEffect(() => () => clearSendHold(), []);

  return (
    <>
      {activeEdit?.error && (
        <div className="chat-inline-error chat-edit-error" role="alert">
          <span>{activeEdit.error}</span>{" "}
          <button type="button" disabled={activeEdit.saving} onClick={() => void activeEdit.onReload()}>
            Discard draft and load latest
          </button>
        </div>
      )}
      {error && (
        <p className="chat-inline-error" role="alert">
          {error}
        </p>
      )}
      {voice.notice}
      {attachments?.sendWaiting && <UploadWaitNotice editing={editing} />}
      <div
        className="chat-composer-shell"
        data-reply={editing || replyDraft ? "true" : undefined}
        data-editing={editing ? "true" : undefined}
      >
        {activeEdit ? <EditDraftBanner edit={activeEdit} /> : replyDraft}
        {(attachments || activeEdit?.gif) && (
          <DraftAttachments
            drafts={attachments?.drafts ?? EMPTY_DRAFTS}
            gif={activeEdit?.gif}
            onRemoveGif={activeEdit?.saving ? undefined : activeEdit?.onRemoveGif}
            onRemove={activeEdit?.saving ? undefined : attachments?.onRemove}
            onRetry={attachments?.onRetry}
            onToggleSpoiler={sending || activeEdit?.saving ? undefined : attachments?.onToggleSpoiler}
            editing={attachments?.editing}
          />
        )}
        {voice.voicePill ?? (
          <form
            data-attach={showsPlus || undefined}
            data-voice={!!attachments?.voice || undefined}
            data-dictating={voice.dictating}
            data-send={sendable || editing || undefined}
            onSubmit={(event) => {
              event.preventDefault();
              // Send leaves once the draft clears: keep a keyboard user's focus in the draft.
              if (document.activeElement instanceof HTMLButtonElement) composerRef.current?.focus();
              void submit();
            }}
          >
            {showsPlus && (
              <AttachmentPicker
                title={
                  attachments && !canAttach
                    ? (attachments.disabledReason ?? "Checking file uploads…")
                    : attachments && attachments.drafts.length >= MAX_ATTACHMENTS
                      ? `You can attach up to ${MAX_ATTACHMENTS} files.`
                      : !attachments && showsSchedule
                        ? "Schedule message"
                        : "Attach files"
                }
                disabled={
                  (!canAttach && !(showsSchedule && identityReady)) ||
                  disabled ||
                  !!activeEdit?.saving ||
                  !!voice.dictating
                }
                filesEnabled={!!attachments && canAttach}
                count={attachments?.drafts.length ?? 0}
                onAdd={attachments?.onAdd}
                onVoiceNote={attachments ? voice.startVoiceNote : undefined}
                voiceNoteDisabled={!!attachments?.voice?.blockedReason || !!voice.active}
                voiceNoteReason={attachments?.voice?.blockedReason}
                onSchedule={showsSchedule ? () => setScheduleOpen(true) : undefined}
                scheduleDisabled={!schedulable || !!attachments?.sendWaiting}
                scheduleReason={schedulable ? undefined : "Type a message to schedule"}
              />
            )}
            <span id="chat-message-label" className="sr-only">
              {editing ? "Edit message" : `Message ${channelName}`}
            </span>
            {suggestions.popup}
            <MentionTextarea
              ref={composerRef}
              id="chat-message"
              aria-labelledby="chat-message-label"
              people={people}
              specialMentions={!direct}
              rows={1}
              value={value}
              disabled={disabled || !!activeEdit?.saving}
              enterKeyHint={editing ? "done" : "send"}
              aria-describedby="chat-composer-hint"
              {...suggestions.textarea}
              placeholder={
                voice.dictating === "empty"
                  ? ""
                  : editing
                    ? "Edit message"
                    : `Message ${direct ? "" : "#"}${channelName}`
              }
              onValueChange={(nextValue, input) => {
                // Echo of a value set from outside (a restore or a draft from another
                // device): not an edit, so no save and no typing indicator.
                if (nextValue === value) return;
                if (activeEdit) {
                  setEditInput({ key: editKey, text: nextValue });
                  suggestions.change(input);
                  setValidationError(undefined);
                  return;
                }
                edit(nextValue);
                queued.cancel();
                suggestions.change(input);
                setValidationError(undefined);
                onTyping(!!nextValue.trim());
              }}
              onBlur={() => {
                suggestions.blur();
                if (!editing) onTyping(false);
              }}
              onPaste={(event) => {
                if (event.clipboardData.files.length && canAttach && !disabled && !activeEdit?.saving) {
                  event.preventDefault();
                  attachments.onAdd([...event.clipboardData.files]);
                }
              }}
              onKeyDown={(event) => {
                if (suggestions.keyDown(event)) return;
                if (event.key === "Escape" && !event.nativeEvent.isComposing) {
                  if (activeEdit) {
                    event.preventDefault();
                    if (!activeEdit.saving) activeEdit.onCancel();
                    return;
                  }
                  if (onCancelReply) {
                    event.preventDefault();
                    onCancelReply();
                    return;
                  }
                }
                if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
                  event.preventDefault();
                  if (activeEdit) void submit();
                  else if (sending) queued.queue();
                  else void submit();
                }
                if (!editing && editLastKey(event, draft, !!attachments?.drafts.length) && onEditLast?.())
                  event.preventDefault();
              }}
            />
            {voice.inline ?? (
              <div className="chat-composer-tools">
                <EmojiButton
                  disabled={disabled || !!activeEdit?.saving}
                  onSelect={chooseEmoji}
                  returnFocus={composerRef}
                  gifDisabled={editing ? !!activeEdit.saving : !identityReady || sending || !!pendingSend}
                  onSendGif={
                    editing
                      ? activeEdit.onSelectGif
                      : onSendGif
                        ? (gif, query) => {
                            setValidationError(undefined);
                            void Promise.resolve(onSendGif(gif, query)).catch((error: unknown) =>
                              setValidationError(error instanceof Error ? error.message : "GIF could not be sent."),
                            );
                          }
                        : undefined
                  }
                />
                {voice.button}
                {editing ? (
                  <button
                    type="submit"
                    className="chat-composer-send chat-composer-save"
                    aria-label="Save changes"
                    title="Save changes (Enter)"
                    disabled={disabled || activeEdit.saving || !editCanSave || attachments?.sendWaiting}
                    onMouseDown={(event) => event.preventDefault()}
                  >
                    <Check size={16} aria-hidden="true" />
                  </button>
                ) : (
                  /* Touch layouts swap Mic -> Send in one clean trailing slot;
                    long-pressing Send opens Schedule message when available. */
                  sendable && (
                    <button
                      type="submit"
                      className="chat-composer-send chat-composer-send-touch"
                      aria-label="Send message"
                      title={schedulable ? "Send (hold to schedule)" : "Send"}
                      disabled={disabled || !identityReady || sending || sendRejected || attachments?.sendWaiting}
                      // Keep the keyboard open: tapping send must not blur the textarea.
                      onMouseDown={(event) => event.preventDefault()}
                      onClick={(event) => {
                        if (sendLongPressed.current) {
                          event.preventDefault();
                          sendLongPressed.current = false;
                        }
                      }}
                      onPointerDown={(event) => {
                        sendLongPressed.current = false;
                        if (!schedulable || attachments?.sendWaiting || event.button !== 0) return;
                        clearSendHold();
                        sendHoldTimer.current = setTimeout(() => {
                          sendHoldTimer.current = undefined;
                          sendLongPressed.current = true;
                          haptics.hold();
                          setScheduleOpen(true);
                        }, 500);
                      }}
                      onPointerUp={clearSendHold}
                      onPointerCancel={clearSendHold}
                      onPointerLeave={clearSendHold}
                      onContextMenu={(event) => {
                        if (schedulable && !attachments?.sendWaiting) event.preventDefault();
                      }}
                    >
                      <Send size={16} aria-hidden="true" />
                    </button>
                  )
                )}
              </div>
            )}
            {/* Inside the input's frame, under the draft, so it reads as part of the message. */}
            {preview.embed && (
              <div className="chat-composer-preview">
                <DraftEmbed embed={preview.embed} onRemove={preview.remove} />
              </div>
            )}
            <span id="chat-composer-hint" className="sr-only">
              Type : to find emoji or @ to mention someone. Up and Down choose; Enter or Tab inserts; Escape closes
              suggestions. Enter to send. Shift+Enter for a new line. Up in an empty message edits your last one.
            </span>
            {characterCount >= COUNTER_START && (
              <small className="chat-counter" style={{ color: counterColor(characterCount) }}>
                {characterCount.toLocaleString()} / 4,000
              </small>
            )}
          </form>
        )}
      </div>
      {showsSchedule && scheduleOpen && (
        <LazyBoundary>
          <ScheduleDialogModal
            open
            channelId={channelId}
            onClose={() => {
              setScheduleOpen(false);
              composerRef.current?.focus();
            }}
            onSchedule={schedule}
          />
        </LazyBoundary>
      )}
    </>
  );
});

export default Composer;
