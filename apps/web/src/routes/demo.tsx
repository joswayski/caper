import { createFileRoute } from "@tanstack/react-router";
import Spaces from "../spaces/Spaces";
import SpacesLoading from "../spaces/SpacesLoading";
import "../demo/demo.css";

/**
 * The homepage's live demo: the real app against an in-browser demo server
 * (src/demo), shown in a frame on the homepage. Fictional people only.
 */
export const Route = createFileRoute("/demo")({
  ssr: false,
  head: () => ({ meta: [{ name: "robots", content: "noindex" }, { title: "Caper demo" }] }),
  pendingComponent: SpacesLoading,
  pendingMs: 0,
  gcTime: 0,
  loader: async () => {
    const { installDemo } = await import("../demo/install");
    installDemo();
    const { getAccount } = await import("../account/client");
    const { listSpaces, listDirectConversations } = await import("../spaces/client");
    const [initialAccount, initialSpaceList, directs] = await Promise.all([
      getAccount(),
      listSpaces(),
      listDirectConversations(),
    ]);
    return { initialAccount: initialAccount!, initialSpaceList, initialDirects: directs.conversations };
  },
  component: DemoPage,
});

function DemoPage() {
  return <Spaces {...Route.useLoaderData()} />;
}
