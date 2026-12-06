// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import MentionCard, { DirectPeerHeaderMenu, type MentionCardTarget } from "./MentionCard.tsx";
import { hostProfileEditor } from "../account/profile-editor.ts";

function mousePointer(
  type: "pointerenter" | "pointerleave" | "pointerover" | "pointerout" | "pointerdown",
  relatedTarget?: EventTarget | null,
) {
  return new PointerEvent(type, {
    bubbles: type !== "pointerenter" && type !== "pointerleave",
    pointerType: "mouse",
    relatedTarget: relatedTarget ?? null,
  });
}

const selfPerson: MentionCardTarget["person"] = {
  id: "user-1",
  username: "joswayski",
  displayName: "Grok",
  self: true,
};

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
  document.body.replaceChildren();
});

test("hover-opened MentionCard dismisses after pointer leaves anchor and card, but stays open while hovered or after interaction", async () => {
  const anchor = document.createElement("button");
  document.body.append(anchor);
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const onClose = vi.fn();

  await act(async () => {
    root.render(
      <MentionCard
        target={{ person: selfPerson, anchor, drawer: false, focusOnOpen: false, hoverOpened: true }}
        onClose={onClose}
      />,
    );
  });

  const card = document.querySelector<HTMLElement>(".chat-mention-card");
  expect(card).not.toBeNull();

  // Leaving the anchor into empty space closes the hover preview after the grace delay.
  await act(async () => {
    anchor.dispatchEvent(mousePointer("pointerleave"));
    vi.advanceTimersByTime(250);
  });
  expect(onClose).toHaveBeenCalledTimes(1);

  // Moving from anchor into the card keeps it open; leaving the card closes it.
  onClose.mockClear();
  await act(async () => {
    anchor.dispatchEvent(mousePointer("pointerenter"));
    anchor.dispatchEvent(mousePointer("pointerleave", card));
    card!.dispatchEvent(mousePointer("pointerover", anchor));
    vi.advanceTimersByTime(300);
  });
  expect(onClose).not.toHaveBeenCalled();

  await act(async () => {
    card!.dispatchEvent(mousePointer("pointerout", document.body));
    vi.advanceTimersByTime(250);
  });
  expect(onClose).toHaveBeenCalledTimes(1);

  // Clicking inside the card promotes it from hover preview so leaving no longer closes it.
  onClose.mockClear();
  await act(async () => {
    card!.dispatchEvent(mousePointer("pointerover", document.body));
    card!.dispatchEvent(mousePointer("pointerdown"));
    card!.dispatchEvent(mousePointer("pointerout", document.body));
    vi.advanceTimersByTime(300);
  });
  expect(onClose).not.toHaveBeenCalled();

  await act(async () => root.unmount());
});

test("self MentionCard places compact Edit profile button alongside You and opens the editor", async () => {
  const openEditor = vi.fn();
  const unregister = hostProfileEditor(openEditor);
  const anchor = document.createElement("button");
  document.body.append(anchor);
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const onClose = vi.fn();

  try {
    await act(async () => {
      root.render(<MentionCard target={{ person: selfPerson, anchor, drawer: false }} onClose={onClose} />);
    });

    const row = document.querySelector<HTMLElement>(".chat-mention-card-self-row");
    expect(row).not.toBeNull();
    expect(row?.querySelector(".chat-mention-card-self")?.textContent).toBe("You");
    const edit = row?.querySelector<HTMLButtonElement>(".chat-mention-card-edit");
    expect(edit?.textContent).toBe("Edit profile");
    expect(edit?.classList.contains("chat-mention-card-message")).toBe(false);

    await act(async () => {
      edit?.click();
    });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(openEditor).toHaveBeenCalledTimes(1);
  } finally {
    unregister();
    await act(async () => root.unmount());
  }
});

test("MentionCard without onMessage hides Open conversation and quick composer while keeping profile menu actions", async () => {
  const peer: MentionCardTarget["person"] = {
    id: "user-2",
    username: "itsinhaleyo",
    displayName: "Peer Name",
    self: false,
  };
  const anchor = document.createElement("button");
  document.body.append(anchor);
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const onClose = vi.fn();
  const onBlock = vi.fn();

  await act(async () => {
    root.render(
      <MentionCard
        target={{ person: peer, anchor, drawer: false }}
        onClose={onClose}
        onBlock={onBlock}
        spaces={[{ id: "space-1", name: "Studio", ownerId: "user-1" }]}
      />,
    );
  });

  expect(document.querySelector('button[aria-label="Open conversation"]')).toBeNull();
  expect(document.querySelector(".chat-profile-composer")).toBeNull();
  expect(document.querySelector('button[aria-label="More profile actions"]')).not.toBeNull();

  await act(async () => root.unmount());
});

test("DirectPeerHeaderMenu opens Invite to space and Block from the DM header name", async () => {
  const peer: MentionCardTarget["person"] = {
    id: "user-2",
    username: "itsinhaleyo",
    displayName: "Peer Name",
    self: false,
  };
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const onBlock = vi.fn();

  await act(async () => {
    root.render(
      <DirectPeerHeaderMenu
        person={peer}
        title="Peer Name"
        spaces={[{ id: "space-1", name: "Studio", ownerId: "user-1" }]}
        onBlock={onBlock}
      />,
    );
  });

  const trigger = host.querySelector<HTMLButtonElement>(".chat-dm-title-trigger");
  expect(trigger).not.toBeNull();

  await act(async () => {
    trigger!.click();
  });

  const menu = document.querySelector<HTMLElement>(".chat-dm-header-menu");
  expect(menu).not.toBeNull();
  const buttons = [...menu!.querySelectorAll("button")];
  const inviteButton = buttons.find((button) => button.textContent?.includes("Invite to space"));
  const blockButton = buttons.find((button) => button.textContent?.includes("Block"));
  expect(inviteButton).not.toBeUndefined();
  expect(blockButton).not.toBeUndefined();

  await act(async () => {
    inviteButton!.click();
  });
  expect(menu!.textContent).toContain("Studio");

  await act(async () => {
    blockButton!.click();
  });
  expect(onBlock).toHaveBeenCalledTimes(1);

  await act(async () => root.unmount());
});
