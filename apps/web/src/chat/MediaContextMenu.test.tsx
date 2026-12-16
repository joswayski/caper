// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, test, vi } from "vitest";
import { MessageAttachments } from "./Attachments.tsx";
import { MessageEmbeds } from "./Embeds.tsx";
import MessageGif from "./MessageGif.tsx";
import MediaViewer from "./MediaViewer.tsx";
import type { ChatAttachment } from "./types.ts";

afterEach(() => {
  vi.restoreAllMocks();
});

test("right-clicking images, videos, GIFs, embeds, and viewer media opens direct copy and download actions", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);

  const writtenText: string[] = [];
  const originalClipboard = navigator.clipboard;
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: {
      writeText: vi.fn(async (text: string) => {
        writtenText.push(text);
      }),
      write: vi.fn(async () => {}),
    },
  });

  const clickedDownloads: Array<{ href: string; download: string }> = [];
  const originalClick = HTMLAnchorElement.prototype.click;
  vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
    if (this.download) clickedDownloads.push({ href: this.href, download: this.download });
    else originalClick.call(this);
  });
  vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:caper-test-download");
  vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
  vi.spyOn(globalThis, "fetch").mockResolvedValue(new Response(new Blob(["media-bytes"]), { status: 200 }));

  const image: ChatAttachment = {
    id: "img-1",
    kind: "image",
    contentType: "image/png",
    name: "photo.png",
    size: 1200,
    width: 800,
    height: 600,
    url: "https://cdn.example/photo.png",
    previewUrl: "https://cdn.example/photo-preview.webp",
  };
  const video: ChatAttachment = {
    id: "vid-1",
    kind: "video",
    contentType: "video/mp4",
    name: "clip.mp4",
    size: 8400,
    width: 640,
    height: 360,
    url: "https://cdn.example/clip.mp4",
    previewUrl: "https://cdn.example/clip-poster.webp",
  };

  try {
    // 1. Image attachment right-click: Copy image, Download, Copy image link, Open in browser.
    await act(async () => root.render(<MessageAttachments attachments={[image, video]} />));
    const imageLink = container.querySelector<HTMLElement>("a.chat-media")!;
    await act(async () => {
      imageLink.dispatchEvent(
        new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 50 }),
      );
    });
    const imageMenu = document.querySelector(".chat-media-context-menu")!;
    expect(imageMenu).not.toBeNull();
    const imageItems = [...imageMenu.querySelectorAll('[role="menuitem"]')].map((node) => node.textContent?.trim());
    expect(imageItems).toEqual(["Copy image", "Download", "Copy image link", "Open in browser"]);

    await act(async () => {
      const downloadButton = [...imageMenu.querySelectorAll("button")].find((b) =>
        b.textContent?.includes("Download"),
      )!;
      downloadButton.click();
    });
    expect(clickedDownloads).toEqual([{ href: "blob:caper-test-download", download: "photo.png" }]);

    // 2. Video attachment right-click: Download, Copy media link, Open in browser (no Copy image).
    const videoBox = container.querySelector<HTMLElement>(".chat-video")!;
    await act(async () => {
      videoBox.dispatchEvent(
        new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 60, clientY: 70 }),
      );
    });
    const videoMenu = document.querySelector(".chat-media-context-menu")!;
    expect(videoMenu).not.toBeNull();
    const videoItems = [...videoMenu.querySelectorAll('[role="menuitem"]')].map((node) => node.textContent?.trim());
    expect(videoItems).toEqual(["Download", "Copy media link", "Open in browser"]);

    await act(async () => {
      const copyLinkButton = [...videoMenu.querySelectorAll("button")].find((b) =>
        b.textContent?.includes("Copy media link"),
      )!;
      copyLinkButton.click();
    });
    expect(writtenText).toContain("https://cdn.example/clip.mp4");

    // 3. Sent GIF right-click.
    await act(async () =>
      root.render(
        <MessageGif
          content={{
            gif: {
              provider: "klipy",
              kind: "gif",
              slug: "wave",
              title: "Wave",
              width: 300,
              height: 200,
              gif: "https://static.klipy.com/wave.gif",
              mp4: "https://static.klipy.com/wave.mp4",
            },
          }}
        />,
      ),
    );
    await act(async () => {
      container
        .querySelector<HTMLElement>(".chat-message-gif")!
        .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 20, clientY: 20 }));
    });
    expect(document.querySelector(".chat-media-context-menu")).not.toBeNull();

    // 4. Embed image right-click.
    await act(async () =>
      root.render(
        <MessageEmbeds
          embeds={[
            {
              version: 1,
              url: "https://example.com/post",
              site: { name: "Example", domain: "example.com" },
              blocks: [
                { type: "title", text: "Post" },
                { type: "images", items: [{ url: "https://cdn.example/embed.jpg", width: 800, height: 600 }] },
              ],
            },
          ]}
        />,
      ),
    );
    await act(async () => {
      container
        .querySelector<HTMLElement>(".chat-embed-media")!
        .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 30, clientY: 30 }));
    });
    const embedItems = [...document.querySelectorAll('.chat-media-context-menu [role="menuitem"]')].map((n) =>
      n.textContent?.trim(),
    );
    expect(embedItems).toEqual(["Copy image", "Download", "Copy image link", "Open in browser"]);

    // 5. Viewer media right-click.
    await act(async () =>
      root.render(<MediaViewer attachments={[image]} attachmentId={image.id} anchor={container} onClose={() => {}} />),
    );
    const viewerImage = document.querySelector<HTMLElement>(".chat-viewer-image")!;
    await act(async () => {
      viewerImage.dispatchEvent(
        new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 90, clientY: 90 }),
      );
    });
    expect(document.querySelector(".chat-media-context-menu")).not.toBeNull();
  } finally {
    await act(async () => root.unmount());
    container.remove();
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: originalClipboard });
  }
});
