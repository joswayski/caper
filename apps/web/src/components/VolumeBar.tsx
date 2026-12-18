import { useRef, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";

const MAX = 200;
const DEFAULT = 100;

/** Rounds a raw volume to steps of 5, snapping to 100% within ±6 while dragging. */
export function volumeAt(fraction: number) {
  const raw = Math.max(0, Math.min(1, fraction)) * MAX;
  return Math.abs(raw - DEFAULT) < 6 ? DEFAULT : Math.round(raw / 5) * 5;
}

/**
 * Caper's volume control (0–200%): the whole bar is the control, with its label and
 * percentage inside. The prismatic voice palette spans the bar and the fill reveals it
 * up to the value, so turning it up shows more of the spectrum. Drag or press anywhere,
 * use the arrow keys, or double-click to reset to 100%.
 */
export default function VolumeBar({
  label,
  name = label,
  value,
  disabled,
  onChange,
}: {
  /** Shown inside the bar, such as "Input" or "Volume". */
  label: string;
  /** Accessible name, such as "Input volume" or "Judy volume". */
  name?: string;
  value: number;
  disabled?: boolean;
  onChange(value: number): void;
}) {
  const bar = useRef<HTMLDivElement>(null);
  const dragging = useRef(false);
  const shown = Math.max(0, Math.min(MAX, Math.round(value)));
  const setFrom = (event: PointerEvent) => {
    const rect = bar.current!.getBoundingClientRect();
    const next = volumeAt((event.clientX - rect.left) / rect.width);
    if (next !== shown) onChange(next);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    const next = (
      {
        ArrowRight: shown + 5,
        ArrowUp: shown + 5,
        ArrowLeft: shown - 5,
        ArrowDown: shown - 5,
        Home: 0,
        End: MAX,
      } as Record<string, number>
    )[event.key];
    if (next === undefined || disabled) return;
    event.preventDefault();
    onChange(Math.max(0, Math.min(MAX, next)));
  };
  return (
    <div
      ref={bar}
      className="volume-bar"
      role="slider"
      tabIndex={disabled ? -1 : 0}
      aria-label={name}
      aria-valuemin={0}
      aria-valuemax={MAX}
      aria-valuenow={shown}
      aria-valuetext={`${shown}%`}
      aria-disabled={disabled || undefined}
      data-disabled={disabled ? "" : undefined}
      style={{ "--volume": shown / MAX } as CSSProperties}
      onPointerDown={(event) => {
        if (disabled || event.button !== 0) return;
        event.preventDefault();
        bar.current!.focus();
        bar.current!.setPointerCapture(event.pointerId);
        dragging.current = true;
        bar.current!.dataset.dragging = "";
        setFrom(event);
      }}
      onPointerMove={(event) => {
        if (dragging.current) setFrom(event);
      }}
      onPointerUp={() => {
        dragging.current = false;
        delete bar.current?.dataset.dragging;
      }}
      onLostPointerCapture={() => {
        dragging.current = false;
        delete bar.current?.dataset.dragging;
      }}
      onDoubleClick={() => {
        if (!disabled) onChange(DEFAULT);
      }}
      onKeyDown={onKeyDown}
    >
      <span className="volume-bar-fill" aria-hidden="true" />
      <span className="volume-bar-mark" aria-hidden="true" />
      <span className="volume-bar-label" aria-hidden="true">
        {label}
      </span>
      <span className="volume-bar-value" aria-hidden="true">
        {shown}%
      </span>
    </div>
  );
}
