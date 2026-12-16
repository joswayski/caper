import {
  autoUpdate,
  flip,
  FloatingFocusManager,
  FloatingPortal,
  offset,
  shift,
  useDismiss,
  useFloating,
  useInteractions,
  useRole,
} from "@floating-ui/react";
import { Copy, Download, ExternalLink, Link } from "lucide-react";
import { useCallback, useEffect, useState, type MouseEvent as ReactMouseEvent } from "react";

export interface MediaMenuTarget {
  kind: "image" | "video";
  url: string;
  name?: string;
}

interface OpenMenu extends MediaMenuTarget {
  x: number;
  y: number;
}

/** Keeps at most one media context menu open across the page. */
const closeListeners = new Set<() => void>();
function dismissOtherMediaMenus(keep?: () => void) {
  for (const listener of closeListeners) {
    if (listener !== keep) listener();
  }
}

function filenameFromUrl(url: string, fallback: string) {
  try {
    const parsed = new URL(url, window.location.href);
    const segment = decodeURIComponent(parsed.pathname.split("/").pop() ?? "").trim();
    if (segment) return segment;
  } catch {
    // Fall back to default name.
  }
  return fallback;
}

/**
 * Copies an image URL to the clipboard as PNG. Supplies a promise directly to
 * `ClipboardItem` so Safari preserves user-gesture clipboard permission while
 * the image downloads.
 */
export async function copyImageToClipboard(url: string) {
  const png = (async () => {
    const response = await fetch(url);
    if (!response.ok) throw new Error("Image download failed");
    const bitmap = await createImageBitmap(await response.blob());
    try {
      const canvas = document.createElement("canvas");
      canvas.width = bitmap.width;
      canvas.height = bitmap.height;
      const context = canvas.getContext("2d");
      if (!context) throw new Error("Image conversion unavailable");
      context.drawImage(bitmap, 0, 0);
      return await new Promise<Blob>((resolve, reject) => {
        canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error("Image conversion failed"))), "image/png");
      });
    } finally {
      bitmap.close();
    }
  })();
  // A permission failure can reject write before the image finishes loading.
  void png.catch(() => {});
  await navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
}

export async function copyMediaLink(url: string) {
  await navigator.clipboard.writeText(url);
}

/**
 * Downloads media directly to the user's device via a same-origin blob URL so
 * cross-origin CDN URLs save rather than opening a new tab. Falls back to
 * opening the URL in a new tab if CORS blocks direct fetch.
 */
export async function downloadMedia(url: string, name?: string): Promise<"saved" | "opened"> {
  const filename = name?.trim() || filenameFromUrl(url, "media");
  try {
    const response = await fetch(url);
    if (!response.ok) throw new Error("Media download failed");
    const blob = await response.blob();
    const objectUrl = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = objectUrl;
    link.download = filename;
    link.rel = "noopener noreferrer";
    link.style.display = "none";
    document.body.append(link);
    link.click();
    link.remove();
    window.setTimeout(() => URL.revokeObjectURL(objectUrl), 10_000);
    return "saved";
  } catch {
    window.open(url, "_blank", "noopener,noreferrer");
    return "opened";
  }
}

