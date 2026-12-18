import { useEffect, useState } from "react";
import SpaceIcon from "../components/SpaceIcon";
import { inviteFromSearch, previewInvite, type InvitePreview } from "./client";

/**
 * Compact space context shown on `/login?invite=...` and `/profile?invite=...`
 * so someone arriving from an invite link sees the space they are joining.
 */
export default function InviteContext({ action }: { action: string }) {
  const [preview, setPreview] = useState<InvitePreview>();

  useEffect(() => {
    const code = inviteFromSearch(window.location.search);
    if (!code) return;
    let active = true;
    void previewInvite(code)
      .then((result) => {
        if (active) setPreview(result);
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, []);

  if (!preview) return null;

  return (
    <div className="mt-6 flex items-center gap-3 rounded-control border border-border bg-surface px-3.5 py-2.5 text-[.9rem]">
      <span
        className="relative grid size-9 shrink-0 place-items-center overflow-hidden rounded-[var(--radius-avatar)] border border-border bg-surface-raised text-[.85rem] font-bold text-content-muted"
        aria-hidden="true"
      >
        <SpaceIcon space={preview.space} />
      </span>
      <p className="m-0 min-w-0 leading-[1.4] text-content-muted">
        {action} <strong className="wrap-anywhere text-content">{preview.space.name}</strong>
        {preview.channel && (
          <>
            {" "}
            in <strong className="text-content">#{preview.channel.name}</strong>
          </>
        )}
      </p>
    </div>
  );
}
