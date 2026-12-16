import { useEffect, useState } from "react";
import { Check, Pencil, Plus, Trash2, X } from "lucide-react";
import ReactionEmoji from "../chat/ReactionEmoji.tsx";
import {
  customKey,
  loadEmojiSpaces,
  normalizedEmojiName,
  requestAddEmoji,
  typedEmojiNameInput,
  useEmojiSpaces,
  validEmojiName,
} from "../chat/custom-emoji.ts";
import {
  loadSpaceEmojis,
  removeEmoji,
  renameEmoji,
  setEmojiSharing,
  type SpaceEmoji,
  type SpaceEmojiList,
} from "../chat/emoji-upload.ts";
import "./add-emoji.css";

/** Manage space -> Emoji: the space's custom emoji, who added each, and what you may change. */
export default function SpaceEmojiSettings({ spaceId, selfId }: { spaceId: string; selfId?: string }) {
  const [list, setList] = useState<SpaceEmojiList>();
  const [error, setError] = useState<string>();
  const [editing, setEditing] = useState<string>();
  const [confirming, setConfirming] = useState<string>();
  const [draft, setDraft] = useState("");
  const [pending, setPending] = useState(false);
  // The catalog changes when someone here adds one; reload alongside it.
  const catalog = useEmojiSpaces();
  useEffect(() => {
    let current = true;
    loadSpaceEmojis(spaceId).then(
      (loaded) => current && setList(loaded),
      (reason: unknown) =>
        current && setError(reason instanceof Error ? reason.message : "Couldn’t load custom emoji."),
    );
    return () => {
      current = false;
    };
  }, [spaceId, catalog]);

  const run = async (action: () => Promise<void>) => {
    setPending(true);
    setError(undefined);
    try {
      await action();
      await loadEmojiSpaces().catch(() => {});
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Couldn’t save your changes. Try again.");
    } finally {
      setPending(false);
    }
  };
  const editable = (emoji: SpaceEmoji) => !!list && (list.canManage || (list.canCreate && emoji.creator.id === selfId));

  return (
    <section className="space-emoji-settings" aria-labelledby={`${spaceId}-emoji`}>
      <header>
        <h3 id={`${spaceId}-emoji`}>Emoji</h3>
        {list?.canCreate && (
          <button type="button" className="secondary" onClick={() => requestAddEmoji(spaceId)}>
            <Plus size={14} aria-hidden="true" /> Add emoji
          </button>
        )}
      </header>
      <p>
        {list?.emojiSharing
          ? "Custom emoji that members can react with anywhere in Caper."
          : "Custom emoji that members can react with in this space."}
      </p>
      {list?.canManage && (
        <label className="space-emoji-sharing">
          <span>Let members use this space’s emoji in other spaces and DMs</span>
          <input
            type="checkbox"
            role="switch"
            checked={list.emojiSharing}
            disabled={pending}
            onChange={(event) => {
              const next = event.target.checked;
              void run(async () => {
                const saved = await setEmojiSharing(spaceId, next);
                setList((current) => (current ? { ...current, emojiSharing: saved } : current));
              });
            }}
          />
        </label>
      )}
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
      {list && !list.emojis.length && <p>No custom emoji yet.</p>}
      {!!list?.emojis.length && (
        <ul className="space-emoji-list">
          {list.emojis.map((emoji) => (
            <li key={emoji.id}>
              <ReactionEmoji emoji={customKey(emoji.id)} custom={emoji} size={32} />
              {editing === emoji.id ? (
                <form
                  onSubmit={(event) => {
                    event.preventDefault();
                    const name = normalizedEmojiName(draft);
                    if (!validEmojiName(name)) return setError("Use 2–32 letters, numbers or underscores.");
                    void run(async () => {
                      await renameEmoji(spaceId, emoji.id, name);
                      setEditing(undefined);
                    });
                  }}
                >
                  <input
                    autoFocus
                    aria-label={`New name for :${emoji.name}:`}
                    value={draft}
                    autoComplete="off"
                    autoCapitalize="none"
                    spellCheck={false}
                    disabled={pending}
                    onChange={(event) => setDraft(typedEmojiNameInput(event.currentTarget))}
                  />
                  <span className="space-emoji-actions">
                    <button type="submit" aria-label="Save name" disabled={pending}>
                      <Check size={16} />
                    </button>
                    <button type="button" aria-label="Cancel rename" onClick={() => setEditing(undefined)}>
                      <X size={16} />
                    </button>
                  </span>
                </form>
              ) : (
                <>
                  <span className="space-emoji-meta">
                    <strong>:{emoji.name}:</strong>
                    <span>Added by {emoji.creator.displayName || emoji.creator.username || "a former member"}</span>
                  </span>
                  {editable(emoji) && (
                    <span className="space-emoji-actions">
                      {confirming === emoji.id ? (
                        <>
                          <button
                            type="button"
                            className="danger"
                            disabled={pending}
                            onClick={() => void run(() => removeEmoji(spaceId, emoji.id))}
                          >
                            Remove
                          </button>
                          <button
                            type="button"
                            aria-label="Keep emoji"
                            title="Keep"
                            onClick={() => setConfirming(undefined)}
                          >
                            <X size={16} />
                          </button>
                        </>
                      ) : (
                        <>
                          <button
                            type="button"
                            aria-label={`Rename :${emoji.name}:`}
                            title="Rename"
                            onClick={() => {
                              setDraft(emoji.name);
                              setEditing(emoji.id);
                            }}
                          >
                            <Pencil size={16} />
                          </button>
                          <button
                            type="button"
                            aria-label={`Remove :${emoji.name}:`}
                            title="Remove"
                            onClick={() => setConfirming(emoji.id)}
                          >
                            <Trash2 size={16} />
                          </button>
                        </>
                      )}
                    </span>
                  )}
                </>
              )}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
