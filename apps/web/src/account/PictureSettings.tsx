import { ChevronLeft, ChevronRight, Images, ImageUp, Pencil, RefreshCw, Trash2 } from "lucide-react";
import { lazy, useCallback, useEffect, useId, useRef, useState, type ReactNode } from "react";
import { LazyBoundary } from "../components/LazyBoundary";
import { PictureSourceSheet, touchLayout } from "../chat/AttachmentPicker";
import type { AttachmentEdit } from "../chat/edit";
import { pngIsAnimated, webpInfo } from "../chat/prepare";
import "../chat/chat.css";
import Avatar from "../components/Avatar";
import Picture from "../components/Picture";
import SpaceIcon from "../components/SpaceIcon";
import { removeSpaceIcon, SpacesApiError, type Space } from "../spaces/client";
import { avatarUrl } from "./avatar";
import { AccountApiError, type Account } from "./client";
import AvatarHistory from "./AvatarHistory";
import { animatedPicture, PictureError, preparePicture, uploadSpaceIcon, type PreparedPicture } from "./picture-upload";
import { animationUploadsUnchanged, gifSize, pictureErrorMessage, pictureMessages } from "./pictures";
import "./pictures.css";

// Loaded on first edit, as in the composer, so the editor stays out of the page bundle.
const AttachmentEditor = lazy(() => import("../chat/AttachmentEditor.tsx"));

type Phase =
  | { kind: "idle" }
  | { kind: "preparing" }
  | { kind: "uploading"; progress: number }
  | { kind: "removing" }
  | { kind: "regenerating" };

function uploadError(error: unknown) {
  if (error instanceof PictureError) return error.message;
  return pictureMessages.failed;
}

const stepClass =
  "inline-flex size-11 items-center justify-center rounded-control border border-border bg-surface text-content hover:bg-surface-raised disabled:cursor-default disabled:text-content-muted disabled:hover:bg-surface focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-terracotta";

/** The current picture in a frame with an edit badge on it. Without a custom picture the frame opens the
 * system picker (GIFs allowed); with one it offers a new picture or removal. Progress and errors show beneath. */
