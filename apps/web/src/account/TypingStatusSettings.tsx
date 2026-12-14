import { useEffect, useId, useRef, useState } from "react";
import { X } from "lucide-react";
import EmojiButton from "../chat/EmojiButton.tsx";
import ReactionEmoji from "../chat/ReactionEmoji.tsx";
import { typingIndicator } from "../chat/typing.ts";
import type { TypingStatus } from "../chat/types.ts";
import { getTypingStatus, setTypingStatus } from "../spaces/client.ts";
import "./privacy.css";

const EMOJI_MAX = 3;
const VERB_MAX = 24;

/** "Typing status": up to three emoji and the word that replaces "typing" when
 * others see you type ("Rose is yapping…"). Saves with its Save button. */
export default function TypingStatusSettings({ name }: { name: string }) {
  const [saved, setSaved] = useState<TypingStatus>();
  const [emojis, setEmojis] = useState<string[]>([]);
  const [verb, setVerb] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string>();
  const [notice, setNotice] = useState<string>();
  const id = useId();
  const request = useRef(0);

  const load = () => {
    const current = ++request.current;
    setError(undefined);
    void getTypingStatus()
      .then((status) => {
        if (current !== request.current) return;
        setSaved(status);
        setEmojis(status.emojis);
        setVerb(status.verb ?? "");
      })
      .catch(() => {
        if (current === request.current) setError("Couldn’t load your typing status.");
      });
  };
  useEffect(() => {
    load();
    return () => {
      request.current++;
    };
  }, []);

  const draft: TypingStatus = { emojis, verb: verb.trim() || null };
  const changed = !!saved && JSON.stringify(draft) !== JSON.stringify(saved);
  const preview = typingIndicator([{ id: "preview", name, isGuest: false, typingStatus: draft }]);

  const save = (next: TypingStatus) => {
    setSaving(true);
    setError(undefined);
    setNotice(undefined);
    void setTypingStatus(next)
      .then((status) => {
        setSaved(status);
        setEmojis(status.emojis);
        setVerb(status.verb ?? "");
        setNotice("Saved.");
      })
      .catch(() => setError("Couldn’t save your changes. Try again."))
      .finally(() => setSaving(false));
  };

  return (
    <section className="privacy-settings typing-status-settings" aria-labelledby={`${id}-title`}>
      <h3 id={`${id}-title`}>Typing status</h3>
      <div className="typing-status-card">
        <p className="typing-status-hint">Add up to {EMOJI_MAX} emoji or replace “typing” with your own word.</p>
        <p className="typing-status-preview" aria-label="Preview">
          {preview.emojis.length ? (
            <span className="chat-typing-emojis" aria-hidden="true">
              {preview.emojis.map((emoji, index) => (
                <ReactionEmoji key={index} emoji={emoji} size={16} />
              ))}
            </span>
          ) : (
            <span className="chat-typing-dots" aria-hidden="true">
              <i />
              <i />
              <i />
            </span>
          )}
          <span>{preview.label}</span>
        </p>
        <fieldset disabled={!saved || saving}>
          <legend>Emoji (up to {EMOJI_MAX})</legend>
          <div className="typing-status-emojis">
            {emojis.map((emoji, index) => (
              <button
                key={index}
                type="button"
                className="typing-status-emoji"
                aria-label={`Remove ${emoji}`}
                title="Remove"
                onClick={() => setEmojis(emojis.filter((_, at) => at !== index))}
              >
                <ReactionEmoji emoji={emoji} size={20} />
                <X size={12} aria-hidden="true" />
              </button>
            ))}
            {emojis.length < EMOJI_MAX && (
              <span className="typing-status-add">
                <EmojiButton
                  label="Add a typing emoji"
                  disabled={!saved || saving}
                  onSelect={(emoji) => setEmojis((current) => [...current, emoji].slice(0, EMOJI_MAX))}
                />
              </span>
            )}
          </div>
        </fieldset>
        <div className="typing-status-verb">
          <span id={`${id}-verb-label`}>Custom word</span>
          <input
            aria-labelledby={`${id}-verb-label`}
            type="text"
            value={verb}
            maxLength={VERB_MAX}
            placeholder="typing"
            disabled={!saved || saving}
            onChange={(event) => setVerb(event.target.value)}
          />
        </div>
        <div className="typing-status-actions">
          <button
            type="button"
            className="privacy-notification-enable"
            disabled={!changed || saving}
            onClick={() => save(draft)}
          >
            {saving ? "Saving…" : "Save"}
          </button>
          {saved && (saved.emojis.length > 0 || saved.verb) && (
            <button
              type="button"
              className="typing-status-reset"
              disabled={saving}
              onClick={() => save({ emojis: [], verb: null })}
            >
              Reset
            </button>
          )}
          {notice && !changed && (
            <span className="typing-status-notice" role="status">
              {notice}
            </span>
          )}
        </div>
        {error && (
          <p className="privacy-error" role="alert">
            {error}
            {!saved && (
              <button type="button" onClick={load}>
                Try again
              </button>
            )}
          </p>
        )}
      </div>
    </section>
  );
}
