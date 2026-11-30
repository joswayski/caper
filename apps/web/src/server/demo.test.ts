// @vitest-environment happy-dom
import { afterEach, expect, test, vi } from "vitest";
import { loadChatHistory } from "../chat/client";
import { DemoServer } from "../demo/server";
import { channels, people } from "../demo/scenario";
import { getSpace, listDirectConversations, listSpaces } from "../spaces/client";
import { prepareSpaceLanding } from "../spaces/navigation";

afterEach(() => vi.unstubAllGlobals());

// The homepage demo is the real app against this server: its responses must
// pass the app's own runtime checks, or the demo breaks without a type error.
test("the demo server's responses pass the app's own validation", async () => {
  const server = new DemoServer("https://caper.test");
  vi.stubGlobal("fetch", (input: RequestInfo | URL, init?: RequestInit) =>
    server.handle(new Request(new URL(String(input), "https://caper.test"), init)),
  );

  const { spaces } = await listSpaces();
  expect(spaces.map((space) => space.name)).toEqual(["Caper", "Iced out", "Smackdown"]);
  const detail = await getSpace(spaces[0].id);
  expect(detail.channels.map((channel) => channel.name)).toEqual(["general", "feedback"]);
  expect((await listDirectConversations()).conversations).toHaveLength(3);

  const history = await loadChatHistory(channels.general.id);
  expect(history.messages.length).toBeGreaterThan(0);
  // Thread replies stay out of the main timeline; their root carries the summary.
  expect(history.messages.some((message) => message.threadRootId)).toBe(false);
  expect(history.messages.find((message) => message.thread)?.thread?.replyCount).toBe(1);
  expect(history.pinnedMessages).toHaveLength(1);

  const landing = await prepareSpaceLanding(people[0].id, spaces, new URLSearchParams());
  expect(landing.initialView?.detail.space.id).toBe(spaces[0].id);
  expect(landing.initialView?.history?.messages.length).toBeGreaterThan(0);
});
