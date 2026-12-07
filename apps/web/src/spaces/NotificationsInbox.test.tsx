// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, test, vi } from "vitest";
import NotificationsInbox from "./NotificationsInbox";
import type { InboxItem } from "./client";
import { rememberSavedAccount } from "../account/client";
import { UNREAD_CHANGED } from "../account/app-badge";
import type { ComposerInput } from "../chat/MentionTextarea";
import { loadReactionPicker } from "../chat/LazyReactionPicker";

test("tabs reuse empty results, share hover/focus requests, and refresh stale views without loading screens", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  let now = 0;
  vi.spyOn(Date, "now").mockImplementation(() => now);
  const requests: { key: string; finish: (fail?: boolean) => void }[] = [];
  vi.spyOn(globalThis, "fetch").mockImplementation(
    (input) =>
      new Promise((resolve) => {
        const query = new URL(String(input), "http://localhost").searchParams;
        requests.push({
          key: `${query.get("filter")}:${query.get("unread")}`,
          finish: (fail) =>
            resolve(
              fail
                ? Response.json({ error: "Offline" }, { status: 503 })
                : Response.json({ items: [], nextCursor: null, unreadCount: 0 }),
            ),
        });
      }),
  );
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  const tab = (label: string) =>
    Array.from(container.querySelectorAll<HTMLButtonElement>(".inbox-filters button")).find(
      (node) => node.textContent === label,
    )!;
  const click = async (label: string) => act(async () => tab(label).click());
  try {
    await act(async () =>
      root.render(
        <NotificationsInbox accountId="self00000001" onClose={() => {}} onCount={() => {}} onOpen={() => {}} />,
      ),
    );
    expect(container.textContent).toContain("Loading notifications");
    await act(async () => requests[0].finish());
    await act(async () => tab("Threads").dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    await act(async () => tab("Threads").focus());
    await click("Threads");
    expect(requests.map((request) => request.key)).toEqual(["all:true", "threads:true"]);
    // Return to an empty cached tab while Threads is still in flight.
    await click("All");
    expect(container.textContent).toContain("You’re all caught up");
    expect(container.textContent).not.toContain("Loading notifications");
    await act(async () => requests[1].finish());
    await click("Threads");
    expect(requests).toHaveLength(2);
    expect(container.textContent).toContain("You’re all caught up");

    await act(async () => container.querySelector<HTMLInputElement>('[role="switch"]')!.click());
    expect(requests[2].key).toBe("threads:false");
    await act(async () => requests[2].finish());
    expect(container.textContent).toContain("No notifications here yet");
    await act(async () => container.querySelector<HTMLInputElement>('[role="switch"]')!.click());
    expect(requests).toHaveLength(3);
    expect(container.textContent).toContain("You’re all caught up");

    now = 15_001;
    await click("All");
    expect(requests[3].key).toBe("all:true");
    expect(container.textContent).toContain("You’re all caught up");
    expect(container.textContent).not.toContain("Loading notifications");
    await act(async () => requests[3].finish(true));
    expect(container.querySelector('[role="alert"]')?.textContent).toContain("Offline");
    await act(async () => window.dispatchEvent(new Event(UNREAD_CHANGED)));
    await act(async () => requests[4].finish());
    expect(container.querySelector('[role="alert"]')).toBeNull();
    await click("Threads");
    expect(requests[5].key).toBe("threads:true");
    await act(async () => requests[5].finish());
  } finally {
    await act(async () => root.unmount());
    container.remove();
    vi.restoreAllMocks();
  }
});

