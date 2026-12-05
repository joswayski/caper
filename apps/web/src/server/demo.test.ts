// @vitest-environment happy-dom
import { afterEach, expect, test, vi } from "vitest";
import { loadChatHistory } from "../chat/client";
import { DemoServer } from "../demo/server";
import { shows } from "../demo/scenario";
import { getSpace, listDirectConversations, listSpaces } from "../spaces/client";
import { prepareSpaceLanding } from "../spaces/navigation";

afterEach(() => vi.unstubAllGlobals());

const ID_12 = /^[A-Za-z0-9]{12}$/;

// The homepage demo is the real app against this server: every classic show's
// responses must pass the app's own runtime checks, or the demo breaks without
// a type error.
test("every classic show scenario passes the app's own validation", async () => {
  for (const show of shows) {
    const server = new DemoServer("https://caper.test", show.slug);
    expect(server.activeShow.slug).toBe(show.slug);
    vi.stubGlobal("fetch", (input: RequestInfo | URL, init?: RequestInit) =>
      server.handle(new Request(new URL(String(input), "https://caper.test"), init)),
    );

    const { spaces } = await listSpaces();
    expect(spaces).toHaveLength(shows.length);
    expect(spaces[0]!.name).toBe(show.space.name);
    expect(spaces[0]!.id).toMatch(ID_12);

    const detail = await getSpace(spaces[0]!.id);
    expect(detail.channels.map((channel) => channel.name)).toEqual(show.channels.map((channel) => channel.name));
    for (const channel of detail.channels) expect(channel.id).toMatch(ID_12);
    expect(detail.members).toHaveLength(show.people.length);
    for (const member of detail.members) expect(member.id).toMatch(ID_12);

    expect((await listDirectConversations()).conversations).toHaveLength(show.directs.length);

    const mainChannelId = show.channels[0]!.id;
    const history = await loadChatHistory(mainChannelId);
    expect(history.messages.length).toBeGreaterThan(0);
    // Thread replies stay out of the main timeline; their root carries the summary.
    expect(history.messages.some((message) => message.threadRootId)).toBe(false);
    expect(history.messages.find((message) => message.thread)?.thread?.replyCount).toBeGreaterThanOrEqual(1);
    expect(history.pinnedMessages).toHaveLength(1);

    const viewer = show.people[show.viewerIndex]!;
    const landing = await prepareSpaceLanding(viewer.id, spaces, new URLSearchParams());
    expect(landing.initialView?.detail.space.id).toBe(spaces[0]!.id);
    expect(landing.initialView?.history?.messages.length).toBeGreaterThan(0);
  }
});

test("every show's script references and step timings are valid", () => {
  for (const show of shows) {
    const refs = new Set<string>();
    for (const post of show.seed) {
      expect(show.channels[post.channel]).toBeDefined();
      expect(show.people[post.person]).toBeDefined();
      if (post.ref) refs.add(post.ref);
    }

    let previousAt = 0;
    for (const step of show.steps) {
      expect(step.at).toBeGreaterThan(previousAt);
      expect(step.at).toBeLessThan(show.loopSeconds);
      previousAt = step.at;
      if ("post" in step) {
        expect(show.people[step.post.person]).toBeDefined();
        expect(step.post.person).not.toBe(show.viewerIndex);
        if (step.post.forward) expect(refs.has(step.post.forward)).toBe(true);
        if (step.post.ref) refs.add(step.post.ref);
      } else if ("react" in step) {
        expect(refs.has(step.react.ref)).toBe(true);
        expect(show.people[step.react.person]).toBeDefined();
      } else if ("reply" in step) {
        expect(refs.has(step.reply.ref)).toBe(true);
        expect(show.people[step.reply.person]).toBeDefined();
      } else if ("edit" in step) {
        expect(refs.has(step.edit.ref)).toBe(true);
      } else if ("voice" in step) {
        expect(show.people[step.voice.person]).toBeDefined();
      } else if ("presence" in step) {
        expect(show.people[step.presence.person]).toBeDefined();
      }
    }
  }
});