function PictureEditor({
  title,
  preview,
  noun,
  removable,
  mascot = false,
  currentUrl,
  removeFailed,
  onUpload,
  onRemove,
  onHistory,
  onRegenerate,
  mascotSteps,
  localDraft = false,
  onBusyChange,
}: {
  title: string;
  preview: ReactNode;
  /** "picture" or "icon", for the menu and labels. */
  noun: string;
  removable: boolean;
  mascot?: boolean;
  currentUrl?: string | null;
  removeFailed: (error: unknown) => string;
  onUpload: (file: Blob, progress: (fraction: number) => void, edit?: AttachmentEdit) => Promise<void>;
  onRemove: () => Promise<void>;
  onHistory?: () => void;
  onRegenerate?: () => Promise<void>;
  /** Back and Forward through the mascots shown this visit; `undefined` when there's none to go to.
   * The arrows appear after Regenerate once there's another mascot, so Regenerate never moves. */
  mascotSteps?: { back?: () => void; forward?: () => void };
  localDraft?: boolean;
  onBusyChange?: (busy: boolean) => void;
}) {
  const [phase, setPhase] = useState<Phase>({ kind: "idle" });
  const [error, setError] = useState<string>();
  const [done, setDone] = useState<string>();
  const [menu, setMenu] = useState(false);
  // Touch layouts choose from the same sheet as the composer; elsewhere the
  // file dialog opens directly, as the composer's "Upload a file" does.
  const [sources, setSources] = useState(false);
  const pick = () => (touchLayout() ? setSources(true) : input.current?.click());
  const [dropping, setDropping] = useState(false);
  // `keep`: the animation can upload as it is (any GIF, or an animated WebP/PNG within the limits).
  const [draft, setDraft] = useState<{ file: Blob; animation: boolean; keep: boolean }>();
  const active = useRef(true);
  useEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
    };
  }, []);
  // Uploads are optional server configuration (503): the picker steps back once the server says so.
  const [unavailable, setUnavailable] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const menuId = useId();
  const busy = phase.kind !== "idle" || !!draft;
  useEffect(() => {
    onBusyChange?.(busy);
  }, [busy, onBusyChange]);
  // The edit button is disabled while a request runs and the menu item that
  // started it is gone, so focus falls to the page. Keyboard users continue
  // from the edit button instead of the top of the page or dialog.
  const refocus = useRef(false);
  useEffect(() => {
    if (busy || !refocus.current) return;
    refocus.current = false;
    if (!document.activeElement || document.activeElement === document.body)
      frame.current?.querySelector<HTMLButtonElement>(".picture-settings-edit")?.focus();
  }, [busy]);
  const offersMenu = removable || !!onHistory;

  // A click or tap anywhere else closes the menu.
  useEffect(() => {
    if (!menu) return;
    const outside = (event: PointerEvent) => {
      if (!frame.current?.contains(event.target as Node)) setMenu(false);
    };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [menu]);

  const cancelEdit = useCallback(() => setDraft(undefined), []);
  const choose = async (source: Blob | string) => {
    if (busy || unavailable) return;
    setMenu(false);
    refocus.current = true;
    setError(undefined);
    setDone(undefined);
    setPhase({ kind: "preparing" });
    try {
      let file: Blob;
      if (typeof source === "string") {
        const response = await fetch(source, {
          credentials: "omit",
          referrerPolicy: "no-referrer",
          signal: AbortSignal.timeout(15_000),
        });
        if (!response.ok) throw new PictureError("Couldn’t open this picture. Choose the original file again.");
        file = await response.blob();
      } else file = source;
      if (file.size > 64 * 1024 * 1024) throw new PictureError(pictureMessages.tooLarge);
      const head = new Uint8Array(await file.slice(0, 65536).arrayBuffer());
      const gif = !!gifSize(head);
      const animated = animatedPicture(head);
      const keep = gif || (!!animated && animationUploadsUnchanged(file.size, animated));
      if (active.current) setDraft({ file, keep, animation: gif || pngIsAnimated(head) || !!webpInfo(head)?.animated });
    } catch (reason) {
      if (active.current) setError(uploadError(reason));
    } finally {
      if (active.current) setPhase({ kind: "idle" });
    }
  };
  const upload = async (file: Blob, edit?: AttachmentEdit) => {
    setDraft(undefined);
    setPhase({ kind: "preparing" });
    try {
      await onUpload(file, (fraction) => setPhase({ kind: "uploading", progress: fraction }), edit);
      setDone(localDraft ? "Picture ready to save." : `${title} updated.`);
    } catch (reason) {
      if (reason instanceof PictureError && reason.status === 503) setUnavailable(true);
      else setError(uploadError(reason));
    } finally {
      setPhase({ kind: "idle" });
    }
  };

  const remove = async () => {
    refocus.current = true;
    setError(undefined);
    setDone(undefined);
    setPhase({ kind: "removing" });
    try {
      await onRemove();
      setDone(localDraft ? "Removal ready to save." : `${title} removed.`);
    } catch (reason) {
      setError(removeFailed(reason));
    } finally {
      setPhase({ kind: "idle" });
    }
  };

  const status =
    phase.kind === "regenerating"
      ? "Regenerating…"
      : phase.kind === "preparing"
        ? "Preparing…"
        : phase.kind === "uploading"
          ? `Uploading… ${Math.round(phase.progress * 100)}%`
          : phase.kind === "removing"
            ? "Removing…"
            : unavailable
              ? pictureMessages.unavailable
              : done;
  // With uploads unavailable, the frame still offers removal of a custom picture.
  // Regenerating swaps the picture in place: the edit badge keeps its look
  // (it only ignores presses) and the picture isn't dimmed, so nothing flashes.
  const regenerating = phase.kind === "regenerating";
  const disabled = (busy && !regenerating) || (unavailable && !offersMenu);

  return (
    <section
      className="picture-settings"
      aria-label={title}
      aria-busy={busy}
      data-regenerating={regenerating || undefined}
    >
      <div
        ref={frame}
        className="picture-settings-frame"
        onKeyDown={(event) => {
          // The menu's Escape closes the menu, not the dialog around it.
          if (event.key !== "Escape" || !menu) return;
          event.preventDefault();
          setMenu(false);
          frame.current?.querySelector<HTMLButtonElement>(".picture-settings-edit")?.focus();
        }}
      >
        <button
          type="button"
          className="picture-settings-edit"
          data-mascot={mascot || undefined}
          data-dropping={dropping || undefined}
          onDragOver={(event) => {
            if (!event.dataTransfer.types.includes("Files")) return;
            event.preventDefault();
            event.stopPropagation();
            event.dataTransfer.dropEffect = busy || unavailable ? "none" : "copy";
            setDropping(!busy && !unavailable);
          }}
          onDragLeave={(event) => {
            if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDropping(false);
          }}
          onDrop={(event) => {
            event.preventDefault();
            event.stopPropagation();
            setDropping(false);
            const file = event.dataTransfer.files[0];
            if (file) void choose(file);
          }}
          aria-label={`Change ${title.toLowerCase()}`}
          title={`Change ${title.toLowerCase()}`}
          disabled={disabled}
          aria-disabled={regenerating || undefined}
          aria-haspopup={offersMenu ? "menu" : undefined}
          aria-expanded={offersMenu ? menu : undefined}
          aria-controls={offersMenu && menu ? menuId : undefined}
          onClick={() => {
            if (regenerating) return;
            if (offersMenu) setMenu((open) => !open);
            else pick();
          }}
        >
          <span className="picture-settings-preview" data-mascot={mascot || undefined}>
            {preview}
          </span>
          <span className="picture-settings-badge" aria-hidden="true">
            {dropping ? <ImageUp size={15} /> : <Pencil size={15} strokeWidth={2.4} />}
          </span>
        </button>
        {menu && (
          <div
            id={menuId}
            className="picture-settings-menu"
            role="menu"
            aria-label={title}
            onKeyDown={(event) => {
              if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
              event.preventDefault();
              const items = [...event.currentTarget.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")];
              const at = items.indexOf(document.activeElement as HTMLButtonElement);
              const step = event.key === "ArrowDown" ? 1 : -1;
              items[(at + step + items.length) % items.length]?.focus();
            }}
          >
            {removable && (
              <button
                type="button"
                role="menuitem"
                autoFocus
                disabled={unavailable || !currentUrl}
                onClick={() => {
                  if (currentUrl) void choose(currentUrl);
                }}
              >
                <Pencil size={16} aria-hidden="true" />
                Edit {noun}
              </button>
            )}
            <button
              type="button"
              role="menuitem"
              autoFocus={!removable}
              disabled={unavailable}
              onClick={() => {
                setMenu(false);
                pick();
              }}
            >
              <ImageUp size={16} aria-hidden="true" />
              Choose a new {noun}
            </button>
            {onHistory && (
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setMenu(false);
                  setDone(undefined);
                  setError(undefined);
                  frame.current?.querySelector<HTMLButtonElement>(".picture-settings-edit")?.focus();
                  onHistory();
                }}
              >
                <Images size={16} aria-hidden="true" />
                Previous pictures
              </button>
            )}
            {removable && (
              <button
                type="button"
                role="menuitem"
                className="picture-settings-remove"
                onClick={() => {
                  setMenu(false);
                  void remove();
                }}
              >
                <Trash2 size={16} aria-hidden="true" />
                Remove {noun}
              </button>
            )}
          </div>
        )}
      </div>
      {onRegenerate && !removable && (
        <div className="mt-2 flex items-center gap-2">
          <button
            type="button"
            className="inline-flex min-h-11 items-center gap-2 rounded-control border border-border bg-surface px-3 text-[.85rem] text-content hover:bg-surface-raised disabled:cursor-wait disabled:text-content-muted focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-terracotta"
            disabled={busy}
            onClick={async () => {
              if (busy) return;
              setMenu(false);
              setError(undefined);
              setDone(undefined);
              setPhase({ kind: "regenerating" });
              try {
                await onRegenerate();
                setDone(localDraft ? "Avatar ready to save." : "Avatar regenerated.");
              } catch (reason) {
                setError(
                  reason instanceof AccountApiError && reason.status === 409
                    ? "Your picture changed on another device. Remove your custom picture before regenerating."
                    : "Couldn’t generate a new avatar. Try again.",
                );
              } finally {
                setPhase({ kind: "idle" });
              }
            }}
          >
            <RefreshCw size={16} aria-hidden="true" />
            Regenerate avatar
          </button>
          {mascotSteps && (mascotSteps.back || mascotSteps.forward) && (
            <>
              <button
                type="button"
                className={stepClass}
                aria-label="Previous avatar"
                title="Previous avatar"
                disabled={busy || !mascotSteps.back}
                onClick={mascotSteps.back}
              >
                <ChevronLeft size={16} aria-hidden="true" />
              </button>
              <button
                type="button"
                className={stepClass}
                aria-label="Next avatar"
                title="Next avatar"
                disabled={busy || !mascotSteps.forward}
                onClick={mascotSteps.forward}
              >
                <ChevronRight size={16} aria-hidden="true" />
              </button>
            </>
          )}
        </div>
      )}
      <input
        ref={(element) => {
          input.current = element;
          // Canceling the native picker must not dismiss any enclosing dialogs.
          const cancel = (event: Event) => event.stopPropagation();
          element?.addEventListener("cancel", cancel);
          return () => element?.removeEventListener("cancel", cancel);
        }}
        type="file"
        accept="image/*"
        hidden
        tabIndex={-1}
        onChange={(event) => {
          const file = event.currentTarget.files?.[0];
          // Clear it, so choosing the same file again still counts as a change.
          event.currentTarget.value = "";
          if (file) void choose(file);
        }}
      />
      <PictureSourceSheet
        open={sources}
        title={noun === "icon" ? "Choose an icon" : `Choose a ${noun}`}
        onChoose={(file) => void choose(file)}
        onClose={() => setSources(false)}
      />
      {draft?.animation ? (
        <div className="picture-settings-animation" role="group" aria-label="Animated picture">
          <p>
            Editing saves a still frame and removes animation.
            {!draft.keep && ` ${pictureMessages.animationLimit}`}
          </p>
          {draft.keep && (
            <button type="button" onClick={() => void upload(draft.file)}>
              Keep original animation
            </button>
          )}
          <button type="button" onClick={() => setDraft({ ...draft, animation: false })}>
            Edit still frame
          </button>
          <button type="button" onClick={cancelEdit}>
            Cancel
          </button>
        </div>
      ) : (
        draft && (
          <LazyBoundary resetKey={draft.file}>
            <AttachmentEditor
              file={draft.file}
              kind="image"
              name={title}
              tool="crop"
              pictureMode
              saveLabel={localDraft ? "Apply crop" : undefined}
              anchor={frame.current?.querySelector<HTMLButtonElement>(".picture-settings-edit") ?? undefined}
              onCancel={cancelEdit}
              onSave={(edit) => void upload(draft.file, edit)}
            />
          </LazyBoundary>
        )
      )}
      {error ? (
        <p className="picture-settings-error" role="alert">
          {error}
        </p>
      ) : (
        <p className="picture-settings-status" role="status">
          {status}
        </p>
      )}
    </section>
  );
}