test("inbox lists without reading, preserves failed reads, filters history and opens the exact reply", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const reply: InboxItem = {
    id: "m:12",
    kind: "reply",
    actorId: "actor0000001",
    actorName: "Maya",
    avatarId: null,
    body: "A reply in an older thread",
    createdAt: "2026-11-04T12:00:00Z",
    unread: true,
    spaceId: "space0000001",
    spaceName: "Studio",
    channelId: "channel00001",
    channelName: "ideas",
    conversationId: null,
    messageId: "message00000012",
    threadRootId: "message00000001",
    emoji: null,
  };
  let rows: InboxItem[] = [
    reply,
    { ...reply, id: "r:31", kind: "reaction", actorName: "Kai", body: "Your post", emoji: "🎉" },
  ];
  let failRead = true;
  let opened: InboxItem | undefined;
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    if (init?.method === "POST") {
      if (failRead) return Response.json({ error: "Couldn’t save. Try again." }, { status: 503 });
      const { ids } = JSON.parse(String(init.body)) as { ids: string[] };
      rows = rows.map((row) => (ids.includes(row.id) ? { ...row, unread: false } : row));
      return Response.json({ unreadCount: rows.filter((row) => row.unread).length });
    }
    const query = new URL(String(input), "http://localhost").searchParams;
    return Response.json({
      items: rows.filter(
        (row) =>
          (query.get("unread") !== "true" || row.unread) &&
          (query.get("filter") !== "reactions" || row.kind === "reaction"),
      ),
      nextCursor: null,
      unreadCount: rows.filter((row) => row.unread).length,
    });
  });
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  const button = (label: string) =>
    Array.from(container.querySelectorAll("button")).find((element) => element.textContent === label)!;
  const click = async (element: HTMLElement) => act(async () => element.click());
  try {
    await act(async () =>
      root.render(
        <NotificationsInbox
          accountId="self00000001"
          onClose={() => {}}
          onCount={() => {}}
          onOpen={(item) => {
            opened = item;
          }}
        />,
      ),
    );
    expect(container.querySelectorAll(".inbox-list li")).toHaveLength(2);
    expect(container.querySelector<HTMLInputElement>('[role="switch"]')?.checked).toBe(true);
    expect(container.querySelector(".inbox-toolbar")?.textContent).toContain("Unread only(2)");
    expect(container.querySelector('[aria-label="Refresh notifications"]')).toBeNull();
    expect(rows.every((row) => row.unread)).toBe(true);
    expect(document.title).toBe("(2) Caper");
    await click(button("Reactions"));
    expect(container.querySelectorAll(".inbox-list li")).toHaveLength(1);
    await click(button("All"));
    await click(container.querySelector<HTMLButtonElement>('[aria-label="Mark notification from Kai read"]')!);
    expect(container.querySelector('[role="alert"]')?.textContent).toContain("Couldn’t save");
    expect(container.querySelectorAll(".inbox-list li")).toHaveLength(2);
    failRead = false;
    await click(container.querySelector<HTMLButtonElement>('[aria-label="Mark notification from Kai read"]')!);
    expect(container.querySelectorAll(".inbox-list li")).toHaveLength(1);
    expect(document.title).toBe("(1) Caper");
    await click(button("Reactions"));
    expect(container.textContent).toContain("You’re all caught up");
    await click(container.querySelector<HTMLInputElement>('input[type="checkbox"]')!);
    expect(container.querySelectorAll(".inbox-list li")).toHaveLength(1);
    expect(container.textContent).toContain("Reacted 🎉 to your message");
    expect(container.querySelector(".inbox-read")).toBeNull();
    await click(button("All"));
    await click(container.querySelector<HTMLButtonElement>(".inbox-open")!);
    expect(opened).toEqual(reply);
    expect(document.title).toBe("Caper");
  } finally {
    await act(async () => root.unmount());
    container.remove();
    vi.restoreAllMocks();
  }
});

