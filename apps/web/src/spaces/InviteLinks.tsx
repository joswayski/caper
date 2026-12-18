import { type KeyboardEvent, useEffect, useId, useState } from "react";
import {
  autoUpdate,
  flip,
  FloatingFocusManager,
  offset,
  shift,
  useClick,
  useDismiss,
  useFloating,
  useInteractions,
  useRole,
} from "@floating-ui/react";
import { ArrowRight, Ban, ChevronDown, Copy, RefreshCw, Settings } from "lucide-react";
import { Dialog, PendingLabel } from "./Dialog";
import {
  type Channel,
  createInviteLink,
  DEFAULT_INVITE_EXPIRY,
  DEFAULT_INVITE_MAX_USES,
  ensureDefaultInviteLink,
  INVITE_EXPIRY_UNITS,
  type InviteExpiryUnit,
  inviteExpirySeconds,
  inviteMaxUses,
  MAX_INVITE_USES,
  type InviteLink,
  inviteCode,
  inviteLinkSummary,
  inviteUrl,
  joinInvite,
  listInviteLinks,
  regenerateInviteLink,
  removeVanityLink,
  revokeInviteLink,
  setVanityLink,
  getVanityLink,
  vanityNameError,
  type Space,
  SpacesApiError,
} from "./client";
import { friendlyError } from "./errors";

function InviteLinkActions({
  disabled,
  regenerate,
  settings,
  deactivate,
}: {
  disabled: boolean;
  regenerate: () => void;
  settings: () => void;
  deactivate: () => void;
}) {
  const [open, setOpen] = useState(false);
  const warningId = useId();
  const { refs, floatingStyles, context } = useFloating({
    open,
    onOpenChange: setOpen,
    placement: "bottom-end",
    strategy: "fixed",
    middleware: [offset(8), flip(), shift({ padding: 12, crossAxis: true })],
    whileElementsMounted: autoUpdate,
  });
  const { getReferenceProps, getFloatingProps } = useInteractions([
    useClick(context),
    useDismiss(context),
    useRole(context),
  ]);
  const choose = (action: () => void) => {
    setOpen(false);
    action();
  };
  const dismissOnEscape = (event: KeyboardEvent<HTMLElement>) => {
    if (!open || event.key !== "Escape") return;
    // The surrounding native dialog handles Escape on key-down too.
    event.preventDefault();
    event.stopPropagation();
    if (!event.nativeEvent.isComposing) setOpen(false);
  };
  return (
    <>
      <button
        ref={refs.setReference}
        type="button"
        className="primary invite-link-more"
        disabled={disabled}
        aria-label="More invite options"
        title="More invite options"
        {...getReferenceProps({ onKeyDown: dismissOnEscape })}
      >
        <ChevronDown size={16} aria-hidden="true" />
      </button>
      {open && (
        <FloatingFocusManager context={context} modal={false}>
          <div
            ref={refs.setFloating}
            style={floatingStyles}
            className="invite-link-menu"
            aria-label="More invite options"
            {...getFloatingProps({ onKeyDown: dismissOnEscape })}
          >
            <button
              type="button"
              disabled={disabled}
              aria-label="Regenerate link"
              title="Regenerate link"
              aria-describedby={warningId}
              onClick={() => choose(regenerate)}
            >
              <RefreshCw size={16} aria-hidden="true" />
              <span>
                Regenerate link
                <small id={warningId}>Creates a new 30-day link (up to 100 joins). The old link stops working.</small>
              </span>
            </button>
            <button type="button" onClick={() => choose(settings)}>
              <Settings size={16} aria-hidden="true" /> Custom links
            </button>
            <button
              type="button"
              className="invite-link-menu-danger"
              disabled={disabled}
              onClick={() => choose(deactivate)}
            >
              <Ban size={16} aria-hidden="true" /> Deactivate link
            </button>
          </div>
        </FloatingFocusManager>
      )}
    </>
  );
}