/** A mascot holding up a "change me!" sign: one picture, drawn in the mascot's 256 × 256 space. */
function ChangeMe({ avatarId }: { avatarId?: number | null }) {
  const mascot = avatarUrl(avatarId);
  if (!mascot) return null;
  return (
    <svg className="picture-settings-change-me" viewBox="0 0 256 256" aria-hidden="true" data-avatar-id={avatarId}>
      <image href={mascot} width="256" height="256" />
      <image href="/images/avatars/change-me.svg" width="256" height="256" />
    </svg>
  );
}

function removalError(error: unknown, purpose: "avatar" | "spaceIcon", fallback: string) {
  const status = error instanceof AccountApiError || error instanceof SpacesApiError ? error.status : undefined;
  if (status === 401 || status === 404 || status === 503) return pictureErrorMessage(status, undefined, purpose);
  // fetch() rejects with a TypeError when the network or server can't be reached.
  if (error instanceof TypeError) return "Couldn’t reach Caper. Check your connection.";
  return fallback;
}

export interface ProfilePictureDraft {
  avatarId: number;
  avatarAsset?: string;
  avatarUrl?: string;
  upload?: PreparedPicture;
  uploadedAsset?: string;
}

/** All choices stay in the parent profile draft; no account mutations here. */
export function ProfilePictureSettings({
  account,
  draft,
  onChange,
  onBusyChange,
}: {
  account: Account;
  draft: ProfilePictureDraft;
  onChange: (draft: ProfilePictureDraft) => void;
  onBusyChange: (busy: boolean) => void;
}) {
  const name = account.displayName ?? account.username ?? "You";
  const [history, setHistory] = useState(false);
  const closeHistory = useCallback(() => setHistory(false), []);
  const [previewUrl, setPreviewUrl] = useState<string>();
  useEffect(() => {
    if (!draft.upload) {
      setPreviewUrl(undefined);
      return;
    }
    const url = URL.createObjectURL(draft.upload.blob);
    setPreviewUrl(url);
    return () => URL.revokeObjectURL(url);
  }, [draft.upload]);
  const hasPicture = !!draft.upload || !!draft.avatarAsset;
  // Every mascot shown this visit, so Back and Forward return to one the person liked.
  // Regenerating adds to the end, so going back first never loses one.
  const [mascots, setMascots] = useState(() => ({ ids: [draft.avatarId], at: 0 }));
  const showMascot = (ids: number[], at: number) => {
    setMascots({ ids, at });
    onChange({ avatarId: ids[at]! });
  };
  return (
    <>
      <PictureEditor
        key={account.id}
        title="Profile picture"
        noun="picture"
        preview={
          draft.upload ? (
            <Picture localPreview={previewUrl} />
          ) : hasPicture || !avatarUrl(draft.avatarId) ? (
            <Avatar person={draft} name={name} />
          ) : (
            <ChangeMe avatarId={draft.avatarId} />
          )
        }
        removable={hasPicture}
        mascot={!hasPicture && !!avatarUrl(draft.avatarId)}
        currentUrl={draft.upload ? previewUrl : draft.avatarUrl}
        localDraft
        onBusyChange={onBusyChange}
        removeFailed={(error) => removalError(error, "avatar", "Couldn’t remove your picture. Try again.")}
        onUpload={async (file, _progress, edit) => {
          onChange({ avatarId: draft.avatarId, upload: await preparePicture(file, edit) });
        }}
        onRemove={async () => {
          onChange({ avatarId: draft.avatarId });
        }}
        onHistory={() => setHistory(true)}
        onRegenerate={async () => {
          const ids = [...mascots.ids, (draft.avatarId + 1 + Math.floor(Math.random() * 799)) % 800];
          showMascot(ids, ids.length - 1);
        }}
        mascotSteps={{
          back: mascots.at > 0 ? () => showMascot(mascots.ids, mascots.at - 1) : undefined,
          forward: mascots.at < mascots.ids.length - 1 ? () => showMascot(mascots.ids, mascots.at + 1) : undefined,
        }}
      />
      {history && (
        <AvatarHistory
          account={{ ...account, avatarId: draft.avatarId, avatarAsset: draft.avatarAsset, avatarUrl: draft.avatarUrl }}
          onClose={closeHistory}
          onSelect={(selected) => {
            onChange({ avatarId: draft.avatarId, ...selected });
            closeHistory();
          }}
        />
      )}
    </>
  );
}

/** Manage space (owners only): the icon or initial tile in its frame. */
export function SpaceIconSettings({ space, onChanged }: { space: Space; onChanged: (space: Space) => void }) {
  return (
    <PictureEditor
      key={space.id}
      title="Space icon"
      noun="icon"
      preview={
        <span className="picture-settings-tile">
          <SpaceIcon space={space} />
        </span>
      }
      removable={!!space.iconAsset}
      currentUrl={space.iconUrl}
      removeFailed={(error) => removalError(error, "spaceIcon", "Couldn’t remove the space icon. Try again.")}
      onUpload={async (file, progress, edit) =>
        onChanged(await uploadSpaceIcon(space.id, file, progress, undefined, edit))
      }
      onRemove={async () => onChanged(await removeSpaceIcon(space.id))}
    />
  );
}