test("automatic updates revalidate older pages without gaps, even when the oldest row was read elsewhere", async () => {
  vi.useFakeTimers();
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  const make = (id: number): InboxItem => ({
    id: `m:${id}`,
    kind: "message",
    actorId: "actor0000001",
    actorName: `Person ${id}`,
    avatarId: null,
    body: `Message ${id}`,
    createdAt: `2026-11-04T12:00:0${id}Z`,
    unread: true,
    spaceId: null,
    spaceName: null,
    channelId: null,
    channelName: null,
    // A conversation each, so these rows stay apart rather than group.
    conversationId: `direct00000${id}`,
    messageId: `message0000${id}`,
    threadRootId: null,
    emoji: null,
  });
  let rows = [4, 3, 2, 1, 0].map(make);
  let failContinuation = false;
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
    const query = new URL(String(input), "http://localhost").searchParams;
    const cursor = query.get("cursor");
    if (cursor && failContinuation) return Response.json({ error: "Offline" }, { status: 503 });
    const offset = cursor ? rows.findIndex((row) => row.id === cursor) + 1 : 0;
    const items = rows.slice(offset, offset + 2);
    return Response.json({
      items,
      unreadCount: rows.length,
      nextCursor: offset + 2 < rows.length ? items.at(-1)!.id : null,
    });
  });
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  const previews = () => Array.from(container.querySelectorAll(".inbox-preview"), (node) => node.textContent);
  try {
    await act(async () =>
      root.render(
        <NotificationsInbox accountId="self00000001" onClose={() => {}} onCount={() => {}} onOpen={() => {}} />,
      ),
    );
    await act(async () => container.querySelector<HTMLButtonElement>(".inbox-more")!.click());
    expect(previews()).toEqual(["Message 4", "Message 3", "Message 2", "Message 1"]);
    const tab = (label: string) =>
      Array.from(container.querySelectorAll<HTMLButtonElement>(".inbox-filters button")).find(
        (node) => node.textContent === label,
      )!;
    await act(async () => tab("DMs").click());
    expect(previews()).toEqual(["Message 4", "Message 3"]);
    await act(async () => tab("All").click());
    expect(previews()).toEqual(["Message 4", "Message 3", "Message 2", "Message 1"]);
    rows = [6, 5, 4, 2, 0].map(make); // New arrivals, removed 3, acknowledged oldest 1.
    failContinuation = true;
    await act(async () => vi.advanceTimersByTimeAsync(15_000));
    expect(container.querySelector('[role="alert"]')?.textContent).toContain("Offline");
    expect(previews()).toEqual(["Message 4", "Message 3", "Message 2", "Message 1"]);
    await act(async () => tab("DMs").click());
    await act(async () => tab("All").click());
    expect(previews()).toEqual(["Message 4", "Message 3", "Message 2", "Message 1"]);
    failContinuation = false;
    await act(async () => vi.advanceTimersByTimeAsync(15_000));
    expect(previews()).toEqual(["Message 6", "Message 5", "Message 4", "Message 2", "Message 0"]);
    expect(container.querySelector(".inbox-more")).toBeNull();
    expect(container.querySelector('[role="alert"]')).toBeNull();
    expect(container.querySelector(".inbox-toolbar")?.textContent).toContain("(5)");
  } finally {
    await act(async () => root.unmount());
    container.remove();
    vi.useRealTimers();
    vi.restoreAllMocks();
  }
});

