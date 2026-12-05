import { useEffect, useRef, useState, type FormEvent } from "react";
import { ImagePlus } from "lucide-react";
import { Dialog } from "./Dialog";
import {
  closeAddEmoji,
  loadEmojiSpaces,
  normalizedEmojiName,
  suggestedEmojiName,
  typedEmojiNameInput,
  useAddEmojiRequest,
  useEmojiSpaces,
  validEmojiName,
} from "../chat/custom-emoji.ts";
import { nameEmoji, prepareEmoji, uploadEmojiImage } from "../chat/emoji-upload.ts";
import { PictureError } from "../account/picture-upload.ts";
import type { PreparedPicture } from "../account/picture-upload.ts";
import "./add-emoji.css";

/** The app's one Add emoji dialog, opened from any reaction picker or a space's settings. */
export default function AddEmojiDialogHost() {
  const request = useAddEmojiRequest();
  if (!request) return null;
  return <AddEmojiDialog initialSpaceId={request.spaceId} onClose={closeAddEmoji} />;
}

function AddEmojiDialog({ initialSpaceId, onClose }: { initialSpaceId?: string; onClose: () => void }) {
  const spaces = useEmojiSpaces();
  const allowed = (spaces ?? []).filter((space) => space.canCreate);
  const [spaceId, setSpaceId] = useState(initialSpaceId);
  const [picture, setPicture] = useState<PreparedPicture>();
  const [preview, setPreview] = useState<string>();
  const [name, setName] = useState("");
  const [error, setError] = useState<string>();
  const [stage, setStage] = useState<"idle" | "preparing" | "saving">("idle");
  // An upload kept after a name clash, so only the name is sent again.
  const uploaded = useRef<{ picture: PreparedPicture; spaceId: string; asset: string }>(undefined);
  const input = useRef<HTMLInputElement>(null);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    void loadEmojiSpaces().catch(() => {});
    return () => {
      mounted.current = false;
    };
  }, []);
  useEffect(() => () => (preview ? URL.revokeObjectURL(preview) : undefined), [preview]);
  const chosen = allowed.find((space) => space.id === spaceId) ?? allowed[0];
  const busy = stage !== "idle";

  const choose = async (file: File | undefined) => {
    if (!file) return;
    setError(undefined);
    setStage("preparing");
    try {
      const prepared = await prepareEmoji(file);
      if (!mounted.current) return;
      setPicture(prepared);
      setPreview(URL.createObjectURL(prepared.blob));
      if (!name) setName(suggestedEmojiName(file.name));
    } catch (reason) {
      if (!mounted.current) return;
      setError(reason instanceof PictureError ? reason.message : "Couldn’t open that picture. Try another one.");
    } finally {
      if (mounted.current) setStage("idle");
    }
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const normalized = normalizedEmojiName(name);
    if (!picture) return setError("Choose a picture first.");
    if (!validEmojiName(normalized)) return setError("Use 2–32 letters, numbers or underscores.");
    if (!chosen) return setError("You can’t add emoji to any of your spaces.");
    setError(undefined);
    setStage("saving");
    try {
      const previous = uploaded.current;
      const asset =
        previous && previous.picture === picture && previous.spaceId === chosen.id
          ? previous.asset
          : await uploadEmojiImage(chosen.id, picture);
      uploaded.current = { picture, spaceId: chosen.id, asset };
      await nameEmoji(chosen.id, asset, normalized);
      onClose();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Couldn’t add your emoji. Try again.");
      setStage("idle");
    }
  };

  return (
    <Dialog
      title="Add emoji"
      description="Everyone in the space can react with it, anywhere in Caper."
      dismissOnBackdrop={!busy && !picture}
      closeDisabled={stage === "saving"}
      onClose={onClose}
    >
      <form className="add-emoji" onSubmit={(event) => void submit(event)}>
        <fieldset disabled={stage === "saving"}>
          <div className="add-emoji-step">
            <strong>1. Choose a picture</strong>
            <p>Square images with transparent backgrounds work best. Larger images are resized automatically.</p>
            <div className="add-emoji-picture">
              {(["light", "dark"] as const).map((tone) => (
                <span key={tone} className={`add-emoji-preview add-emoji-preview-${tone}`}>
                  {preview ? (
                    <img src={preview} alt={tone === "light" ? "Preview on a light background" : ""} />
                  ) : (
                    <ImagePlus aria-hidden="true" />
                  )}
                </span>
              ))}
              <button
                type="button"
                className="secondary"
                data-initial-focus
                disabled={busy}
                onClick={() => input.current?.click()}
              >
                {stage === "preparing" ? "Preparing…" : picture ? "Choose another" : "Choose picture"}
              </button>
              <input
                ref={input}
                type="file"
                hidden
                accept="image/png,image/jpeg,image/webp,image/gif,image/heic,image/heif"
                onChange={(event) => {
                  void choose(event.target.files?.[0]);
                  event.target.value = "";
                }}
              />
            </div>
          </div>
          <label className="space-field add-emoji-step">
            <strong>2. Give it a name</strong>
            <span className="add-emoji-name">
              <span aria-hidden="true">:</span>
              <input
                value={name}
                autoComplete="off"
                autoCapitalize="none"
                spellCheck={false}
                placeholder="party_parrot"
                onChange={(event) => {
                  setName(typedEmojiNameInput(event.currentTarget));
                  setError(undefined);
                }}
              />
              <span aria-hidden="true">:</span>
            </span>
          </label>
          {allowed.length > 1 && (
            <label className="space-field add-emoji-step">
              <strong>3. Add it to</strong>
              <select value={chosen?.id} onChange={(event) => setSpaceId(event.target.value)}>
                {allowed.map((space) => (
                  <option key={space.id} value={space.id}>
                    {space.name}
                  </option>
                ))}
              </select>
            </label>
          )}
          {error && (
            <p className="space-form-error" role="alert">
              {error}
            </p>
          )}
          <div className="space-dialog-actions">
            <button type="button" className="secondary" onClick={onClose}>
              Cancel
            </button>
            <button type="submit" className="primary" disabled={busy || !picture || !name.trim() || !chosen}>
              {stage === "saving" ? "Saving…" : "Save"}
            </button>
          </div>
        </fieldset>
      </form>
    </Dialog>
  );
}
