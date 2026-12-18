import { memo, useEffect, useRef, useState } from "react";
import { AudioLines, CalendarClock, Camera, FileText, FileUp, Images, Plus, X, type LucideIcon } from "lucide-react";
import { haptics } from "../haptics.ts";
import {
  autoUpdate,
  flip,
  FloatingFocusManager,
  FloatingNode,
  FloatingOverlay,
  FloatingPortal,
  offset,
  shift,
  useClick,
  useDismiss,
  useFloating,
  useFloatingNodeId,
  useInteractions,
  useListNavigation,
  useRole,
} from "@floating-ui/react";
import { attachCapacity } from "./attach.ts";

interface AttachChoice {
  id: "camera" | "media" | "files" | "voice" | "schedule";
  label: string;
  Icon: LucideIcon;
  accept?: string;
  capture?: "environment";
}

/** Phones keep a photo library apart from their files, so touch layouts offer
 * both (and the camera, where the browser can open one). Elsewhere one
 * unfiltered "Upload a file" covers everything, as on the desktop clients. */
const fileChoices: AttachChoice[] = [
  { id: "camera", label: "Camera", Icon: Camera, accept: "image/*,video/*", capture: "environment" },
  { id: "media", label: "Photos and videos", Icon: Images, accept: "image/*,video/*" },
  { id: "files", label: "Files", Icon: FileText },
];
const voiceChoice: AttachChoice = { id: "voice", label: "Voice note", Icon: AudioLines };
const scheduleChoice: AttachChoice = { id: "schedule", label: "Schedule message", Icon: CalendarClock };
const desktopChoices: AttachChoice[] = [{ id: "files", label: "Upload a file", Icon: FileUp }];

export const touchLayout = () => window.matchMedia("(max-width: 760px), (pointer: coarse)").matches;
const hasCamera = () => window.matchMedia("(pointer: coarse)").matches;

/**
 * The composer's `+` menu/drawer: a bottom sheet on touch layouts and a menu
 * above the button elsewhere. Holds file/photo attachments, Voice note, and
 * Schedule message so the composer row stays clean and spacious.
 */