test("inline drafts survive collapse and live reads; replies keep their destination and retry identity", async () => {
  const account = { id: "replyself001", username: "alex", displayName: "Alex" };
  let signedIn = account;
  rememberSavedAccount(account);
  const make = (id: string, threadRootId: string | null): InboxItem => ({
    id: `m:${id}`,
    kind: "reply",
    actorId: "maya00000001",
    actorName: "Maya",
    avatarId: null,
    body: `Message ${id}`,
    createdAt: "2026-11-04T12:00:00Z",
    unread: true,
    spaceId: "studio000001",
    spaceName: "Studio",
    channelId: "ideas0000001",
    channelName: "ideas",
    conversationId: null,
    messageId: id,
    threadRootId,
    emoji: null,
  });
  let rows = [make("original0001", null), make("threadreply1", "threadroot01")];
  const commands: Record<string, unknown>[] = [];
  let loseConfirmation = true;
  const opened = vi.fn();
  const closed = vi.fn();
  const reads: string[] = [];
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    const path = String(input);
    if (path.startsWith("/api/notifications/inbox?"))
      return Response.json({ items: rows, nextCursor: null, unreadCount: rows.length });
    if (path === "/api/account/me") return Response.json(signedIn);
    if (path === "/api/chat/session")
      return Response.json({ token: "test-reply-session", author: { id: account.id, name: "Alex", isGuest: false } });
    if (path === "/api/chat/channels/ideas0000001/messages" && init?.method === "POST") {
      const command = JSON.parse(String(init.body));
      commands.push(command);
      if (loseConfirmation) throw new TypeError("Connection lost after commit");
      return Response.json({
        id: "sent00000001",
        channelId: "ideas0000001",
        seq: "20",
        clientMessageId: command.clientMessageId,
        author: { id: account.id, name: "Alex", isGuest: false },
        content: { version: 1, type: "text", text: command.text },
        createdAt: "2026-11-04T12:01:00Z",
        threadRootId: command.threadRootId,
        replyTo: command.replyToId
          ? {
              id: command.replyToId,
              author: { id: "maya00000001", name: "Maya", isGuest: false },
              text: "Original",
              hasAttachments: false,
            }
          : undefined,
      });
    }
    if (path.includes("/read") || path.includes("/direct")) reads.push(path);
    return Response.json({}, { status: 404 }); // Uploads/GIFs unavailable, no other capabilities granted.
  });
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  const button = (label: string) =>
    Array.from(container.querySelectorAll("button")).find((node) => node.textContent === label)!;
  const composer = () => container.querySelector<ComposerInput>('[role="textbox"]')!;
  const type = async (text: string) =>
    act(async () => {
      const input = composer();
      input.replaceText(0, input.value.length, text);
    });
  const click = async (node: HTMLElement) => act(async () => node.click());
  try {
    await act(async () =>
      root.render(<NotificationsInbox accountId={account.id} onClose={closed} onCount={() => {}} onOpen={opened} />),
    );
    await click(button("Reply"));
    await type("A separate inbox draft");
    await click(button("Close reply"));
    await click(button("Reply"));
    expect(composer().value).toBe("A separate inbox draft");
    await click(container.querySelector<HTMLButtonElement>('[aria-label="Insert emoji"]')!);
    // The picker's catalog loads on first use.
    await act(async () => void (await loadReactionPicker()));
    const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    await act(async () => container.querySelector('[aria-label="Search emoji"]')!.dispatchEvent(escape));
    expect(escape.defaultPrevented).toBe(true); // The native dialog must not also cancel.
    expect(closed).not.toHaveBeenCalled();
    expect(container.querySelector(".chat-reaction-picker")).toBeNull();
    // Another device reads this notification while this composer is in use.
    rows = rows.slice(1);
    await act(async () => window.dispatchEvent(new Event("focus")));
    expect(composer().value).toBe("A separate inbox draft");
    await click(container.querySelector<HTMLButtonElement>('[aria-label="Send reply"]')!);
    expect(container.textContent).toContain("Your message may not have sent");
    expect(commands[0]).toMatchObject({ replyToId: "original0001", text: "A separate inbox draft" });
    expect(commands[0]).not.toHaveProperty("threadRootId");
    loseConfirmation = false;
    await click(button("Retry"));
    expect(commands[1]).toEqual(commands[0]);
    expect(container.textContent).toContain("Reply sent");
    expect(composer().value).toBe("");
    await click(button("Close reply"));
    await click(button("Reply"));
    await type("Continue the existing thread");
    await click(container.querySelector<HTMLButtonElement>('[aria-label="Send reply"]')!);
    expect(commands[2]).toMatchObject({ threadRootId: "threadroot01", text: "Continue the existing thread" });
    expect(commands[2]).not.toHaveProperty("replyToId");
    signedIn = { id: "other0000001", username: "kai", displayName: "Kai" };
    await type("Never send as another account");
    await click(container.querySelector<HTMLButtonElement>('[aria-label="Send reply"]')!);
    expect(container.textContent).toContain("Your account changed");
    expect(commands).toHaveLength(3);
    expect(opened).not.toHaveBeenCalled();
    expect(reads).toEqual([]);
  } finally {
    await act(async () => root.unmount());
    container.remove();
    vi.restoreAllMocks();
  }
});

