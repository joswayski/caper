import { Moon } from "lucide-react";
import type { PresenceStatus } from "../gateway/client";
import "./presence-dot.css";

const names: Record<PresenceStatus, string> = {
  online: "Online",
  idle: "Idle",
  dnd: "Do Not Disturb",
  offline: "Offline",
};

export default function PresenceDot({ status, live = true }: { status?: PresenceStatus; live?: boolean }) {
  const label = status ? `${names[status]}${live ? "" : " (last known; reconnecting)"}` : "Status unavailable";
  return (
    <span className="presence-dot" data-status={status ?? "unknown"} role="img" aria-label={label} title={label}>
      {/* Do Not Disturb wears the same moon as your own avatar in the account bar. */}
      {status === "dnd" && <Moon aria-hidden="true" />}
    </span>
  );
}