export function MediaContextMenu({
  menu,
  onClose,
  onStatus,
}: {
  menu: OpenMenu;
  onClose: () => void;
  onStatus?: (message: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const { refs, floatingStyles, context } = useFloating({
    open: true,
    onOpenChange: (open) => {
      if (!open) onClose();
    },
    placement: "bottom-start",
    middleware: [offset(4), flip({ padding: 8 }), shift({ padding: 8 })],
    whileElementsMounted: autoUpdate,
  });

  useEffect(() => {
    refs.setPositionReference({
      getBoundingClientRect: () => ({
        x: menu.x,
        y: menu.y,
        top: menu.y,
        left: menu.x,
        right: menu.x,
        bottom: menu.y,
        width: 0,
        height: 0,
      }),
    });
  }, [refs, menu.x, menu.y]);

  const dismiss = useDismiss(context, { outsidePressEvent: "pointerdown" });
  const role = useRole(context, { role: "menu" });
  const { getFloatingProps } = useInteractions([dismiss, role]);

  const runCopyImage = () => {
    if (busy) return;
    setBusy(true);
    onClose();
    onStatus?.("Copying image…");
    void copyImageToClipboard(menu.url).then(
      () => onStatus?.("Image copied"),
      () => onStatus?.("Couldn’t copy image. Try downloading it instead."),
    );
  };

  const runDownload = () => {
    if (busy) return;
    setBusy(true);
    onClose();
    void downloadMedia(menu.url, menu.name).then((result) => {
      if (result === "saved") onStatus?.("Download started");
    });
  };

  const runCopyLink = () => {
    if (busy) return;
    setBusy(true);
    onClose();
    void copyMediaLink(menu.url).then(
      () => onStatus?.(menu.kind === "image" ? "Image link copied" : "Media link copied"),
      () => onStatus?.("Couldn’t copy link. Check clipboard permissions."),
    );
  };

  const isImage = menu.kind === "image";

  return (
    <FloatingPortal>
      <FloatingFocusManager context={context} modal={false} returnFocus={false}>
        <div
          ref={refs.setFloating}
          className="chat-media-context-menu"
          style={floatingStyles}
          aria-label={isImage ? "Image actions" : "Video actions"}
          {...getFloatingProps({
            onContextMenu: (event) => {
              event.preventDefault();
              event.stopPropagation();
            },
            onKeyDown: (event) => {
              if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                onClose();
              }
            },
          })}
        >
          {isImage && (
            <button type="button" role="menuitem" onClick={runCopyImage}>
              <Copy size={16} aria-hidden="true" />
              Copy image
            </button>
          )}
          <button type="button" role="menuitem" onClick={runDownload}>
            <Download size={16} aria-hidden="true" />
            Download
          </button>
          <button type="button" role="menuitem" onClick={runCopyLink}>
            <Link size={16} aria-hidden="true" />
            {isImage ? "Copy image link" : "Copy media link"}
          </button>
          <a role="menuitem" href={menu.url} target="_blank" rel="noopener noreferrer" onClick={() => onClose()}>
            <ExternalLink size={16} aria-hidden="true" />
            Open in browser
          </a>
        </div>
      </FloatingFocusManager>
    </FloatingPortal>
  );
}

export function useMediaContextMenu(onExternalStatus?: (message: string) => void) {
  const [menu, setMenu] = useState<OpenMenu>();
  const [status, setStatus] = useState("");
  const close = useCallback(() => setMenu(undefined), []);

  useEffect(() => {
    closeListeners.add(close);
    return () => {
      closeListeners.delete(close);
    };
  }, [close]);

  useEffect(() => {
    if (!status) return;
    const timer = window.setTimeout(() => setStatus(""), 3500);
    return () => clearTimeout(timer);
  }, [status]);

  const reportStatus = useCallback(
    (message: string) => {
      if (onExternalStatus) onExternalStatus(message);
      else setStatus(message);
    },
    [onExternalStatus],
  );

  const open = useCallback(
    (event: ReactMouseEvent, target: MediaMenuTarget | undefined) => {
      if (!target?.url) return;
      event.preventDefault();
      event.stopPropagation();
      dismissOtherMediaMenus(close);
      setMenu({ ...target, x: event.clientX, y: event.clientY });
    },
    [close],
  );

  const node = (
    <>
      {menu && <MediaContextMenu menu={menu} onClose={close} onStatus={reportStatus} />}
      {!onExternalStatus && status && (
        <FloatingPortal>
          <div className="chat-media-context-status" role="status">
            {status}
          </div>
        </FloatingPortal>
      )}
    </>
  );

  return { open, close, node, isOpen: Boolean(menu) };
}