test("filter changes keep rows in place and reads apply before the server answers", async () => {
  const make = (id: number): InboxItem => ({
    id: `m:${id}`,
    kind: "message",
    actorId: "actor0000001",
    actorName: `Person ${id}`,
    avatarId: null,
    body: `Message ${id}`,
    createdAt: `2026-11-04T12:00:0${id}Z`,
    unread: true,
    spaceId: null,
    spaceName: null,
    channelId: null,
    channelName: null,
    // A conversation each, so these rows stay apart rather than group.
    conversationId: `direct00000${id}`,
    messageId: `message0000${id}`,
    threadRootId: null,
    emoji: null,
  });
  const rows = [make(2), make(1)];
  let hold: Promise<void> = Promise.resolve();
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    await hold;
    if (init?.method === "POST") return Response.json({ unreadCount: 1 });
    const query = new URL(String(input), "http://localhost").searchParams;
    return Response.json({
      items: query.get("unread") === "true" ? rows : [...rows, { ...make(0), unread: false }],
      nextCursor: null,
      unreadCount: 2,
    });
  });
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  const previews = () => Array.from(container.querySelectorAll(".inbox-preview"), (node) => node.textContent);
  const list = () => container.querySelector<HTMLElement>(".inbox-list")!;
  let release = () => {};
  const pause = () => (hold = new Promise((resolve) => (release = resolve)));
  try {
    await act(async () =>
      root.render(
        <NotificationsInbox accountId="self00000001" onClose={() => {}} onCount={() => {}} onOpen={() => {}} />,
      ),
    );
    pause();
    await act(async () => container.querySelector<HTMLInputElement>('[role="switch"]')!.click());
    expect(previews()).toEqual(["Message 2", "Message 1"]);
    expect(list().inert).toBe(true);
    expect(container.textContent).not.toContain("Loading notifications");
    await act(async () => release());
    expect(previews()).toEqual(["Message 2", "Message 1", "Message 0"]);
    expect(list().inert).toBe(false);

    pause();
    await act(async () =>
      container.querySelector<HTMLButtonElement>('[aria-label="Mark notification from Person 2 read"]')!.click(),
    );
    expect(container.querySelector('[aria-label="Mark notification from Person 2 read"]')).toBeNull();
    expect(container.querySelector(".inbox-toolbar")?.textContent).toContain("(1)");
    expect(container.querySelectorAll("button:disabled")).toHaveLength(0);
    await act(async () => release());
    expect(container.querySelector(".inbox-toolbar")?.textContent).toContain("(1)");
  } finally {
    await act(async () => root.unmount());
    container.remove();
    vi.restoreAllMocks();
  }
});

test("an inbox loaded ahead opens on its rows and refreshes them only once they are old", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  let now = 1_000;
  vi.spyOn(Date, "now").mockImplementation(() => now);
  const row: InboxItem = {
    id: "m:1",
    kind: "mention",
    actorId: "actor0000001",
    actorName: "Maya",
    avatarId: null,
    body: "Loaded before you looked",
    createdAt: "2026-11-04T12:00:00Z",
    unread: true,
    spaceId: "space0000001",
    spaceName: "Studio",
    channelId: "channel00001",
    channelName: "ideas",
    conversationId: null,
    messageId: "message00000001",
    threadRootId: null,
    emoji: null,
  };
  const fetch = vi
    .spyOn(globalThis, "fetch")
    .mockImplementation(async () => Response.json({ items: [row], nextCursor: null, unreadCount: 1 }));
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  const render = (loadedAt: number) =>
    act(async () =>
      root.render(
        <NotificationsInbox
          key={loadedAt}
          accountId="self00000001"
          preloaded={{ items: [row], nextCursor: null, unreadCount: 1, loadedAt }}
          onClose={() => {}}
          onCount={() => {}}
          onOpen={() => {}}
        />,
      ),
    );
  try {
    await render(now);
    expect(container.textContent).toContain("Loaded before you looked");
    expect(container.textContent).not.toContain("Loading notifications");
    expect(fetch).not.toHaveBeenCalled();

    now = 20_000;
    await render(1_000);
    expect(container.textContent).toContain("Loaded before you looked");
    expect(container.textContent).not.toContain("Loading notifications");
    expect(fetch).toHaveBeenCalledTimes(1);
  } finally {
    await act(async () => root.unmount());
    container.remove();
    vi.restoreAllMocks();
  }
});

