import { useRef, useState } from "react";
import { BadgeCheck } from "lucide-react";
import SpaceIcon from "../components/SpaceIcon";
import { Dialog } from "./Dialog";
import { dismissOfficialSpace, joinOfficialSpace, type OfficialSpace, type Space } from "./client";
import { friendlyError } from "./errors";

/** Marks the official Caper space. The server sets `official`; no owner can claim it. */
export function OfficialBadge({ compact = false }: { compact?: boolean }) {
  return compact ? (
    <span className="official-badge-icon" title="Official Caper space">
      <BadgeCheck aria-label="Official" />
    </span>
  ) : (
    <span className="official-badge" title="Official Caper space">
      <BadgeCheck aria-hidden="true" />
      Official
    </span>
  );
}

/**
 * The one-time offer to join the official Caper space, after onboarding or on
 * the next visit for older accounts. Join or Not now answers it on every device.
 */
export function OfficialSpaceOffer({
  offer,
  inline = false,
  onClose,
  onJoined,
}: {
  offer: OfficialSpace & { space: Space };
  /** Render quietly inside the first-space screen instead of popping a blocking dialog over it. */
  inline?: boolean;
  onClose: () => void;
  onJoined: (space: Space, channelId: string | null) => void;
}) {
  const [pending, setPending] = useState<"join" | "dismiss">();
  const [error, setError] = useState<string>();
  const submitting = useRef(false);
  const respond = async (join: boolean) => {
    if (submitting.current) return;
    submitting.current = true;
    setPending(join ? "join" : "dismiss");
    setError(undefined);
    try {
      if (join) {
        const result = await joinOfficialSpace();
        onJoined(result.space, result.channelId);
      } else {
        await dismissOfficialSpace();
        onClose();
      }
    } catch (reason) {
      setError(friendlyError(reason));
    } finally {
      submitting.current = false;
      setPending(undefined);
    }
  };
  const members = offer.memberCount ?? 0;
  const content = (
    <div className={inline ? "official-offer official-offer-inline" : "invitation-consent official-offer"}>
      <div className={inline ? "official-offer-inline-header" : undefined}>
        <span className="official-offer-icon" aria-hidden="true">
          <SpaceIcon space={offer.space} />
        </span>
        <div>
          <h3>
            Join the official {offer.space.name} space? <OfficialBadge />
          </h3>
          {inline && members > 0 && (
            <p className="official-offer-members">
              {members} {members === 1 ? "member" : "members"}
            </p>
          )}
        </div>
      </div>
      <p>
        Give feedback, ask for help and see what’s new. The Caper team is there, so if anything trips you up while
        you’re getting set up, just ask.
      </p>
      {!inline && (
        <p>
          Anywhere in Caper, mention <strong>@caper</strong> (or @feedback) in a message to send it to the team.
        </p>
      )}
      {!inline && members > 0 && (
        <p className="official-offer-members">
          {members} {members === 1 ? "member" : "members"}
        </p>
      )}
      {error && (
        <p className="space-form-error" role="alert">
          {error}
        </p>
      )}
      <div className="space-dialog-actions">
        <button className="secondary" type="button" disabled={!!pending} onClick={() => void respond(false)}>
          {pending === "dismiss" ? "Saving…" : "Not now"}
        </button>
        <button
          className={inline ? "secondary official-offer-inline-join" : "primary"}
          type="button"
          data-initial-focus={inline ? undefined : ""}
          disabled={!!pending}
          onClick={() => void respond(true)}
        >
          {pending === "join" ? "Joining…" : "Join space"}
        </button>
      </div>
    </div>
  );
  if (inline) return content;
  return (
    <Dialog
      title="Welcome to Caper"
      onClose={() => {
        // Closing without answering asks again next time, so only the buttons answer.
        if (!submitting.current) onClose();
      }}
    >
      {content}
    </Dialog>
  );
}