/** Reuses the default link when inviting; custom links stay behind settings. */
export function InviteLinkManager({
  spaceId,
  channels,
  prepareDefault = false,
  channelId,
}: {
  spaceId: string;
  channels: Channel[];
  prepareDefault?: boolean;
  /** Explicit public-channel entry context; omitted for the space default. */
  channelId?: string;
}) {
  const publicChannels = channels.filter((channel) => !channel.private);
  const [links, setLinks] = useState<InviteLink[]>();
  const [defaultCode, setDefaultCode] = useState<string>();
  const [expiryAmount, setExpiryAmount] = useState(DEFAULT_INVITE_EXPIRY.amount);
  const [expiryUnit, setExpiryUnit] = useState<InviteExpiryUnit>(DEFAULT_INVITE_EXPIRY.unit);
  const [usesText, setUsesText] = useState(DEFAULT_INVITE_MAX_USES);
  const [landing, setLanding] = useState<string | null>(publicChannels[0]?.id ?? null);
  const [pending, setPending] = useState(true);
  const [copied, setCopied] = useState<string>();
  const [error, setError] = useState<string>();
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [confirmation, setConfirmation] = useState<{ action: "regenerate" | "deactivate"; code: string }>();
  const [now, setNow] = useState(Date.now);
  const ids = useId();
  useEffect(() => {
    let interval: ReturnType<typeof setInterval> | undefined;
    const sync = () => {
      if (document.hidden) {
        if (interval !== undefined) {
          clearInterval(interval);
          interval = undefined;
        }
        return;
      }
      setNow(Date.now());
      interval ??= setInterval(() => setNow(Date.now()), 30_000);
    };
    if (!document.hidden) interval = setInterval(() => setNow(Date.now()), 30_000);
    document.addEventListener("visibilitychange", sync);
    return () => {
      if (interval !== undefined) clearInterval(interval);
      document.removeEventListener("visibilitychange", sync);
    };
  }, []);
  useEffect(() => {
    let current = true;
    void (async () => {
      try {
        if (prepareDefault) {
          const link = await ensureDefaultInviteLink(spaceId, channelId);
          if (!current) return;
          setDefaultCode(link.code);
          setLinks([link]);
        }
        const result = await listInviteLinks(spaceId);
        if (current) setLinks(result.links);
      } catch (reason) {
        if (current) setError(friendlyError(reason));
      } finally {
        if (current) setPending(false);
      }
    })();
    return () => {
      current = false;
    };
  }, [spaceId, prepareDefault, channelId]);
  useEffect(() => {
    if (!copied) return;
    const timeout = setTimeout(() => setCopied(undefined), 2_000);
    return () => clearTimeout(timeout);
  }, [copied]);
  const defaultLink = links?.find((link) => link.code === defaultCode);
  const customChannel = publicChannels.find((channel) => channel.id === landing)?.id ?? publicChannels[0]?.id ?? null;
  const prepare = async () => {
    if (pending) return;
    setPending(true);
    setError(undefined);
    try {
      const link = await ensureDefaultInviteLink(spaceId, channelId);
      setDefaultCode(link.code);
      setCopied(undefined);
      setLinks((current) => [link, ...(current ?? []).filter((item) => item.code !== link.code)]);
    } catch (reason) {
      setError(friendlyError(reason));
    } finally {
      setPending(false);
    }
  };
  const regenerate = async (code: string) => {
    if (pending) return;
    setPending(true);
    setError(undefined);
    try {
      const link = await regenerateInviteLink(spaceId, code);
      setDefaultCode(link.code);
      setCopied(undefined);
      setNow(Date.now());
      setLinks((current) => [link, ...(current ?? []).filter((item) => item.code !== code)]);
    } catch (reason) {
      setError(friendlyError(reason));
    } finally {
      setPending(false);
    }
  };
  const deactivate = async (code: string) => {
    if (pending) return;
    setPending(true);
    setError(undefined);
    try {
      await revokeInviteLink(spaceId, code);
      setLinks((current) => current?.filter((item) => item.code !== code));
    } catch (reason) {
      if (reason instanceof SpacesApiError && reason.status === 404)
        setLinks((current) => current?.filter((item) => item.code !== code));
      else setError(friendlyError(reason));
    } finally {
      setPending(false);
    }
  };
  const copy = async (code: string) => {
    try {
      await navigator.clipboard.writeText(inviteUrl(code));
      setError(undefined);
      setCopied(code);
    } catch {
      setError("Couldn’t copy. Check clipboard permission and try again.");
    }
  };
  return (
    <section className="member-manager invite-links">
      {prepareDefault && (
        <>
          <div className="dialog-section-heading">
            <h3>Share an invite link</h3>
          </div>
          <p className="channel-name-guidance">
            Anyone with this link can join this space. New links allow {DEFAULT_INVITE_MAX_USES} joins for{" "}
            {DEFAULT_INVITE_EXPIRY.amount} days.
          </p>
          {publicChannels.length === 0 && (
            <p className="channel-name-guidance">People will join the space without opening a channel.</p>
          )}
          {defaultLink ? (
            <>
              <div className="invite-link-share">
                <input
                  aria-label="Invite link"
                  readOnly
                  value={inviteUrl(defaultLink.code)}
                  onFocus={(event) => event.target.select()}
                />
                <div className="invite-link-split">
                  <button
                    className="primary"
                    type="button"
                    disabled={pending}
                    onClick={() => void copy(defaultLink.code)}
                  >
                    <Copy size={16} aria-hidden="true" />
                    {copied === defaultLink.code ? "Copied" : "Copy"}
                  </button>
                  <InviteLinkActions
                    disabled={pending}
                    regenerate={() => setConfirmation({ action: "regenerate", code: defaultLink.code })}
                    settings={() => setSettingsOpen(true)}
                    deactivate={() => setConfirmation({ action: "deactivate", code: defaultLink.code })}
                  />
                </div>
              </div>
              <p className="channel-name-guidance" role="status">
                {inviteLinkSummary(defaultLink, now)}
              </p>
            </>
          ) : pending ? (
            <p className="channel-name-guidance" role="status">
              Preparing invite link…
            </p>
          ) : (
            <div className="invite-link-share">
              <p className="channel-name-guidance">
                {error ? "Couldn’t prepare the invite link." : "No active invite link."}
              </p>
              <button className="primary" type="button" onClick={() => void prepare()}>
                {error ? "Try again" : "Create another link"}
              </button>
            </div>
          )}
          {!defaultLink && !pending && !settingsOpen && (
            <button type="button" onClick={() => setSettingsOpen(true)}>
              Custom links
            </button>
          )}
        </>
      )}
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
      <details
        className="invite-link-settings"
        open={settingsOpen}
        hidden={prepareDefault && !settingsOpen}
        onToggle={(event) => setSettingsOpen(event.currentTarget.open)}
      >
        <summary>Custom links</summary>
        <div className="dialog-section-heading">
          <h3>Create a separate link</h3>
        </div>
        <p className="channel-name-guidance">
          Choose different limits or a landing channel. Existing links keep their settings.
        </p>
        <form
          className="invite-link-options"
          onSubmit={(event) => {
            event.preventDefault();
            if (pending) return;
            const maxAge = inviteExpirySeconds(expiryAmount, expiryUnit);
            const maxUses = inviteMaxUses(usesText);
            const invalid = maxAge.error ?? maxUses.error;
            if (invalid) return setError(invalid);
            setPending(true);
            setError(undefined);
            void createInviteLink(spaceId, { channelId: customChannel, maxAge: maxAge.value!, maxUses: maxUses.value! })
              .then((link) => {
                setLinks((current) => [link, ...(current ?? [])]);
              })
              .catch((reason) => setError(friendlyError(reason)))
              .finally(() => setPending(false));
          }}
        >
          <div className="invite-link-expiry" role="group" aria-labelledby={`${ids}-age-label`}>
            <span id={`${ids}-age-label`}>Expire after</span>
            <div>
              {expiryUnit !== "never" && (
                <input
                  aria-label="Expire after amount"
                  inputMode="numeric"
                  pattern="[0-9]*"
                  value={expiryAmount}
                  disabled={pending}
                  onChange={(event) => {
                    setExpiryAmount(event.target.value.replace(/\D/g, "").slice(0, 6));
                    setError(undefined);
                  }}
                />
              )}
              <select
                aria-label="Expire after unit"
                value={expiryUnit}
                disabled={pending}
                onChange={(event) => {
                  setExpiryUnit(event.target.value as InviteExpiryUnit);
                  setError(undefined);
                }}
              >
                {INVITE_EXPIRY_UNITS.map((option) => (
                  <option key={option.value} value={option.value}>
                    {option.label}
                  </option>
                ))}
              </select>
            </div>
          </div>
          <label htmlFor={`${ids}-uses`}>
            Max uses
            <input
              id={`${ids}-uses`}
              inputMode="numeric"
              pattern="[0-9]*"
              placeholder="No limit"
              title={`1 to ${MAX_INVITE_USES.toLocaleString("en-US")}, or empty for no limit`}
              value={usesText}
              disabled={pending}
              onChange={(event) => {
                setUsesText(event.target.value.replace(/\D/g, "").slice(0, 6));
                setError(undefined);
              }}
            />
          </label>
          <label htmlFor={`${ids}-channel`}>
            Opens in
            <select
              id={`${ids}-channel`}
              value={customChannel ?? ""}
              disabled={pending || publicChannels.length === 0}
              onChange={(event) => setLanding(event.target.value || null)}
            >
              {publicChannels.length === 0 && <option value="">No public channels</option>}
              {publicChannels.map((channel) => (
                <option key={channel.id} value={channel.id}>
                  #{channel.name}
                </option>
              ))}
            </select>
          </label>
          <button type="submit" disabled={pending}>
            {pending ? "Creating…" : "Create link"}
          </button>
        </form>
        {!links && !error && (
          <p className="channel-name-guidance" role="status">
            Loading invite links…
          </p>
        )}
        {!!links?.length && (
          <ul>
            {links.map((link) => (
              <li key={link.code}>
                <span className="invite-link-row">
                  <strong>{inviteUrl(link.code).replace(/^https?:\/\//, "")}</strong>
                  <small>{inviteLinkSummary(link, now)}</small>
                </span>
                <span className="invite-link-actions">
                  <button type="button" className="invite-link-copy" onClick={() => void copy(link.code)}>
                    <Copy size={14} aria-hidden="true" />
                    {copied === link.code ? "Copied" : "Copy"}
                  </button>
                  <button
                    type="button"
                    disabled={pending}
                    onClick={() => setConfirmation({ action: "deactivate", code: link.code })}
                  >
                    <Ban size={14} aria-hidden="true" />
                    Deactivate
                  </button>
                </span>
              </li>
            ))}
          </ul>
        )}
      </details>
      {copied && (
        <p className="sr-only" role="status">
          Invite link copied.
        </p>
      )}
      {confirmation && (
        <Dialog
          title={confirmation.action === "regenerate" ? "Regenerate invite link?" : "Deactivate invite link?"}
          dismissOnBackdrop
          onClose={() => setConfirmation(undefined)}
        >
          <div className="delete-confirmation">
            <p>This invite link will stop working.</p>
            {confirmation.action === "regenerate" && <p>The replacement allows 100 joins for 30 days.</p>}
            <p className="channel-name-guidance">Current link: {inviteUrl(confirmation.code)}</p>
            <div className="space-dialog-actions">
              <button type="button" className="secondary" data-initial-focus onClick={() => setConfirmation(undefined)}>
                Cancel
              </button>
              <button
                type="button"
                className="danger"
                disabled={pending}
                onClick={(event) => {
                  if (event.detail > 1) return;
                  const { action, code } = confirmation;
                  setConfirmation(undefined);
                  void (action === "regenerate" ? regenerate(code) : deactivate(code));
                }}
              >
                {confirmation.action === "regenerate" ? "Regenerate link" : "Deactivate link"}
              </button>
            </div>
          </div>
        </Dialog>
      )}
    </section>
  );
}

/**
 * One readable link per space that never expires. A name the space used stays
 * reserved for it, so a shared link can't later lead to someone else's space.
 */
export function VanityLinkSettings({ spaceId }: { spaceId: string }) {
  const [current, setCurrent] = useState<string | null>();
  const [name, setName] = useState("");
  const [pending, setPending] = useState(true);
  const [error, setError] = useState<string>();
  const [copied, setCopied] = useState(false);
  const [confirming, setConfirming] = useState<"change" | "off">();
  const id = useId();
  useEffect(() => {
    let live = true;
    getVanityLink(spaceId)
      .then(({ code }) => {
        if (!live) return;
        setCurrent(code);
        setName(code ?? "");
      })
      .catch((reason) => live && setError(friendlyError(reason)))
      .finally(() => live && setPending(false));
    return () => {
      live = false;
    };
  }, [spaceId]);
  useEffect(() => {
    if (!copied) return;
    const timeout = setTimeout(() => setCopied(false), 2_000);
    return () => clearTimeout(timeout);
  }, [copied]);
  const run = async (action: () => Promise<string | null>) => {
    setPending(true);
    setError(undefined);
    try {
      const code = await action();
      setCurrent(code);
      setName(code ?? "");
    } catch (reason) {
      setError(friendlyError(reason));
    } finally {
      setPending(false);
    }
  };
  const save = () => run(async () => (await setVanityLink(spaceId, name)).code);
  const turnOff = () =>
    run(async () => {
      await removeVanityLink(spaceId);
      return null;
    });
  const changed = name !== (current ?? "");
  return (
    <section className="member-manager vanity-link">
      <div className="dialog-section-heading">
        <h3>Vanity link</h3>
      </div>
      <p className="channel-name-guidance">
        A short link that never expires. Names you use stay reserved for this space, so no other space can take them.
      </p>
      <form
        className="vanity-link-form"
        onSubmit={(event) => {
          event.preventDefault();
          if (pending || !changed) return;
          const invalid = vanityNameError(name);
          if (invalid) return setError(invalid);
          if (current) setConfirming("change");
          else void save();
        }}
      >
        <label htmlFor={id} className="vanity-link-field">
          <span aria-hidden="true">{window.location.host}/invite/</span>
          <input
            id={id}
            aria-label="Vanity link name"
            value={name}
            placeholder="your-space"
            maxLength={32}
            autoComplete="off"
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            disabled={pending && current === undefined}
            onChange={(event) => {
              setName(event.target.value.toLowerCase().replace(/[^a-z0-9-]/g, ""));
              setError(undefined);
            }}
          />
        </label>
        <button type="submit" className="secondary" disabled={pending || !changed || !name}>
          {current ? "Change" : "Save"}
        </button>
        {current && !changed && (
          <>
            <button
              type="button"
              className="secondary"
              onClick={() =>
                void navigator.clipboard.writeText(inviteUrl(current)).then(
                  () => setCopied(true),
                  () => setError("Couldn’t copy. Check clipboard permission and try again."),
                )
              }
            >
              <Copy size={14} aria-hidden="true" />
              {copied ? "Copied" : "Copy"}
            </button>
            <button type="button" className="secondary" disabled={pending} onClick={() => setConfirming("off")}>
              Turn off
            </button>
          </>
        )}
      </form>
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
      {copied && (
        <p className="sr-only" role="status">
          Vanity link copied.
        </p>
      )}
      {confirming && current && (
        <Dialog
          title={confirming === "off" ? "Turn off vanity link?" : "Change vanity link?"}
          dismissOnBackdrop
          onClose={() => setConfirming(undefined)}
        >
          <div className="delete-confirmation">
            <p>{inviteUrl(current)} will stop working. The name stays reserved for this space.</p>
            <div className="space-dialog-actions">
              <button type="button" className="secondary" data-initial-focus onClick={() => setConfirming(undefined)}>
                Cancel
              </button>
              <button
                type="button"
                className="danger"
                disabled={pending}
                onClick={() => {
                  const action = confirming;
                  setConfirming(undefined);
                  void (action === "off" ? turnOff() : save());
                }}
              >
                {confirming === "off" ? "Turn off" : "Change link"}
              </button>
            </div>
          </div>
        </Dialog>
      )}
    </section>
  );
}

/**
 * "Have an invite link?" beneath Create a space, like Discord's Join a Server.
 * It joins in place: loading the invite page would unmount the room and end a
 * call in progress.
 */
export function JoinInviteLinkForm({
  disabled = false,
  onJoined,
}: {
  disabled?: boolean;
  onJoined: (space: Space, channelId: string | null) => void;
}) {
  const [value, setValue] = useState("");
  const [error, setError] = useState<string>();
  const [pending, setPending] = useState(false);
  const id = useId();
  const join = async () => {
    if (pending) return;
    const code = inviteCode(value);
    if (!code) return setError("Enter an invite link like https://caper.chat/invite/AbCdE12345.");
    // The last error stays until this answer replaces it, so nothing jumps.
    setPending(true);
    try {
      const joined = await joinInvite(code);
      onJoined(joined.space, joined.channelId);
    } catch (reason) {
      setError(
        reason instanceof SpacesApiError && reason.status === 404
          ? "This invite link is invalid or has expired."
          : friendlyError(reason),
      );
      setPending(false);
    }
  };
  return (
    <form
      className="join-invite-link"
      onSubmit={(event) => {
        event.preventDefault();
        void join();
      }}
    >
      <p className="invite-link-example" id={`${id}-example`}>
        Paste an invite link below.
      </p>
      <div className="member-add">
        <label className="sr-only" htmlFor={id}>
          Invite link
        </label>
        <div className="invite-link-input">
          <input
            id={id}
            aria-describedby={`${id}-example`}
            value={value}
            autoComplete="off"
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            disabled={disabled || pending}
            onChange={(event) => {
              setValue(event.target.value);
              setError(undefined);
            }}
          />
          {!value && (
            <span className="invite-link-placeholder" aria-hidden="true">
              <span>it looks like</span>
              <ArrowRight size={14} />
              <span>caper.chat/invite/AbCdE12345</span>
            </span>
          )}
        </div>
        <button type="submit" disabled={disabled || pending || !inviteCode(value)}>
          <PendingLabel pending={pending} label="Join" pendingLabel="Joining…" />
        </button>
      </div>
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}