test("neighbouring notifications about one conversation group; a group reads in one request and opens its oldest", async () => {
  const make = (id: string, at: number, patch: Partial<InboxItem> = {}): InboxItem => ({
    id,
    kind: "message",
    actorId: "actor0000001",
    actorName: "Sam",
    avatarId: null,
    body: `Body ${id}`,
    createdAt: new Date(Date.UTC(2026, 10, 4, 12, 0, at)).toISOString(),
    unread: true,
    spaceId: null,
    spaceName: null,
    channelId: null,
    channelName: null,
    conversationId: "direct000001",
    messageId: `message-${id}`,
    threadRootId: null,
    emoji: null,
    ...patch,
  });
  const channel = { spaceId: "space0000001", spaceName: "Studio", channelId: "channel00001", channelName: "ideas" };
  let rows: InboxItem[] = [
    make("m:9", 9),
    make("m:8", 8, { actorName: "Ana" }),
    make("m:7", 7),
    // Same channel, different threads: never one row.
    make("t:6", 6, { ...channel, conversationId: null, kind: "reply", threadRootId: "root-a" }),
    make("t:5", 5, { ...channel, conversationId: null, kind: "reply", threadRootId: "root-b" }),
    // The first conversation again, but not next to its other rows.
    make("m:4", 4),
    make("r:3", 3, { ...channel, conversationId: null, kind: "reaction", emoji: "🎉", messageId: "mine" }),
    make("r:2", 2, {
      ...channel,
      conversationId: null,
      kind: "reaction",
      emoji: "👍",
      messageId: "mine",
      actorName: "Kai",
    }),
    make("r:1", 1, {
      ...channel,
      conversationId: null,
      kind: "reaction",
      emoji: "🎉",
      messageId: "mine",
      actorName: "Lee",
    }),
    make("s:0", 0, { kind: "space.invitation", ...channel, channelId: null, channelName: null, conversationId: null }),
  ];
  let failRead = true;
  const posts: string[][] = [];
  let opened: InboxItem | undefined;
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    if (init?.method === "POST") {
      const { ids } = JSON.parse(String(init.body)) as { ids: string[] };
      posts.push(ids);
      if (failRead) return Response.json({ error: "Couldn’t save. Try again." }, { status: 503 });
      rows = rows.map((row) => (ids.includes(row.id) ? { ...row, unread: false } : row));
      return Response.json({ unreadCount: rows.filter((row) => row.unread).length });
    }
    const unreadOnly = new URL(String(input), "http://localhost").searchParams.get("unread") === "true";
    return Response.json({
      items: rows.filter((row) => !unreadOnly || row.unread),
      nextCursor: null,
      unreadCount: rows.filter((row) => row.unread).length,
    });
  });
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  const rendered = () =>
    Array.from(container.querySelectorAll(".inbox-list > li"), (row) =>
      [
        row.querySelector(".inbox-line strong")?.textContent,
        row.querySelector(".inbox-description")?.textContent,
        row.querySelector(".inbox-preview")?.textContent,
      ].join(" | "),
    );
  const click = async (element: HTMLElement) => act(async () => element.click());
  try {
    await act(async () =>
      root.render(
        <NotificationsInbox
          accountId="self00000001"
          onClose={() => {}}
          onCount={() => {}}
          onOpen={(item) => {
            opened = item;
          }}
        />,
      ),
    );
    expect(rendered()).toEqual([
      "Sam and Ana | 3 messages | Body m:9",
      "Sam |  | Body t:6",
      "Sam |  | Body t:5",
      "Sam |  | Body m:4",
      "Sam and 2 others | Reacted 🎉 👍 to your message | Body r:3",
      "Sam | Invited you to a space | Body s:0",
    ]);
    expect(container.querySelector(".inbox-toolbar")?.textContent).toContain("(10)");

    const markFirst = () =>
      container.querySelector<HTMLButtonElement>('[aria-label="Mark 3 notifications from Sam and Ana read"]')!;
    await click(markFirst());
    expect(posts).toEqual([["m:9", "m:8", "m:7"]]);
    expect(container.querySelector('[role="alert"]')?.textContent).toContain("Couldn’t save");
    expect(rendered()[0]).toBe("Sam and Ana | 3 messages | Body m:9");
    expect(container.querySelector(".inbox-toolbar")?.textContent).toContain("(10)");

    failRead = false;
    await click(container.querySelectorAll<HTMLButtonElement>(".inbox-open")[4]);
    expect(posts.at(-1)).toEqual(["r:3", "r:2", "r:1"]);
    expect(opened?.id).toBe("r:1");
    await click(markFirst());
    expect(posts.at(-1)).toEqual(["m:9", "m:8", "m:7"]);
    // The opened row stays, read, for the inbox to close over; marking read removes it.
    expect(rendered()).toEqual([
      "Sam |  | Body t:6",
      "Sam |  | Body t:5",
      "Sam |  | Body m:4",
      "Sam and 2 others | Reacted 🎉 👍 to your message | Body r:3",
      "Sam | Invited you to a space | Body s:0",
    ]);
    expect(container.querySelector(".inbox-toolbar")?.textContent).toContain("(4)");

    // Read and unread rows of one conversation stay apart.
    rows = rows.map((row) => (row.id === "m:8" ? { ...row, unread: true } : row));
    await click(container.querySelector<HTMLInputElement>('[role="switch"]')!);
    expect(rendered().slice(0, 4)).toEqual([
      "Sam |  | Body m:9",
      "Ana |  | Body m:8",
      "Sam |  | Body m:7",
      "Sam |  | Body t:6",
    ]);
  } finally {
    await act(async () => root.unmount());
    container.remove();
    vi.restoreAllMocks();
  }
});

