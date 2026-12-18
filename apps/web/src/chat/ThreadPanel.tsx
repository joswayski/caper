import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { ArrowLeft, Bell, BellOff, Check, Send, X } from "lucide-react";
import { Virtuoso, type VirtuosoHandle } from "react-virtuoso";
import AttachmentPicker from "./AttachmentPicker.tsx";
import SquishyCaper from "../components/SquishyCaper";
import MessageSkeleton from "./MessageSkeleton.tsx";
import {
  cachedThreadSubscription,
  getThreadSubscription,
  setThreadSubscription,
  type ChatClient,
  type ChatViewState,
  type PendingChatMessage,
  type ThreadSubscriptionInfo,
  type ThreadSubscriptionState,
} from "./client.ts";
import { DraftAttachments } from "./Attachments.tsx";
import {
  countCodePoints,
  EditDraftBanner,
  editLastKey,
  UploadWaitNotice,
  useLinkPreview,
  useQueuedSubmit,
  type ComposerAttachments,
  type ComposerEdit,
} from "./Composer.tsx";
import DropOverlay from "./DropOverlay.tsx";
import JumpToLatest from "./JumpToLatest.tsx";
import { useComposerOverlap, useTimelineViewportResize } from "./useComposerOverlap.ts";
import { carriesFiles } from "./drop.ts";
import { MAX_ATTACHMENTS } from "./uploads.ts";
import { COUNTER_START, counterColor } from "./counter.ts";
import { useComposerSuggestions } from "./ComposerSuggestions.tsx";
import {
  editThreadDraft,
  flushDraftSync,
  readThreadDrafts,
  saveThreadDrafts,
  watchServerDrafts,
  type ThreadDraft,
} from "./drafts.ts";
import { useArrivalTap, type Arrivals } from "./arrivals.ts";
import { DraftEmbed } from "./Embeds.tsx";
import type { ChatEmbed } from "./embeds.ts";
import EmojiButton from "./EmojiButton.tsx";
import type { ChatGif } from "./klipy.ts";
import MentionTextarea, { type ComposerInput } from "./MentionTextarea.tsx";
import type { MentionCandidate } from "./mentions.ts";
import { sequence, type ChatMessage, type ChatReplyReference } from "./types.ts";
import { ReplyDraft } from "./Replies.tsx";
import { useTimelineKeyboardDismiss } from "./useTimelineKeyboardDismiss.ts";
import { motionMs, useTimelineMotion } from "./useTimelineMotion.ts";
import { useVoiceRecorder } from "./VoiceRecorder.tsx";

const DEFAULT_WIDTH = 400;
const MIN_WIDTH = 300;
const MAX_WIDTH = 600;
const WIDTH_KEY = "caper:thread-panel-width";
const NARROW_WIDTH = 440;
const THREAD_INCREASE_VIEWPORT_BY = { top: 400, bottom: 400 };
const computeThreadItemKey = (_index: number, message: ChatMessage | PendingChatMessage) => message.clientMessageId;
/** Phones and tablets: opening a thread to read it must not raise the keyboard (Reply focuses on purpose). */
const touchLayout = () => window.matchMedia("(max-width: 760px), (pointer: coarse)").matches;

interface ThreadComposerProps {
  accountId?: string;
  rootId?: string;
  channelId?: string;
  channelName: string;
  direct: boolean;
  readOnly: boolean;
  readOnlyNotice?: string;
  phase: ChatViewState["phase"];
  sessionError?: string;
  sendError?: string;
  sendRejected?: boolean;
  pendingSend?: PendingChatMessage;
  pending?: PendingChatMessage;
  authorId?: string;
  threadLoading?: boolean;
  threadHasNewer?: boolean;
  client?: ChatClient;
  mentionPeople?: MentionCandidate[];
  specialMentions: boolean;
  replyTo?: ChatReplyReference;
  attachments?: ComposerAttachments;
  onSend: (
    text: string,
    broadcast: boolean,
    preview: { suppressEmbeds?: boolean; embeds?: ChatEmbed[] },
  ) => Promise<unknown>;
  linkPreviews: boolean;
  onSendGif?: (gif: ChatGif, query: string, broadcast: boolean) => Promise<unknown>;
  onReplyChange: (reference?: ChatReplyReference) => void;
  blockedIds: ReadonlySet<string>;
  onEditLast?: () => boolean;
  edit?: ComposerEdit;
  scrollRef: RefObject<HTMLDivElement | null>;
  followRef: RefObject<boolean>;
  frameRef: (element: HTMLDivElement | null) => void;
}

