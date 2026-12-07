import { createFileRoute, redirect, useLocation } from "@tanstack/react-router";
import { getAccount } from "../account/client";
import Spaces from "../spaces/Spaces";
import { beforeSpaces, listDirectConversations, listSpaces, type DirectConversation } from "../spaces/client";
import SpacesLoading from "../spaces/SpacesLoading";

export const Route = createFileRoute("/spaces")({
  ssr: false,
  pendingComponent: SpacesLoading,
  pendingMs: 0,
  pendingMinMs: 0,
  preloadStaleTime: 5_000,
  preloadGcTime: 5_000,
  gcTime: 0,
  // Spaces owns in-room URL changes and live navigation. They must not rerun
  // the entry loader or replace a mounted conversation with a pending shell.
  shouldReload: ({ cause }) => (cause === "stay" ? false : undefined),
  loader: {
    staleReloadMode: "blocking",
    handler: async ({ location }) => {
      // Start spaces and DMs with the account read instead of after it, saving a
      // round trip; a signed-out visitor's extra requests are ignored.
      const spaces = listSpaces().catch(() => undefined);
      // Landing pulls in the chat client (uploads, voice, image encoders). Import it
      // here, beside the requests, so the entry chunk every page loads stays small.
      const navigation = import("../spaces/navigation");
      // The conversation the link or last visit names needs neither read; start it now too.
      void navigation.then((module) => module.speculateSpaceLanding(new URLSearchParams(location.searchStr)));
      // Read DMs beside the landing conversation so the sidebar arrives whole.
      let initialDirects: DirectConversation[] | undefined;
      const directs = listDirectConversations().then(
        (result) => (initialDirects = result.conversations),
        () => undefined,
      );
      const account = await getAccount();
      // Sign-in and the profile step return to the conversation this link names.
      if (!account) throw redirect({ href: beforeSpaces("/login", location.searchStr), replace: true });
      if (!account.username || !account.displayName)
        throw redirect({ href: beforeSpaces("/profile", location.searchStr), replace: true });
      const nav = await navigation;
      const preloadState = nav.preloadWorkspaceState(account.id);
      const initialSpaceList = await spaces;
      const landing = initialSpaceList
        ? await nav.prepareSpaceLanding(account.id, initialSpaceList.spaces, new URLSearchParams(location.searchStr))
        : undefined;
      await Promise.all([
        preloadState,
        nav.preloadConversationMedia(landing?.initialView?.history?.messages),
        new Promise<void>((resolve) => {
          const timer = setTimeout(resolve, 1_000);
          void directs.finally(() => {
            clearTimeout(timer);
            resolve();
          });
        }),
      ]);
      return { initialAccount: account, initialSpaceList, initialDirects, ...landing, entrySearch: location.searchStr };
    },
  },
  component: SpacesPage,
});

function SpacesPage() {
  const { entrySearch, ...initial } = Route.useLoaderData();
  const search = useLocation({ select: (location) => location.searchStr });
  // A default-entry preload cannot override an explicit link to another room.
  return (
    <Spaces
      {...(entrySearch === search
        ? initial
        : {
            initialAccount: initial.initialAccount,
            initialSpaceList: initial.initialSpaceList,
            initialDirects: initial.initialDirects,
          })}
    />
  );
}