test("opening an unread notification keeps its row and navigates without waiting for the read", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const row: InboxItem = {
    id: "m:7",
    kind: "reply",
    actorId: "actor0000001",
    actorName: "Maya",
    avatarId: null,
    body: "A reply to open",
    createdAt: "2026-11-04T12:00:00Z",
    unread: true,
    spaceId: "space0000001",
    spaceName: "Studio",
    channelId: "channel00001",
    channelName: "ideas",
    conversationId: null,
    messageId: "message00000007",
    threadRootId: "message00000001",
    emoji: null,
  };
  let finishRead = (_ok: boolean) => {};
  vi.spyOn(globalThis, "fetch").mockImplementation(async (_input, init) => {
    if (init?.method === "POST")
      return new Promise<Response>(
        (resolve) =>
          (finishRead = (ok) =>
            resolve(ok ? Response.json({ unreadCount: 0 }) : Response.json({ error: "Offline" }, { status: 503 }))),
      );
    return Response.json({ items: [row], nextCursor: null, unreadCount: 1 });
  });
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  const rowsAtOpen: number[] = [];
  const counts: number[] = [];
  try {
    await act(async () =>
      root.render(
        <NotificationsInbox
          accountId="self00000001"
          onClose={() => {}}
          onCount={(count) => counts.push(count)}
          onOpen={() => {
            rowsAtOpen.push(container.querySelectorAll(".inbox-list li").length);
          }}
        />,
      ),
    );
    expect(container.querySelector<HTMLInputElement>('[role="switch"]')?.checked).toBe(true);
    await act(async () => container.querySelector<HTMLButtonElement>(".inbox-open")!.click());
    // The open ran while the read was still on its way, with the row still listed.
    expect(rowsAtOpen).toEqual([1]);
    expect(container.querySelectorAll(".inbox-list li")).toHaveLength(1);
    expect(container.querySelector(".inbox-dot")).toBeNull();
    expect(counts.at(-1)).toBe(0);
    // A failed read puts the row's unread state and the count back.
    await act(async () => finishRead(false));
    expect(container.querySelector(".inbox-dot")).not.toBeNull();
    expect(counts.at(-1)).toBe(1);
    expect(container.querySelector('[role="alert"]')).not.toBeNull();
  } finally {
    await act(async () => root.unmount());
    container.remove();
    vi.restoreAllMocks();
  }
});
