import { useId, useLayoutEffect, useRef, type ReactNode } from "react";
import { X } from "lucide-react";
import { useBackdropDismiss } from "../components/dialogBackdrop";
import { dialogKeyDown } from "../components/dialogKeyboard";
import "./spaces.css";

export function Dialog({
  title,
  titleIcon,
  description,
  onClose,
  children,
  width = "standard",
  dismissOnBackdrop = false,
  closeDisabled = false,
}: {
  title: string;
  titleIcon?: ReactNode;
  description?: ReactNode;
  onClose: () => void;
  children: ReactNode;
  width?: "standard" | "wide";
  dismissOnBackdrop?: boolean;
  closeDisabled?: boolean;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const backdrop = useBackdropDismiss(onClose, dismissOnBackdrop);
  useLayoutEffect(() => {
    const dialog = ref.current!;
    const opener = document.activeElement as HTMLElement | null;
    dialog.showModal();
    dialog.querySelector<HTMLElement>("[data-initial-focus]")?.focus();
    return () => {
      dialog.close();
      if (opener?.isConnected) opener.focus();
    };
  }, []);
  return (
    <dialog
      ref={ref}
      className={`space-dialog ${width === "wide" ? "space-dialog-wide" : ""}`}
      aria-labelledby={titleId}
      onKeyDownCapture={(event) => {
        // Floating pickers stop bubbling Escape but not the native dialog's
        // default cancel. Prevent that before the picker dismisses itself.
        if (
          event.key === "Escape" &&
          event.target instanceof Element &&
          event.target.closest("[data-floating-ui-focusable]")
        )
          event.preventDefault();
      }}
      onKeyDown={dialogKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        event.stopPropagation();
        if (!closeDisabled) onClose();
      }}
      {...backdrop}
    >
      <header>
        <div>
          <h2 id={titleId}>
            {titleIcon}
            {title}
          </h2>
          {description && <p>{description}</p>}
        </div>
        <button type="button" aria-label={`Close ${title}`} title="Close" onClick={onClose} disabled={closeDisabled}>
          <X aria-hidden="true" />
        </button>
      </header>
      {children}
    </dialog>
  );
}

/**
 * A button's label that keeps the width of the wider of its idle and pending
 * words, so "Create space" turning into "Creating…" doesn't move the buttons
 * beside it.
 */
export function PendingLabel({
  pending,
  label,
  pendingLabel,
}: {
  pending: boolean;
  label: string;
  pendingLabel: string;
}) {
  return (
    <span className="pending-label">
      <span aria-hidden="true">{pending ? label : pendingLabel}</span>
      <span>{pending ? pendingLabel : label}</span>
    </span>
  );
}