const ThreadComposer = memo(function ThreadComposer({
  accountId,
  rootId,
  channelId,
  channelName,
  direct,
  readOnly,
  readOnlyNotice,
  phase,
  sessionError,
  sendError,
  sendRejected,
  pendingSend,
  pending,
  authorId,
  threadLoading,
  threadHasNewer,
  client,
  mentionPeople,
  specialMentions,
  replyTo,
  attachments,
  onSend,
  linkPreviews,
  onSendGif,
  onReplyChange,
  blockedIds,
  onEditLast,
  edit: activeEdit,
  scrollRef,
  followRef,
  frameRef,
}: ThreadComposerProps) {
  // Kept in the account's saved drafts, so switching conversations or reloading never drops a reply.
  const [drafts, setDrafts] = useState<Record<string, ThreadDraft>>(() => readThreadDrafts(accountId));
  const persistedDrafts = useRef<{ accountId: string | undefined; drafts: Record<string, ThreadDraft> }>({
    accountId,
    drafts,
  });
  const draftSaveRef = useRef<{ accountId?: string; drafts: Record<string, ThreadDraft>; dirty: boolean }>({
    accountId,
    drafts,
    dirty: false,
  });
  const flushThreadDrafts = useCallback(() => {
    if (!draftSaveRef.current.dirty) return;
    draftSaveRef.current.dirty = false;
    persistedDrafts.current = { accountId: draftSaveRef.current.accountId, drafts: draftSaveRef.current.drafts };
    saveThreadDrafts(draftSaveRef.current.accountId, draftSaveRef.current.drafts);
  }, []);
  useEffect(() => {
    if (draftSaveRef.current.dirty && draftSaveRef.current.accountId !== accountId) flushThreadDrafts();
    draftSaveRef.current.accountId = accountId;
    draftSaveRef.current.drafts = drafts;
    if (persistedDrafts.current.accountId === accountId && persistedDrafts.current.drafts === drafts) {
      draftSaveRef.current.dirty = false;
      return;
    }
    draftSaveRef.current.dirty = true;
    const timer = setTimeout(flushThreadDrafts, 300);
    return () => clearTimeout(timer);
  }, [accountId, drafts, flushThreadDrafts]);
  useEffect(() => {
    const onVisibility = () => {
      if (document.visibilityState === "hidden") flushThreadDrafts();
    };
    window.addEventListener("pagehide", flushThreadDrafts);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.removeEventListener("pagehide", flushThreadDrafts);
      document.removeEventListener("visibilitychange", onVisibility);
      flushThreadDrafts();
    };
  }, [flushThreadDrafts]);
  const [validation, setValidation] = useState<string>();
  const composer = useRef<ComposerInput>(null);
  const canAttach = !!attachments?.enabled;
  const editing = !!activeEdit;
  const editKey = activeEdit ? `${activeEdit.messageId}:${activeEdit.focusKey}` : undefined;
  const [editDraft, setEditDraft] = useState<{ key?: string; text: string }>(() => ({
    key: editKey,
    text: activeEdit?.text ?? "",
  }));
  const editText = editKey ? (editDraft.key === editKey ? editDraft.text : activeEdit!.text) : "";
  const draft = rootId ? (drafts[rootId] ?? { text: "", broadcast: false }) : { text: "", broadcast: false };
  const inputText = activeEdit ? editText : draft.text;
  const preview = useLinkPreview(linkPreviews && !readOnly && !editing ? draft.text : "");
  const hasPreview = !!preview.embed;
  // The card grows the composer; a reader at the latest reply stays there.
  useLayoutEffect(() => {
    if (followRef.current && scrollRef.current && !threadHasNewer)
      scrollRef.current.scrollTop = scrollRef.current.scrollHeight;
  }, [hasPreview, followRef, scrollRef, threadHasNewer]);
  // Start at one line like the channel composer, growing for typed or wrapped text.
  const baseHeightRef = useRef(0);
  const sizedFor = useRef<string>(undefined);
  const resizeComposer = useRef<() => void>(undefined);
  const update = (change: Partial<typeof draft>) => {
    if (rootId) {
      const next = { ...draft, ...change, ...(channelId ? { channelId } : {}) };
      const synced = change.text !== undefined && !!channelId && !!accountId;
      // The text syncs to the account's other devices; "also send to channel" stays here.
      if (synced) editThreadDraft(accountId, channelId, rootId, next);
      setDrafts((current) => {
        const updated = { ...current, [rootId]: next };
        if (synced) persistedDrafts.current = { accountId, drafts: updated };
        return updated;
      });
    }
    setValidation(undefined);
  };
  // Replies typed on another device: every root is kept current (this map is
  // saved whole), and the open one shows it with the cursor at the end.
  const cursorToEnd = useRef(false);
  const openRoot = useRef(rootId);
  openRoot.current = rootId;
  useEffect(() => {
    if (!accountId) return;
    return watchServerDrafts((applied) => {
      const root = applied.threadRootId;
      if (applied.accountId !== accountId || !root) return;
      setDrafts((current) => {
        if ((current[root]?.text ?? "") === applied.text) return current;
        if (root === openRoot.current) cursorToEnd.current = true;
        const updated = {
          ...current,
          [root]: { text: applied.text, broadcast: current[root]?.broadcast ?? false, channelId: applied.channelId },
        };
        persistedDrafts.current = { accountId, drafts: updated };
        return updated;
      });
    });
  }, [accountId]);
  useLayoutEffect(() => {
    if (!cursorToEnd.current) return;
    cursorToEnd.current = false;
    composer.current?.setSelectionRange(draft.text.length, draft.text.length);
  }, [draft.text]);
  useLayoutEffect(() => {
    if (!editKey) return;
    const input = composer.current;
    if (!input) return;
    input.focus();
    input.setSelectionRange(input.value.length, input.value.length);
    input.scrollTop = input.scrollHeight;
  }, [editKey]);
  useEffect(() => {
    setValidation(undefined);
    if (rootId && !touchLayout()) composer.current?.focus();
  }, [rootId]);
  useEffect(() => {
    if (rootId && !threadLoading && !touchLayout()) composer.current?.focus();
  }, [rootId, threadLoading]);
  // Leaving a thread saves what is still waiting for typing to stop.
  useEffect(() => () => flushDraftSync(), [rootId]);
  // Before paint, as the channel composer does, so a sent reply never shows in
  // both the pending row and the box.
  useLayoutEffect(() => {
    if (!pending) return;
    const root = pending.threadRootId!;
    // "Also send to channel" applies to one reply, so it resets with the draft.
    const cleared = { text: "", broadcast: false };
    // Sending clears the synced reply too, at once.
    if (drafts[root]?.text && drafts[root].text === pending.text && channelId)
      editThreadDraft(accountId, channelId, root, cleared);
    setDrafts((current) => {
      const old = current[root] ?? cleared;
      return old.text === pending.text ? { ...current, [root]: cleared } : current;
    });
  }, [pending?.clientMessageId]);
  const chooseEmoji = (emoji: string) => {
    const input = composer.current;
    const start = input?.selectionStart ?? inputText.length;
    if (!input?.replaceText(start, input.selectionEnd, emoji)) {
      setValidation("Messages must be 4,000 characters or fewer.");
    }
  };
  const suggestions = useComposerSuggestions({
    id: "chat-thread",
    draft: inputText,
    input: composer,
    people: mentionPeople,
    specialMentions,
    onTooLong: () => setValidation("Messages must be 4,000 characters or fewer."),
  });
  const threadVoice = attachments?.voice;
  const sending = !!pendingSend && !sendError;
  const queued = useQueuedSubmit(sending, !!pendingSend && !sending);
  const count = inputText.length < COUNTER_START ? inputText.length : countCodePoints(inputText);
  const editCanSave = activeEdit
    ? !activeEdit.saving &&
      !activeEdit.hasFailedUpload &&
      (Boolean(editText.trim()) || activeEdit.hasMedia) &&
      count <= 4_000
    : false;
  const blocked = !!pendingSend && !pending;
  /** Send shows only with something to send: text, files, a voice message or a reply to retry. */
  const sendable = editing ? editCanSave : !!pending || !!draft.text.trim() || !!attachments?.drafts.length;
  const submit = async (overrideText?: string) => {
    if (activeEdit) {
      if (activeEdit.saving || !editCanSave) return;
      setValidation(undefined);
      await activeEdit.onSave(editText);
      return;
    }
    if (!client || readOnly || blocked || sending || sendRejected || phase !== "ready" || threadLoading) return;
    try {
      if (pending && scrollRef.current) {
        followRef.current = true;
        scrollRef.current.scrollTop = scrollRef.current.scrollHeight;
      }
      const submitted = overrideText ?? pending?.text ?? draft.text;
      await onSend(submitted, pending?.broadcast ?? draft.broadcast, {
        suppressEmbeds: preview.removed(submitted),
        embeds: preview.embed && submitted === draft.text ? [preview.embed] : undefined,
      });
    } catch (error) {
      setValidation(error instanceof Error ? error.message : "Reply could not be sent.");
    }
  };
  const voice = useVoiceRecorder({
    voice: threadVoice
      ? editing
        ? threadVoice
        : {
            ...threadVoice,
            // A voice reply follows the "Also send to" choice like a typed one.
            onRecorded: (recording) => threadVoice.onRecorded(recording, { broadcast: draft.broadcast }),
            onSendVoice: (recording) =>
              (threadVoice.onSendVoice ?? threadVoice.onRecorded)(recording, { broadcast: draft.broadcast }),
          }
      : undefined,
    disabled:
      !canAttach ||
      readOnly ||
      phase !== "ready" ||
      !!threadLoading ||
      !!activeEdit?.saving ||
      (!editing && !!pendingSend) ||
      !client,
    hasDraft: !!inputText.trim(),
    returnFocus: composer,
    onSendText: editing ? undefined : (text) => void submit(text),
  });
  const hasVoicePill = !!voice.voicePill;
  useLayoutEffect(() => {
    const input = composer.current;
    if (!input) return;
    baseHeightRef.current = 0;
    const key = `${rootId}:${readOnly}:${threadHasNewer}`;
    let prevInputValue = input.value;
    const resizeInput = (widthChanged = false) => {
      const sameContext = sizedFor.current === key;
      const curValue = input.value;
      const prevValue = prevInputValue;
      prevInputValue = curValue;
      const height = input.offsetHeight;
      const clientHeight = input.clientHeight;
      const scrollHeight = input.scrollHeight;
      const border = height - clientHeight;
      if (!sameContext) baseHeightRef.current = 0;
      // Single-line typing that does not overflow needs no style writes or reflow.
      if (sameContext && scrollHeight <= clientHeight && baseHeightRef.current > 0 && height <= baseHeightRef.current)
        return;
      const before = sameContext ? input.style.height : undefined;
      sizedFor.current = key;
      // Growing drafts already expose their needed scrollHeight without collapsing to 0px.
      if (sameContext && scrollHeight > clientHeight) {
        input.style.height = `${scrollHeight + border}px`;
        if (input.offsetHeight !== height && followRef.current && scrollRef.current && !threadHasNewer)
          scrollRef.current.scrollTop = scrollRef.current.scrollHeight;
        return;
      }
      if (
        sameContext &&
        !widthChanged &&
        prevValue.length > 0 &&
        curValue.length >= prevValue.length &&
        (curValue.startsWith(prevValue) || curValue.endsWith(prevValue))
      ) {
        return;
      }
      const form = input.closest("form");
      if (form) form.style.minHeight = `${form.offsetHeight}px`;
      input.style.height = "0px";
      input.style.height = `${input.scrollHeight + input.offsetHeight - input.clientHeight}px`;
      if (form) form.style.minHeight = "";
      if (input.value === "" && input.offsetHeight > 0) baseHeightRef.current = input.offsetHeight;
      // Most keystrokes keep the height; only a new line moves the replies above.
      if (input.style.height !== before && followRef.current && scrollRef.current && !threadHasNewer)
        scrollRef.current.scrollTop = scrollRef.current.scrollHeight;
    };
    resizeComposer.current = () => resizeInput(false);
    resizeInput(true);
    let width = input.clientWidth;
    const observer = new ResizeObserver(() => {
      if (input.clientWidth === width) return;
      width = input.clientWidth;
      resizeInput(true);
    });
    observer.observe(input);
    return () => {
      observer.disconnect();
      if (resizeComposer.current === resizeInput) resizeComposer.current = undefined;
    };
  }, [rootId, readOnly, threadHasNewer, hasVoicePill, followRef, scrollRef]);
  useLayoutEffect(() => {
    resizeComposer.current?.();
  }, [inputText]);
  queued.submit.current = () => void submit();
  return (
    <div className="chat-composer chat-thread-composer" ref={frameRef}>
      {readOnly ? (
        <p className="chat-thread-readonly">
          {readOnlyNotice ?? (direct ? "You can’t reply in this conversation." : "Join the channel to reply.")}
        </p>
      ) : (
        <>
          {sessionError && (
            <p className="chat-inline-error" role="alert">
              {sessionError}{" "}
              <button type="button" onClick={() => client?.retrySession()}>
                Reconnect
              </button>
            </p>
          )}
          {activeEdit?.error && (
            <div className="chat-inline-error chat-edit-error" role="alert">
              <span>{activeEdit.error}</span>{" "}
              <button type="button" disabled={activeEdit.saving} onClick={() => void activeEdit.onReload()}>
                Discard draft and load latest
              </button>
            </div>
          )}
          {(validation ?? attachments?.error) && (
            <p className="chat-inline-error" role="alert">
              {validation ?? attachments?.error}
            </p>
          )}
          {pending && sendError && (
            <p className="chat-inline-error" role="alert">
              {sendRejected ? "Not sent." : "May not have sent."} {sendError}{" "}
              {sendRejected ? (
                <>
                  <button
                    type="button"
                    disabled={!!draft.text}
                    onClick={() => {
                      const broadcast = pending.broadcast ?? false;
                      onReplyChange(pending.replyTo);
                      const text = client?.discardRejected();
                      if (text !== undefined) update({ text, broadcast });
                    }}
                  >
                    Edit
                  </button>
                  <button type="button" onClick={() => client?.discardRejected()}>
                    Dismiss
                  </button>
                </>
              ) : (
                <>
                  <button type="button" onClick={() => void submit()}>
                    Retry send
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      const text = client?.dismissPending();
                      if (text && !draft.text) update({ text });
                    }}
                  >
                    Dismiss
                  </button>
                </>
              )}
            </p>
          )}
          {blocked && sendError && (
            <p className="chat-inline-error">Confirm or dismiss the pending message before sending a reply.</p>
          )}
          {voice.notice}
          {attachments?.sendWaiting && <UploadWaitNotice editing={editing} />}
          <div
            className="chat-composer-shell chat-thread-composer-shell"
            data-reply={editing || replyTo ? "true" : undefined}
            data-editing={editing ? "true" : undefined}
          >
            {activeEdit ? (
              <EditDraftBanner edit={activeEdit} />
            ) : (
              replyTo && (
                <ReplyDraft
                  reference={replyTo}
                  hidden={blockedIds.has(replyTo.author.id) && replyTo.author.id !== authorId}
                  onCancel={() => onReplyChange(undefined)}
                />
              )
            )}
            {(attachments || activeEdit?.gif) && (
              <DraftAttachments
                drafts={attachments?.drafts ?? []}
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
                className="chat-thread-send-row"
                data-attach={!!attachments || undefined}
                data-voice={!!attachments?.voice || undefined}
                data-dictating={voice.dictating}
                data-send={sendable || editing || undefined}
                onSubmit={(event) => {
                  event.preventDefault();
                  // Send leaves once the draft clears: keep a keyboard user's focus in the draft.
                  if (document.activeElement instanceof HTMLButtonElement) composer.current?.focus();
                  void submit();
                }}
              >
                {!editing && (
                  <label className="chat-thread-broadcast">
                    <input
                      type="checkbox"
                      checked={pending?.broadcast ?? draft.broadcast}
                      disabled={!!pending}
                      onChange={(event) => update({ broadcast: event.target.checked })}
                    />
                    <span>
                      Also send to <strong>{direct ? channelName : `#${channelName}`}</strong>
                    </span>
                  </label>
                )}
                {attachments && (
                  <AttachmentPicker
                    title={
                      !canAttach
                        ? (attachments.disabledReason ?? "Checking file uploads…")
                        : attachments.drafts.length >= MAX_ATTACHMENTS
                          ? `You can attach up to ${MAX_ATTACHMENTS} files.`
                          : "Attach files"
                    }
                    disabled={!canAttach || !!activeEdit?.saving || !!voice.dictating}
                    count={attachments.drafts.length}
                    onAdd={attachments.onAdd}
                    onVoiceNote={voice.startVoiceNote}
                    voiceNoteDisabled={!!attachments.voice?.blockedReason || !!voice.active}
                    voiceNoteReason={attachments.voice?.blockedReason}
                  />
                )}
                <span id="chat-thread-reply-label" className="sr-only">
                  {editing ? "Edit message" : "Reply to thread"}
                </span>
                {suggestions.popup}
                <MentionTextarea
                  key={rootId}
                  ref={composer}
                  id="chat-thread-reply"
                  aria-labelledby="chat-thread-reply-label"
                  people={mentionPeople}
                  specialMentions={specialMentions}
                  rows={1}
                  value={inputText}
                  placeholder={voice.dictating === "empty" ? "" : editing ? "Edit message" : "Reply to thread…"}
                  enterKeyHint={editing ? "done" : "send"}
                  aria-describedby="chat-thread-composer-hint"
                  {...suggestions.textarea}
                  // Typing can start while history loads; submit still waits for it.
                  disabled={phase !== "ready" || !!activeEdit?.saving}
                  onValueChange={(value, input) => {
                    // Echo of a value set from outside (another thread or device): not an edit.
                    if (value === inputText) return;
                    if (activeEdit) {
                      setEditDraft({ key: editKey, text: value });
                      suggestions.change(input);
                      setValidation(undefined);
                      return;
                    }
                    update({ text: value });
                    queued.cancel();
                    suggestions.change(input);
                  }}
                  onBlur={suggestions.blur}
                  onPaste={(event) => {
                    if (event.clipboardData.files.length && canAttach && !activeEdit?.saving) {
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
                      if (replyTo) {
                        event.preventDefault();
                        onReplyChange(undefined);
                        return;
                      }
                    }
                    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
                      event.preventDefault();
                      if (activeEdit) void submit();
                      else if (sending) queued.queue();
                      else void submit();
                    }
                    if (!editing && editLastKey(event, draft.text, !!attachments?.drafts.length) && onEditLast?.())
                      event.preventDefault();
                  }}
                />
                <span id="chat-thread-composer-hint" className="sr-only">
                  Type : to find emoji or @ to mention someone. Up and Down choose; Enter or Tab inserts; Escape closes
                  suggestions. Enter to send. Shift+Enter for a new line. Up in an empty reply edits your last one.
                </span>
                {voice.inline ?? (
                  <div className="chat-thread-tools">
                    <EmojiButton
                      disabled={phase !== "ready" || !!threadLoading || !!activeEdit?.saving}
                      onSelect={chooseEmoji}
                      returnFocus={composer}
                      gifDisabled={
                        editing ? !!activeEdit.saving : !client || readOnly || !!pendingSend || !!sendRejected
                      }
                      onSendGif={
                        editing
                          ? activeEdit.onSelectGif
                          : onSendGif
                            ? (gif, query) => {
                                setValidation(undefined);
                                onSendGif(gif, query, draft.broadcast).catch((error: unknown) =>
                                  setValidation(error instanceof Error ? error.message : "GIF could not be sent."),
                                );
                              }
                            : undefined
                      }
                    />
                    {voice.button}
                  </div>
                )}
                {editing ? (
                  <button
                    type="submit"
                    className="chat-composer-save"
                    disabled={activeEdit.saving || !editCanSave || phase !== "ready" || attachments?.sendWaiting}
                    aria-label="Save changes"
                    title="Save changes (Enter)"
                    onMouseDown={(event) => event.preventDefault()}
                  >
                    <Check size={18} aria-hidden="true" />
                  </button>
                ) : (
                  sendable &&
                  !voice.dictating && (
                    <button
                      type="submit"
                      disabled={
                        sending ||
                        blocked ||
                        sendRejected ||
                        phase !== "ready" ||
                        threadLoading ||
                        attachments?.sendWaiting
                      }
                      aria-label="Send reply"
                      // Keep the keyboard open: tapping send must not blur the draft.
                      onMouseDown={(event) => event.preventDefault()}
                    >
                      <Send size={18} />
                    </button>
                  )
                )}
                {count >= COUNTER_START && (
                  <small className="chat-counter" style={{ color: counterColor(count) }}>
                    {count.toLocaleString()} / 4,000
                  </small>
                )}
                {preview.embed && (
                  <div className="chat-composer-preview">
                    <DraftEmbed embed={preview.embed} onRemove={preview.remove} />
                  </div>
                )}
              </form>
            )}
          </div>
        </>
      )}
    </div>
  );
});

