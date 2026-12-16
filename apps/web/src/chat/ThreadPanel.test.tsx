import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import ThreadPanel from "./ThreadPanel.tsx";
import { Arrivals } from "./arrivals.ts";
import { initialChatView, type PendingChatMessage, type ThreadViewState } from "./client.ts";
import type { ChatMessage } from "./types.ts";

const root: ChatMessage = {
  id: "root",
  channelId: "channel",
  seq: "1",
  clientMessageId: "root-client",
  author: { id: "author", name: "Fixture Author", isGuest: false },
  content: { version: 1, type: "text", text: "Thread parent" },
  createdAt: "2026-10-08T07:00:00Z",
};

function render(
  messages: ChatMessage[],
  thread: Partial<ThreadViewState> = {},
  { direct = false, readOnly = false, channelName = "general" } = {},
) {
  return renderToStaticMarkup(
    <ThreadPanel
      state={{
        ...initialChatView(),
        phase: "ready",
        messages,
        thread: { rootId: root.id, loading: false, loadingOlder: false, hasMore: false, ...thread },
      }}
      channelName={channelName}
      direct={direct}
      readOnly={readOnly}
      specialMentions
      onSend={async () => {}}
      onReplyChange={() => {}}
      blockedIds={new Set()}
      renderMessage={(_index, message) => <p>{"content" in message ? message.content.text : message.text}</p>}
      arrivals={new Arrivals()}
      onClose={() => {}}
    />,
  );
}

test("channel threads name the channel with #", () => {
  const markup = render([root]);
  expect(markup).toContain("in #general");
  expect(markup).toContain("Also send to <strong>#general</strong>");
});

test("DM threads name the conversation without a channel #", () => {
  const markup = render([root], {}, { direct: true, channelName: "Maya" });
  expect(markup).toContain("with Maya");
  expect(markup).toContain("Also send to <strong>Maya</strong>");
  expect(markup).not.toContain("#Maya");
});

test.each([
  [false, "Join the channel to reply."],
  [true, "You can’t reply in this conversation."],
])("read-only threads don't invite a reply (direct: %s)", (direct, notice) => {
  const markup = render([root], {}, { direct, readOnly: true });
  expect(markup).toContain("No replies yet.");
  expect(markup).not.toContain("Start the thread.");
  expect(markup).toContain(notice);
});

test("empty threads show the parent and empty state without a zero-reply divider", () => {
  const markup = render([root]);
  expect(markup).toContain("Thread parent");
  expect(markup).toContain("No replies yet. Start the thread.");
  expect(markup).not.toContain("chat-thread-divider");
  expect(markup).not.toContain("0 replies");
});

test("deleted roots and replies leave no rows while surviving replies stay visible", () => {
  const deletedAt = "2026-10-08T08:00:00Z";
  const reply: ChatMessage = {
    ...root,
    id: "reply",
    clientMessageId: "reply-client",
    seq: "2",
    threadRootId: root.id,
    content: { version: 1, type: "text", text: "Surviving reply" },
  };
  const deletedRoot = { ...root, deletedAt };
  const deletedReply = {
    ...reply,
    id: "deleted-reply",
    deletedAt,
    content: { ...reply.content, text: "Deleted reply" },
  };
  const markup = render([deletedRoot, deletedReply, reply]);
  expect(markup).not.toContain("Thread parent");
  expect(markup).not.toContain("chat-thread-parent");
  expect(markup).not.toContain("Deleted reply");
  expect(markup).toContain("Surviving reply");
  expect(render([deletedRoot, deletedReply])).toContain("No replies yet.");
});

test.each([
  [1, "1 reply"],
  [3, "3 replies"],
])("populated threads keep the full %i-reply count, even with partial history", (replyCount, label) => {
  const markup = render(
    [
      { ...root, thread: { replyCount, participants: [root.author], seq: "4" } },
      {
        ...root,
        id: "reply",
        clientMessageId: "reply-client",
        seq: "4",
        threadRootId: root.id,
        content: { version: 1, type: "text", text: "Latest reply" },
      },
    ],
    { hasMore: replyCount > 1 },
  );
  expect(markup).toContain(`<div class="chat-thread-divider">${label}</div>`);
  expect(markup).toContain("Latest reply");
  expect(markup).not.toContain("No replies yet.");
});

test.each([{ loading: true }, { error: "Thread could not be loaded." }])(
  "unavailable thread history does not show a zero count or an empty state: %j",
  (thread) => {
    const markup = render([root], thread);
    expect(markup).toContain(thread.loading ? 'role="status" aria-label="Loading thread replies"' : thread.error!);
    expect(markup).not.toContain("chat-thread-skeleton-row");
    expect(markup).not.toContain("Loading thread…");
    expect(markup).not.toContain("chat-thread-divider");
    expect(markup).not.toContain("No replies yet.");
  },
);

test("the reply composer offers the channel composer's emoji and mention suggestions", () => {
  const markup = render([root]);
  expect(markup).toMatch(/<div[^>]*id="chat-thread-reply"[^>]*aria-autocomplete="list"[^>]*role="textbox"/);
  expect(markup).toContain('aria-describedby="chat-thread-composer-hint"');
  expect(markup).toContain("Type : to find emoji or @ to mention someone.");
});

test.each([
  [false, /Latest reply<\/p><p data-key="pending-client">Pending reply<\/p><\/div>/],
  [true, /Load newer replies<\/button><p data-key="pending-client">Pending reply<\/p>/],
])("a pending reply renders like a reply, after the replies (newer pages: %s)", (hasNewer, order) => {
  const reply: ChatMessage = {
    ...root,
    id: "reply",
    clientMessageId: "reply-client",
    seq: "2",
    threadRootId: root.id,
    content: { version: 1, type: "text", text: "Latest reply" },
  };
  const pendingSend: PendingChatMessage = {
    clientMessageId: "pending-client",
    text: "Pending reply",
    createdAt: "2026-10-08T07:01:00Z",
    threadRootId: root.id,
  };
  const markup = renderToStaticMarkup(
    <ThreadPanel
      state={{
        ...initialChatView(),
        phase: "ready",
        messages: [root, reply],
        pendingSend,
        thread: { rootId: root.id, loading: false, loadingOlder: false, hasMore: false, hasNewer },
      }}
      channelName="general"
      readOnly={false}
      specialMentions
      onSend={async () => {}}
      onReplyChange={() => {}}
      blockedIds={new Set()}
      // At the live end the pending row shares the replies' keyed list, so its confirmed row is the same element.
      renderMessage={(_index, message) => (
        <p key={message.clientMessageId} data-key={message.clientMessageId}>
          {"content" in message ? message.content.text : message.text}
        </p>
      )}
      arrivals={new Arrivals()}
      onClose={() => {}}
    />,
  );
  expect(markup).toMatch(order);
  expect(markup.match(/Pending reply/g)).toHaveLength(1);
});