const AttachmentPicker = memo(function AttachmentPicker({
  disabled,
  filesEnabled = true,
  title,
  count,
  onAdd,
  onVoiceNote,
  voiceNoteDisabled = false,
  voiceNoteReason,
  onSchedule,
  scheduleDisabled = false,
  scheduleReason,
  onPickingChange,
  onRestoreFocus,
}: {
  /** Menu cannot be opened (composer read-only or dictating). */
  disabled: boolean;
  /** Whether file/photo uploads are available in this conversation. */
  filesEnabled?: boolean;
  title: string;
  /** Files already in this draft. */
  count: number;
  onAdd?: (files: File[]) => void;
  /** Starts an inline voice note recording in the full-width composer pill. */
  onVoiceNote?: () => void;
  voiceNoteDisabled?: boolean;
  voiceNoteReason?: string;
  /** Opens the Schedule message dialog for the current draft. */
  onSchedule?: () => void;
  scheduleDisabled?: boolean;
  scheduleReason?: string;
  onPickingChange?: (picking: boolean) => void;
  onRestoreFocus?: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [drawer, setDrawer] = useState(false);
  const [choices, setChoices] = useState<AttachChoice[]>(desktopChoices);
  const [picking, setPicking] = useState(false);
  const [nudges, setNudges] = useState(0);
  const [activeIndex, setActiveIndex] = useState<number | null>(null);
  const inputs = useRef<Partial<Record<AttachChoice["id"], HTMLInputElement | null>>>({});
  const items = useRef<(HTMLButtonElement | null)[]>([]);
  // Capture when the native picker opens, not when it eventually returns.
  const pickerAdd = useRef<typeof onAdd | undefined>(undefined);
  const capacity = attachCapacity(count);
  const nodeId = useFloatingNodeId();
  const { refs, floatingStyles, context } = useFloating({
    nodeId,
    open: open && !disabled,
    onOpenChange: (next) => {
      if (next) {
        const touch = touchLayout();
        setDrawer(touch);
        const base =
          filesEnabled && onAdd
            ? touch
              ? fileChoices.filter((choice) => choice.id !== "camera" || hasCamera())
              : desktopChoices
            : [];
        const extras: AttachChoice[] = [];
        if (filesEnabled && onVoiceNote) extras.push(voiceChoice);
        if (onSchedule) extras.push(scheduleChoice);
        setChoices([...base, ...extras]);
        setNudges(0);
      }
      setOpen(next);
    },
    placement: "top-start",
    strategy: "fixed",
    middleware: [offset(6), flip(), shift({ padding: 12 })],
    whileElementsMounted: autoUpdate,
  });
  const { getReferenceProps, getFloatingProps, getItemProps } = useInteractions([
    useClick(context),
    useDismiss(context, { bubbles: false }),
    useRole(context, { role: "dialog" }),
    useListNavigation(context, { listRef: items, activeIndex, onNavigate: setActiveIndex, loop: true }),
  ]);
  useEffect(() => {
    onPickingChange?.((open && !disabled) || picking);
  }, [open, disabled, picking, onPickingChange]);
  const finish = () => {
    pickerAdd.current = undefined;
    setPicking(false);
    requestAnimationFrame(() => {
      if (onRestoreFocus) onRestoreFocus();
      else (refs.domReference.current as HTMLButtonElement | null)?.focus();
    });
  };
  const choose = (choice: AttachChoice) => {
    if (choice.id === "voice") {
      if (voiceNoteDisabled || !onVoiceNote) {
        setNudges((value) => value + 1);
        haptics.refuse();
        return;
      }
      setOpen(false);
      onVoiceNote();
      return;
    }
    if (choice.id === "schedule") {
      if (scheduleDisabled || !onSchedule) {
        setNudges((value) => value + 1);
        haptics.refuse();
        return;
      }
      setOpen(false);
      onSchedule();
      return;
    }
    if (capacity.full || !onAdd) {
      // Restart the nudge on every attempt, and buzz phones.
      setNudges((value) => value + 1);
      haptics.refuse();
      return;
    }
    pickerAdd.current = onAdd;
    setPicking(true);
    setOpen(false);
    inputs.current[choice.id]?.click();
  };

  const panel = (
    <FloatingFocusManager context={context} returnFocus={!picking} initialFocus={drawer ? -1 : 0}>
      <div
        ref={refs.setFloating}
        style={drawer ? undefined : floatingStyles}
        className={`chat-attach-drawer${drawer ? " chat-attach-drawer-sheet" : ""}`}
        aria-label="More actions"
        data-full={(filesEnabled && capacity.full) || undefined}
        {...getFloatingProps()}
      >
        {drawer && <div className="chat-drawer-handle" aria-hidden="true" />}
        {(drawer || (filesEnabled && capacity.full)) && (
          <div className="chat-attach-heading">
            {drawer && <strong>Add to message</strong>}
            {filesEnabled && capacity.hint && (
              <p
                key={nudges}
                className="chat-attach-hint"
                data-nudge={nudges > 0 || undefined}
                role="status"
                aria-live="polite"
              >
                {capacity.hint}
              </p>
            )}
            {drawer && (
              <button
                type="button"
                className="chat-attach-close"
                aria-label="Close"
                title="Close"
                onClick={() => setOpen(false)}
              >
                <X size={16} aria-hidden="true" />
              </button>
            )}
          </div>
        )}
        <div className="chat-attach-options">
          {choices.map((choice, index) => {
            const itemDisabled =
              choice.id === "voice" ? voiceNoteDisabled : choice.id === "schedule" ? scheduleDisabled : capacity.full;
            const itemTitle =
              choice.id === "voice" ? voiceNoteReason : choice.id === "schedule" ? scheduleReason : undefined;
            return (
              <button
                key={choice.id}
                ref={(element) => {
                  items.current[index] = element;
                }}
                type="button"
                aria-disabled={itemDisabled || undefined}
                title={itemTitle}
                tabIndex={activeIndex === index || (activeIndex === null && index === 0) ? 0 : -1}
                {...getItemProps({ onClick: () => choose(choice) })}
              >
                <choice.Icon size={drawer ? 22 : 18} aria-hidden="true" />
                <span>{choice.label}</span>
              </button>
            );
          })}
        </div>
      </div>
    </FloatingFocusManager>
  );

  const attachOverlayOpen = open && !disabled && drawer;
  useEffect(() => {
    if (!attachOverlayOpen) return;
    document.documentElement.dataset.attachOverlay = "";
    return () => {
      delete document.documentElement.dataset.attachOverlay;
    };
  }, [attachOverlayOpen]);

  return (
    <FloatingNode id={nodeId}>
      <button
        ref={refs.setReference}
        type="button"
        className="chat-attach"
        aria-label="Attach files"
        aria-expanded={open && !disabled}
        title={title}
        disabled={disabled}
        {...getReferenceProps()}
      >
        <Plus size={18} aria-hidden="true" />
      </button>
      {fileChoices.map((choice) => (
        <input
          key={choice.id}
          ref={(element) => {
            inputs.current[choice.id] = element;
            element?.addEventListener("cancel", finish);
            return () => element?.removeEventListener("cancel", finish);
          }}
          type="file"
          multiple={!choice.capture}
          hidden
          accept={choice.accept}
          capture={choice.capture}
          onChange={(event) => {
            const files = [...(event.target.files ?? [])];
            event.target.value = "";
            const add = pickerAdd.current;
            finish();
            if (files.length) add?.(files);
          }}
        />
      ))}
      {open && !disabled && (
        <FloatingPortal root={refs.domReference.current?.closest<HTMLElement>("dialog") ?? undefined}>
          {drawer ? (
            <FloatingOverlay lockScroll className="chat-actions-overlay chat-attach-overlay">
              {panel}
            </FloatingOverlay>
          ) : (
            panel
          )}
        </FloatingPortal>
      )}
    </FloatingNode>
  );
});

export default AttachmentPicker;

/** The same sheet as the composer's touch drawer, for choosing one picture
 * (a profile picture or space icon): Camera, Photos and Files, images only. */
export function PictureSourceSheet({
  open,
  title,
  onChoose,
  onClose,
}: {
  /** Its inputs stay mounted while closed, so a picker opened from it can still answer. */
  open: boolean;
  title: string;
  onChoose: (file: File) => void;
  onClose: () => void;
}) {
  // Every input renders, so the server and first client render agree; only an
  // open sheet (always in the browser) asks whether there is a camera.
  const choices: AttachChoice[] = [
    { id: "camera", label: "Camera", Icon: Camera, accept: "image/*", capture: "environment" },
    { id: "media", label: "Photos", Icon: Images, accept: "image/*" },
    { id: "files", label: "Files", Icon: FileText, accept: "image/*" },
  ];
  const inputs = useRef<Partial<Record<AttachChoice["id"], HTMLInputElement | null>>>({});
  const { refs, context } = useFloating({ open, onOpenChange: (next) => !next && onClose() });
  const { getFloatingProps } = useInteractions([useDismiss(context), useRole(context, { role: "dialog" })]);
  useEffect(() => {
    if (!open) return;
    document.documentElement.dataset.attachOverlay = "";
    return () => {
      delete document.documentElement.dataset.attachOverlay;
    };
  }, [open]);

  return (
    <>
      {choices.map((choice) => (
        <input
          key={choice.id}
          ref={(element) => {
            inputs.current[choice.id] = element;
            // Canceling the native picker must not dismiss any enclosing dialogs.
            const cancel = (event: Event) => event.stopPropagation();
            element?.addEventListener("cancel", cancel);
            return () => element?.removeEventListener("cancel", cancel);
          }}
          type="file"
          hidden
          accept={choice.accept}
          capture={choice.capture}
          onChange={(event) => {
            const file = event.target.files?.[0];
            event.target.value = "";
            if (file) onChoose(file);
          }}
        />
      ))}
      {open && (
        <FloatingPortal>
          <FloatingOverlay lockScroll className="chat-actions-overlay chat-attach-overlay">
            <FloatingFocusManager context={context} initialFocus={-1}>
              <div
                ref={refs.setFloating}
                className="chat-attach-drawer chat-attach-drawer-sheet"
                aria-label={title}
                {...getFloatingProps()}
              >
                <div className="chat-drawer-handle" aria-hidden="true" />
                <div className="chat-attach-heading">
                  <strong>{title}</strong>
                  <button
                    type="button"
                    className="chat-attach-close"
                    aria-label="Close"
                    title="Close"
                    onClick={onClose}
                  >
                    <X size={16} aria-hidden="true" />
                  </button>
                </div>
                <div className="chat-attach-options">
                  {choices
                    .filter((choice) => choice.id !== "camera" || hasCamera())
                    .map((choice) => (
                      <button
                        key={choice.id}
                        type="button"
                        onClick={() => {
                          // The sheet closes as the picker opens, as the composer's does.
                          inputs.current[choice.id]?.click();
                          onClose();
                        }}
                      >
                        <choice.Icon size={22} aria-hidden="true" />
                        <span>{choice.label}</span>
                      </button>
                    ))}
                </div>
              </div>
            </FloatingFocusManager>
          </FloatingOverlay>
        </FloatingPortal>
      )}
    </>
  );
}