function ThreadPanel({
  accountId,
  state,
  client,
  channelName,
  direct = false,
  readOnly,
  readOnlyNotice,
  readActive = true,
  mentionPeople,
  specialMentions,
  replyTo,
  attachments,
  onSend,
  linkPreviews = false,
  onSendGif,
  onReplyChange,
  blockedIds,
  renderMessage,
  arrivals,
  onEditLast,
  edit: activeEdit,
  onClose,
}: {
  /** Whose saved replies to restore and keep; none in the signed-out simulation. */
  accountId?: string;
  state: ChatViewState;
  client?: ChatClient;
  channelName: string;
  direct?: boolean;
  readOnly: boolean;
  /** Replaces the default read-only line, such as a missing permission to send. */
  readOnlyNotice?: string;
  readActive?: boolean;
  /** People `@` can suggest, without the author; undefined until loaded. */
  mentionPeople?: MentionCandidate[];
  specialMentions: boolean;
  replyTo?: ChatReplyReference;
  attachments?: ComposerAttachments;
  onSend: (
    text: string,
    broadcast: boolean,
    preview: { suppressEmbeds?: boolean; embeds?: ChatEmbed[] },
  ) => Promise<unknown>;
  /** Shows the first link's preview card under the draft, as the channel composer does. */
  linkPreviews?: boolean;
  /** Sends a KLIPY GIF as its own reply; the draft stays. */
  onSendGif?: (gif: ChatGif, query: string, broadcast: boolean) => Promise<unknown>;
  onReplyChange: (reference?: ChatReplyReference) => void;
  blockedIds: ReadonlySet<string>;
  /** Renders confirmed replies and the viewer's pending one alike. */
  renderMessage: (
    index: number,
    message: ChatMessage | PendingChatMessage,
    inThread: boolean,
    previous?: ChatMessage | PendingChatMessage,
    next?: ChatMessage | PendingChatMessage,
  ) => ReactNode;
  /** Shared with the channel list, whose rows render through `renderMessage`. */
  arrivals: Arrivals;
  /** Up in an empty reply: opens the viewer's newest message in this thread to edit, if any. */
  onEditLast?: () => boolean;
  /** Active inline message edit in this thread's composer. */
  edit?: ComposerEdit;
  onClose: () => void;
}) {
  const keyboardDismiss = useTimelineKeyboardDismiss("chat-thread-reply");
  const canAttach = !!attachments?.enabled;
  const dragDepth = useRef(0);
  const [dropping, setDropping] = useState(false);
  const endDrop = () => {
    dragDepth.current = 0;
    setDropping(false);
  };
  const scroll = useRef<HTMLDivElement>(null);
  const [scroller, setScroller] = useState<HTMLDivElement | null>(null);
  const attachScroll = useCallback((element: HTMLDivElement | null) => {
    scroll.current = element;
    setScroller(element);
  }, []);
  const olderAnchor = useRef<{ height: number; top: number }>(undefined);
  const follow = useRef(true);
  const allowFollow = useRef(!state.thread?.hasNewer);
  allowFollow.current = !state.thread?.hasNewer;
  const [composerFrame, setComposerFrame] = useState<HTMLDivElement | null>(null);
  useComposerOverlap(composerFrame, scroller, follow);
  useTimelineViewportResize(scroller, allowFollow);
  const returnFocus = useRef<HTMLElement>(null);
  const panel = useRef<HTMLElement>(null);
  const [mobile, setMobile] = useState(false);
  const backSwipe = useRef<{ id: number; x: number; y: number; claimed: boolean } | undefined>(undefined);
  const backSettle = useRef<Animation | undefined>(undefined);
  const suppressSwipeClick = useRef(false);
  const [preferredWidth, setPreferredWidth] = useState(DEFAULT_WIDTH);
  const [maximumWidth, setMaximumWidth] = useState(MAX_WIDTH);
  const minimumWidth = Math.min(MIN_WIDTH, maximumWidth);
  const width = Math.max(minimumWidth, Math.min(maximumWidth, preferredWidth));
  const drag = useRef<{ x: number; width: number; scale: number; last?: number; frame?: number } | undefined>(
    undefined,
  );
  const [dragging, setDragging] = useState(false);
  const rootId = state.thread?.rootId;
  const open = !!rootId;
  useLayoutEffect(() => {
    const element = panel.current;
    return () => {
      backSwipe.current = undefined;
      backSettle.current?.cancel();
      backSettle.current = undefined;
      if (drag.current?.frame) cancelAnimationFrame(drag.current.frame);
      if (element) element.style.translate = "";
    };
  }, [rootId, mobile]);
  const releaseBackSwipe = (commit: boolean) => {
    const element = panel.current;
    backSwipe.current = undefined;
    if (!element || backSettle.current) return;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      element.style.translate = "";
      if (commit) onClose();
      return;
    }
    const style = getComputedStyle(element);
    const target = commit ? `${element.offsetWidth}px` : "0px";
    const animation = element.animate([{ translate: element.style.translate || "0px" }, { translate: target }], {
      duration: motionMs(style, "--motion-fast", 140),
      easing: style.getPropertyValue("--ease-out").trim(),
    });
    element.style.translate = target;
    backSettle.current = animation;
    animation.onfinish = () => {
      backSettle.current = undefined;
      if (commit) onClose();
      else element.style.translate = "";
    };
  };
  useLayoutEffect(() => {
    try {
      const saved = Number(localStorage.getItem(WIDTH_KEY));
      if (saved >= MIN_WIDTH && saved <= MAX_WIDTH) setPreferredWidth(saved);
    } catch {
      /* Optional preference; resizing still works when storage is unavailable. */
    }
  }, []);
  useLayoutEffect(() => {
    if (!open || !panel.current) return;
    const room = panel.current.parentElement!;
    const measure = () => {
      // Reserve 300px for the conversation, or half the room in smaller split layouts.
      setMaximumWidth(Math.floor(Math.min(MAX_WIDTH, room.clientWidth - Math.min(MIN_WIDTH, room.clientWidth / 2))));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(room);
    return () => observer.disconnect();
  }, [open]);
  const saveWidth = (value: number) => {
    try {
      localStorage.setItem(WIDTH_KEY, String(Math.max(MIN_WIDTH, value)));
    } catch {
      /* Optional preference. */
    }
  };
  const clampWidth = (value: number) => Math.round(Math.max(minimumWidth, Math.min(maximumWidth, value)));
  const resize = (value: number, persist = true) => {
    const next = clampWidth(value);
    setPreferredWidth(Math.max(MIN_WIDTH, next));
    if (persist) saveWidth(next);
    return next;
  };
  const endDrag = () => {
    const current = drag.current;
    if (current?.frame) cancelAnimationFrame(current.frame);
    if (current?.last !== undefined) {
      if (panel.current) {
        panel.current.style.flexBasis = `${current.last}px`;
        panel.current.toggleAttribute("data-narrow", current.last < NARROW_WIDTH);
      }
      setPreferredWidth(Math.max(MIN_WIDTH, current.last));
      saveWidth(current.last);
    }
    drag.current = undefined;
    setDragging(false);
  };
  const pending = rootId && state.pendingSend?.threadRootId === rootId ? state.pendingSend : undefined;
  const windowStart = state.thread?.windowStart;
  const windowEnd = state.thread?.windowEnd;
  const previousReplies = useRef<ChatMessage[]>([]);
  const replies = useMemo(() => {
    const next = rootId
      ? state.messages.filter(
          (message) =>
            !message.deletedAt &&
            message.threadRootId === rootId &&
            (!windowStart || sequence(message.seq) >= sequence(windowStart)) &&
            (!windowEnd || sequence(message.seq) <= sequence(windowEnd)),
        )
      : [];
    // Timeline rows are immutable, so keep the array when no reply changed: unrelated
    // channel events then neither re-render the replies nor force a follow layout read.
    const previous = previousReplies.current;
    if (next.length === previous.length && next.every((message, index) => message === previous[index])) return previous;
    return (previousReplies.current = next);
  }, [state.messages, rootId, windowStart, windowEnd]);
  useEffect(() => {
    const query = window.matchMedia("(max-width: 760px)");
    const change = () => setMobile(query.matches);
    change();
    query.addEventListener("change", change);
    return () => query.removeEventListener("change", change);
  }, []);
  useEffect(() => {
    if (!rootId || !mobile || !panel.current) return;
    const backgrounds = new Map<HTMLElement, boolean>();
    let child: HTMLElement = panel.current;
    while (child.parentElement && child.parentElement !== document.body) {
      for (const sibling of child.parentElement.children) {
        if (sibling !== child && sibling instanceof HTMLElement) {
          backgrounds.set(sibling, sibling.inert);
          sibling.inert = true;
        }
      }
      child = child.parentElement;
    }
    return () => {
      for (const [element, inert] of backgrounds) element.inert = inert;
    };
  }, [rootId, mobile]);
  useEffect(() => {
    if (!open || !mobile) return;
    const key = crypto.randomUUID();
    window.history.pushState({ ...window.history.state, caperThread: key }, "");
    const back = () => {
      if (window.history.state?.caperThread !== key) onClose();
    };
    window.addEventListener("popstate", back);
    return () => {
      window.removeEventListener("popstate", back);
      if (window.history.state?.caperThread === key) window.history.back();
    };
  }, [open, mobile, onClose]);
  const replyToRef = useRef(replyTo);
  replyToRef.current = replyTo;
  const onReplyChangeRef = useRef(onReplyChange);
  onReplyChangeRef.current = onReplyChange;
  const activeEditRef = useRef(activeEdit);
  activeEditRef.current = activeEdit;
  useEffect(() => {
    endDrop();
    if (!rootId) return;
    returnFocus.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    olderAnchor.current = undefined;
    // A cached "go to message" page keeps the reader at that reply.
    follow.current = !state.thread?.focusMessageId;
    const escape = (event: KeyboardEvent) => {
      // Escape closes the innermost layer first: an active edit or reply cancels before
      // closing the thread, and a menu/popover/dialog over the thread keeps it open.
      if (
        event.key === "Escape" &&
        !event.defaultPrevented &&
        // Escape that cancels an input-method composition must not also close the thread.
        !event.isComposing &&
        !document.querySelector(
          ".chat-reaction-picker, .chat-message-actions, .chat-reactors, .chat-mention-card, .chat-forward-dialog, dialog[open], details[open], [popover]:popover-open",
        )
      ) {
        event.preventDefault();
        const currentEdit = activeEditRef.current;
        if (currentEdit) {
          if (!currentEdit.saving) currentEdit.onCancel();
        } else if (replyToRef.current) onReplyChangeRef.current(undefined);
        else onClose();
      }
    };
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("keydown", escape);
      if (returnFocus.current?.isConnected) returnFocus.current.focus();
    };
  }, [rootId, onClose]);
  useEffect(() => {
    if (!state.thread?.focusMessageId) follow.current = true;
  }, [state.thread?.focusMessageId]);
  // Reactions grow an existing reply (or the root) without changing its ID.
  const root = useMemo(() => state.messages.find((message) => message.id === rootId), [state.messages, rootId]);
  useTimelineMotion(scroll, rootId, !!state.thread && !state.thread.loading && !state.thread.hasNewer);
  const virtuosoRef = useRef<VirtuosoHandle>(null);
  const pendingInline = !!pending && !state.thread?.hasNewer;
  const replyRows = useMemo<(ChatMessage | PendingChatMessage)[]>(
    () => (pending && pendingInline ? [...replies, pending] : replies),
    [replies, pending, pendingInline],
  );
  const virtualizeReplies = replyRows.length > 50 && !!scroller;
  // Runs before the follow effect so a focused reply is not first scrolled past.
  // The focus stays through paging, so scrolling back to the bottom (or
  // sending) is what resumes following. Only scroll once per focused message so
  // subsequent edits, reactions, or replies don't yank the reader back.
  const scrolledFocusRef = useRef<string>(undefined);
  useLayoutEffect(() => {
    const id = state.thread?.focusMessageId;
    if (!id) {
      scrolledFocusRef.current = undefined;
      return;
    }
    if (state.thread?.loading) return;
    const focusKey = `${rootId ?? ""}:${id}`;
    if (scrolledFocusRef.current === focusKey) return;
    follow.current = false;
    const frame = requestAnimationFrame(() => {
      if (virtualizeReplies && virtuosoRef.current) {
        const index = replyRows.findIndex((message) => "id" in message && message.id === id);
        if (index >= 0) {
          scrolledFocusRef.current = focusKey;
          virtuosoRef.current.scrollToIndex({ index, align: "center", behavior: "auto" });
          return;
        }
      }
      const element = scroll.current?.querySelector(`[data-message-id="${CSS.escape(id)}"]`);
      if (element) {
        scrolledFocusRef.current = focusKey;
        element.scrollIntoView({ block: "center" });
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [rootId, state.thread?.focusMessageId, state.thread?.loading, virtualizeReplies, replyRows]);
  useLayoutEffect(() => {
    // Own sends reveal their pending row immediately, even while reading an
    // older window. Incoming replies must preserve the reader's position.
    if (!pending || !scroll.current) return;
    follow.current = true;
    olderAnchor.current = undefined;
    scroll.current.scrollTop = scroll.current.scrollHeight;
  }, [pending?.clientMessageId]);
  useLayoutEffect(() => {
    if (scroll.current && follow.current && !state.thread?.hasNewer)
      scroll.current.scrollTop = scroll.current.scrollHeight;
  }, [rootId, replies, root, pending?.clientMessageId, state.thread?.loading]);
  useLayoutEffect(() => {
    if (state.thread?.loadingOlder || !olderAnchor.current || !scroll.current) return;
    scroll.current.scrollTop = olderAnchor.current.top + scroll.current.scrollHeight - olderAnchor.current.height;
    olderAnchor.current = undefined;
  }, [state.thread?.loadingOlder, replies.length]);
  useEffect(() => {
    // Measure the newest unread reply, not a later own or collapsed blocked row.
    const latest = replies.find((message) => message.seq === (rootId ? state.unreadThreads?.[rootId] : undefined));
    const list = scroll.current;
    if (!readActive || !rootId || !latest || !list || state.thread?.loading || state.thread?.hasNewer) return;
    const selector = `[data-message-id="${CSS.escape(latest.id)}"]`;
    const read = () => {
      if (document.visibilityState !== "visible" || !document.hasFocus()) return;
      const row = list.querySelector<HTMLElement>(selector);
      if (!row) return;
      const viewport = list.getBoundingClientRect(),
        bounds = row.getBoundingClientRect();
      const bottom = bounds.bottom - 1;
      if (
        bounds.height <= 0 ||
        bottom < Math.max(viewport.top, 0) ||
        bounds.bottom > Math.min(viewport.bottom, window.innerHeight)
      )
        return;
      // A covering dialog, mobile navigation, or hidden panel is not being read.
      const visible = document.elementFromPoint(bounds.left + bounds.width / 2, bottom);
      if (visible && row.contains(visible)) void client?.markThreadRead(rootId, latest.seq);
    };
    let readFrame = 0;
    const scheduleRead = () => {
      if (!readFrame) {
        readFrame = requestAnimationFrame(() => {
          readFrame = 0;
          read();
        });
      }
    };
    let timer: ReturnType<typeof setInterval> | undefined;
    const syncTimer = () => {
      const focused = document.visibilityState === "visible" && document.hasFocus();
      if (focused) {
        read();
        timer ??= setInterval(read, 15_000);
      } else if (timer !== undefined) {
        clearInterval(timer);
        timer = undefined;
      }
    };
    scheduleRead();
    if (document.visibilityState === "visible" && document.hasFocus()) {
      timer = setInterval(read, 15_000);
    }
    const observer = new ResizeObserver(scheduleRead);
    observer.observe(list);
    const initialRow = list.querySelector<HTMLElement>(selector);
    if (initialRow) observer.observe(initialRow);
    list.addEventListener("scroll", scheduleRead, { passive: true });
    document.addEventListener("visibilitychange", syncTimer);
    window.addEventListener("focus", syncTimer);
    window.addEventListener("blur", syncTimer);
    return () => {
      if (readFrame) cancelAnimationFrame(readFrame);
      observer.disconnect();
      list.removeEventListener("scroll", scheduleRead);
      document.removeEventListener("visibilitychange", syncTimer);
      window.removeEventListener("focus", syncTimer);
      window.removeEventListener("blur", syncTimer);
      if (timer !== undefined) clearInterval(timer);
    };
  }, [client, rootId, replies, readActive, state.thread?.loading, state.thread?.hasNewer, state.unreadThreads]);
  const observedThreadIds = useMemo(
    () =>
      pending
        ? [...replies.map((message) => message.clientMessageId), pending.clientMessageId]
        : replies.map((message) => message.clientMessageId),
    [replies, pending],
  );
  arrivals.observe(
    "thread",
    rootId ?? "",
    observedThreadIds,
    !!state.thread && !state.thread.loading && !state.thread.hasNewer,
  );
  const viewerId = state.author?.id;
  useArrivalTap(
    arrivals,
    replies,
    useCallback((authorId: string) => authorId === viewerId || blockedIds.has(authorId), [viewerId, blockedIds]),
  );
  // Typing a reply changes only this panel's draft; keep the rendered messages.
  const renderedRoot = useMemo(() => root && renderMessage(0, root, true), [root, renderMessage]);
  const renderedReplies = useMemo(() => {
    if (virtualizeReplies) return null;
    // Replies group with the reply above them; the root never groups.
    return replyRows.map((message, index) =>
      renderMessage(index + 1, message, true, replyRows[index - 1], replyRows[index + 1]),
    );
  }, [virtualizeReplies, replyRows, renderMessage]);
  const virtuosoItemContent = useCallback(
    (index: number, message: ChatMessage | PendingChatMessage) =>
      renderMessage(index + 1, message, true, replyRows[index - 1], replyRows[index + 1]),
    [renderMessage, replyRows],
  );
  const subChannelId = state.channelId;
  const subRootId = state.thread?.rootId;
  const subKey = accountId && subChannelId && subRootId ? `${subChannelId}:${subRootId}` : undefined;
  const [threadSubEntry, setThreadSubEntry] = useState<{ key: string; value: ThreadSubscriptionInfo }>();
  const [threadSubSaving, setThreadSubSaving] = useState(false);
  const threadSub = subKey
    ? threadSubEntry?.key === subKey
      ? threadSubEntry.value
      : cachedThreadSubscription(subChannelId, subRootId)
    : undefined;
  useEffect(() => {
    if (!subKey || !subChannelId || !subRootId) return;
    const controller = new AbortController();
    void getThreadSubscription(subChannelId, subRootId, controller.signal)
      .then((value) => {
        if (!controller.signal.aborted) setThreadSubEntry({ key: subKey, value });
      })
      .catch(() => undefined);
    return () => controller.abort();
  }, [subKey, subChannelId, subRootId]);
  const threadFollowing =
    threadSub?.state === "following" || (threadSub?.state === "default" && threadSub.participating);
  const toggleThreadSubscription = () => {
    if (!subKey || !subChannelId || !subRootId || threadSubSaving) return;
    const next: ThreadSubscriptionState = threadFollowing ? "muted" : "following";
    setThreadSubSaving(true);
    void setThreadSubscription(subChannelId, subRootId, next)
      .then((value) => setThreadSubEntry({ key: subKey, value }))
      .catch(() => undefined)
      .finally(() => setThreadSubSaving(false));
  };
  // Hold the loading skeleton briefly so prefetched or fast thread loads render
  // straight into replies without flashing placeholder rows, and skip skeletons
  // altogether when the loaded parent has no known replies.
  const expectedReplies = root ? (root.thread?.replyCount ?? 0) : 2;
  const loadingInitial = !!state.thread?.loading && !replies.length;
  const [skeletonRootId, setSkeletonRootId] = useState<string>();
  useEffect(() => {
    if (!loadingInitial || !subRootId || expectedReplies === 0) return;
    const timer = setTimeout(() => setSkeletonRootId(subRootId), 150);
    return () => clearTimeout(timer);
  }, [loadingInitial, subRootId, expectedReplies]);
  const showSkeleton = loadingInitial && expectedReplies > 0 && skeletonRootId === subRootId;
  if (!state.thread) return null;
  return (
    <aside
      ref={panel}
      className="chat-thread-panel"
      id="chat-thread-panel"
      style={{ flexBasis: width }}
      // Below this, a name and its time cannot share a line with the full hover actions.
      data-narrow={width < NARROW_WIDTH || undefined}
      aria-labelledby="chat-thread-heading"
      role={mobile ? "dialog" : undefined}
      aria-modal={mobile || undefined}
      onPointerDownCapture={(event) => {
        if (backSettle.current) return;
        if (backSwipe.current) {
          releaseBackSwipe(false);
          return;
        }
        suppressSwipeClick.current = false;
        backSwipe.current = undefined;
        if (!mobile || event.pointerType !== "touch" || !event.isPrimary) return;
        if (
          !(event.target instanceof Element) ||
          !event.target.closest(".chat-thread-heading, .chat-thread-messages") ||
          event.target.closest("input, textarea, select, [contenteditable=true], [role=slider], audio, video, pre") ||
          document.querySelector(
            "dialog[open], details[open], [popover]:popover-open, .chat-message-actions, .chat-reaction-picker, .chat-mention-card, .chat-reactors",
          ) ||
          window.getSelection()?.type === "Range"
        )
          return;
        backSwipe.current = { id: event.pointerId, x: event.clientX, y: event.clientY, claimed: false };
      }}
      onPointerMoveCapture={(event) => {
        const swipe = backSwipe.current;
        if (!swipe || swipe.id !== event.pointerId) return;
        const dx = event.clientX - swipe.x,
          dy = event.clientY - swipe.y;
        if (!swipe.claimed) {
          if (Math.max(Math.abs(dx), Math.abs(dy)) <= 12) return;
          // Decide once: a vertical scroll or left swipe cannot turn into Back.
          if (dx <= 12 || dx <= Math.abs(dy) * 1.5) {
            backSwipe.current = undefined;
            return;
          }
          swipe.claimed = true;
          suppressSwipeClick.current = true;
          event.currentTarget.setPointerCapture(event.pointerId);
        }
        if (!window.matchMedia("(prefers-reduced-motion: reduce)").matches)
          event.currentTarget.style.translate = `${Math.max(0, Math.min(event.currentTarget.offsetWidth, dx))}px`;
      }}
      onPointerUpCapture={(event) => {
        const swipe = backSwipe.current;
        backSwipe.current = undefined;
        if (swipe?.id !== event.pointerId || !swipe.claimed) return;
        const dx = event.clientX - swipe.x,
          dy = event.clientY - swipe.y;
        releaseBackSwipe(dx >= 72 && dx > Math.abs(dy) * 1.5);
      }}
      onPointerCancelCapture={() => {
        if (backSwipe.current) releaseBackSwipe(false);
      }}
      onLostPointerCapture={(event) => {
        // Taking capture from the touched row also bubbles its lost-capture event.
        if (event.target === event.currentTarget && backSwipe.current) releaseBackSwipe(false);
      }}
      onClickCapture={(event) => {
        if (!suppressSwipeClick.current) return;
        event.preventDefault();
        event.stopPropagation();
      }}
      onDragEnter={(event) => {
        if (!canAttach || !carriesFiles(event.dataTransfer)) return;
        dragDepth.current += 1;
        setDropping(true);
      }}
      onDragLeave={() => {
        if (!dragDepth.current) return;
        dragDepth.current -= 1;
        if (!dragDepth.current) setDropping(false);
      }}
      onDragOver={(event) => {
        if (!canAttach || !carriesFiles(event.dataTransfer)) return;
        event.preventDefault();
        event.dataTransfer.dropEffect = "copy";
      }}
      onDrop={(event) => {
        endDrop();
        if (!canAttach || !event.dataTransfer.files.length) return;
        event.preventDefault();
        attachments.onAdd([...event.dataTransfer.files]);
      }}
    >
      {dropping && canAttach && <DropOverlay channelName="thread" direct attached={attachments.drafts.length} />}
      <div
        className="chat-thread-resize"
        data-dragging={dragging || undefined}
        role="separator"
        aria-label="Thread width"
        aria-controls="chat-thread-panel"
        aria-orientation="vertical"
        aria-valuemin={minimumWidth}
        aria-valuemax={maximumWidth}
        aria-valuenow={width}
        aria-valuetext={`${width} pixels`}
        tabIndex={mobile ? -1 : 0}
        title="Drag to resize. Arrow keys to adjust. Double-click to reset."
        onPointerDown={(event) => {
          if (event.button !== 0 || !event.isPrimary) return;
          event.preventDefault();
          const element = panel.current!;
          drag.current = {
            x: event.clientX,
            width: element.offsetWidth,
            scale: element.getBoundingClientRect().width / element.offsetWidth,
          };
          event.currentTarget.setPointerCapture(event.pointerId);
          setDragging(true);
        }}
        onPointerMove={(event) => {
          const current = drag.current;
          if (!current) return;
          current.last = clampWidth(current.width + (current.x - event.clientX) / current.scale);
          if (!current.frame) {
            current.frame = requestAnimationFrame(() => {
              if (!drag.current) return;
              drag.current.frame = 0;
              if (panel.current && drag.current.last !== undefined) {
                panel.current.style.flexBasis = `${drag.current.last}px`;
                panel.current.toggleAttribute("data-narrow", drag.current.last < NARROW_WIDTH);
              }
            });
          }
        }}
        onPointerUp={(event) => {
          endDrag();
          if (event.currentTarget.hasPointerCapture(event.pointerId))
            event.currentTarget.releasePointerCapture(event.pointerId);
        }}
        onPointerCancel={endDrag}
        onLostPointerCapture={endDrag}
        onDoubleClick={() => resize(DEFAULT_WIDTH)}
        onKeyDown={(event) => {
          const sizes: Record<string, number> = {
            ArrowLeft: width + 10,
            ArrowRight: width - 10,
            Home: minimumWidth,
            End: maximumWidth,
          };
          const next = sizes[event.key];
          if (next === undefined) return;
          event.preventDefault();
          resize(next);
        }}
      />
      <header className="chat-thread-heading">
        <button
          type="button"
          className="chat-thread-back"
          onClick={onClose}
          aria-label={direct ? "Back to conversation" : "Back to channel"}
          title="Back"
        >
          <ArrowLeft size={20} />
        </button>
        <div>
          <h2 id="chat-thread-heading">Thread</h2>
          <span>{direct ? `with ${channelName}` : `in #${channelName}`}</span>
        </div>
        {accountId && threadSub && (
          <button
            type="button"
            className="chat-thread-sub"
            disabled={threadSubSaving}
            onClick={toggleThreadSubscription}
            aria-pressed={threadFollowing}
            aria-label={threadFollowing ? "Mute thread" : "Follow thread"}
            title={threadFollowing ? "Following thread (click to mute)" : "Follow thread"}
          >
            {threadFollowing ? <Bell size={18} /> : <BellOff size={18} />}
          </button>
        )}
        <button
          type="button"
          className="chat-thread-close"
          onClick={onClose}
          aria-label="Close thread"
          title="Close thread"
        >
          <X size={20} />
        </button>
      </header>
      <div
        className="chat-thread-messages"
        ref={attachScroll}
        role="region"
        aria-label="Thread replies"
        aria-busy={state.thread.loading}
        {...keyboardDismiss}
        onScroll={(event) => {
          const element = event.currentTarget;
          const atBottom = element.scrollHeight - element.scrollTop - element.clientHeight < 80;
          follow.current = atBottom;
          if (
            !atBottom &&
            element.scrollTop < 160 &&
            state.thread?.hasMore &&
            !state.thread.loadingOlder &&
            !state.thread.loading
          ) {
            olderAnchor.current = { height: element.scrollHeight, top: element.scrollTop };
            void client?.loadOlderThread();
          }
        }}
      >
        <div className="chat-motion-clip">
          {root && !root.deletedAt && <div className="chat-thread-parent">{renderedRoot}</div>}
          {!!root?.thread?.replyCount && (
            <div className="chat-thread-divider">
              {root.thread.replyCount} {root.thread.replyCount === 1 ? "reply" : "replies"}
            </div>
          )}
          {loadingInitial &&
            (showSkeleton ? (
              <MessageSkeleton label="Loading thread replies" rows={Math.min(3, Math.max(1, expectedReplies))} />
            ) : (
              <span className="sr-only" role="status" aria-label="Loading thread replies" />
            ))}
          {state.thread.error && (
            <p className="chat-thread-status chat-inline-error" role="alert">
              {state.thread.error}{" "}
              <button
                type="button"
                onClick={() =>
                  void (state.thread?.failedPage === "older"
                    ? client?.loadOlderThread()
                    : state.thread?.failedPage === "newer"
                      ? client?.loadNewerThread()
                      : client?.retryThread(state.thread?.focusMessageId))
                }
              >
                Retry
              </button>
            </p>
          )}
          {state.thread.hasMore && (
            <button
              type="button"
              className="chat-thread-older"
              disabled={state.thread.loadingOlder}
              onClick={() => {
                follow.current = false;
                if (scroll.current)
                  olderAnchor.current = { height: scroll.current.scrollHeight, top: scroll.current.scrollTop };
                void client?.loadOlderThread();
              }}
            >
              {state.thread.loadingOlder ? "Loading…" : "Load older replies"}
            </button>
          )}
          {!state.thread.loading && !state.thread.error && !replies.length && (
            <div className="chat-thread-empty">
              <SquishyCaper size={116} showCaption={false} reportClient="web" />
              <p className="chat-thread-status">{readOnly ? "No replies yet." : "No replies yet. Start the thread."}</p>
            </div>
          )}
          {virtualizeReplies ? (
            <Virtuoso
              ref={virtuosoRef}
              customScrollParent={scroller!}
              data={replyRows}
              computeItemKey={computeThreadItemKey}
              defaultItemHeight={68}
              increaseViewportBy={THREAD_INCREASE_VIEWPORT_BY}
              itemContent={virtuosoItemContent}
            />
          ) : (
            renderedReplies
          )}
          {state.thread.hasNewer && (
            <button
              type="button"
              className="chat-thread-older"
              disabled={state.thread.loadingNewer}
              onClick={() => void client?.loadNewerThread()}
            >
              {state.thread.loadingNewer ? "Loading…" : "Load newer replies"}
            </button>
          )}
          {pending && !pendingInline && renderMessage(replies.length + 1, pending, true, replies.at(-1))}
        </div>
      </div>
      {!state.thread.loading && (
        <JumpToLatest
          scroller={scroller}
          messages={replies}
          viewerId={state.author?.id}
          blockedIds={blockedIds}
          detached={state.thread.hasNewer}
          rowSelector="[data-motion-key], .chat-blocked-hidden"
          onJump={(smooth) => {
            if (state.thread?.hasNewer) {
              follow.current = true;
              void client?.retryThread();
              return;
            }
            follow.current = true;
            scroller?.scrollTo({ top: scroller.scrollHeight, behavior: smooth ? "smooth" : "auto" });
          }}
        />
      )}
      <ThreadComposer
        accountId={accountId}
        rootId={rootId}
        channelId={state.channelId}
        channelName={channelName}
        direct={direct}
        readOnly={readOnly}
        readOnlyNotice={readOnlyNotice}
        phase={state.phase}
        sessionError={state.sessionError}
        sendError={state.sendError}
        sendRejected={state.sendRejected}
        pendingSend={state.pendingSend}
        pending={pending}
        authorId={state.author?.id}
        threadLoading={state.thread.loading}
        threadHasNewer={state.thread.hasNewer}
        client={client}
        mentionPeople={mentionPeople}
        specialMentions={specialMentions}
        replyTo={replyTo}
        attachments={attachments}
        onSend={onSend}
        linkPreviews={linkPreviews}
        onSendGif={onSendGif}
        onReplyChange={onReplyChange}
        blockedIds={blockedIds}
        onEditLast={onEditLast}
        edit={activeEdit}
        scrollRef={scroll}
        followRef={follow}
        frameRef={setComposerFrame}
      />
    </aside>
  );
}

export default memo(ThreadPanel);
