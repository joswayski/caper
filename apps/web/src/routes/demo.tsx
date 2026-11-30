import { useEffect } from "react";
import { createFileRoute } from "@tanstack/react-router";
import Spaces from "../spaces/Spaces";
import "../demo/demo.css";

/**
 * The homepage's live demo: the real app against an in-browser demo server
 * (src/demo), shown in a frame on the homepage. Fictional people only.
 */
export const Route = createFileRoute("/demo")({
  ssr: false,
  head: () => ({ meta: [{ name: "robots", content: "noindex" }, { title: "Caper demo" }] }),
  pendingComponent: DemoPending,
  pendingMs: 0,
  gcTime: 0,
  loader: async () => {
    const [{ installDemo }, { getAccount }, { listSpaces, listDirectConversations }, { prepareSpaceLanding }] =
      await Promise.all([
        import("../demo/install"),
        import("../account/client"),
        import("../spaces/client"),
        import("../spaces/navigation"),
      ]);
    installDemo();
    const [initialAccount, initialSpaceList, directs] = await Promise.all([
      getAccount(),
      listSpaces(),
      listDirectConversations(),
    ]);
    const landing = await prepareSpaceLanding(initialAccount!.id, initialSpaceList.spaces, new URLSearchParams());
    return {
      initialAccount: initialAccount!,
      initialSpaceList,
      initialDirects: directs.conversations,
      ...landing,
    };
  },
  component: DemoPage,
});

function DemoPending() {
  return <main className="demo-pending" aria-busy="true" />;
}

function DemoPage() {
  useEffect(() => {
    if (window.parent === window) return;
    let ready = false;
    let rafA = 0;
    let rafB = 0;
    let observer: MutationObserver | undefined;
    let fallback = 0;

    const notify = () => {
      window.parent.postMessage({ type: "caper-demo-ready" }, window.location.origin);
    };
    const markReady = () => {
      if (ready) return;
      ready = true;
      observer?.disconnect();
      window.clearTimeout(fallback);
      // Wait two frames so the freshly mounted conversation is painted before the parent reveals it.
      rafA = requestAnimationFrame(() => {
        rafB = requestAnimationFrame(notify);
      });
    };
    const hasPaintedRoom = () =>
      document.querySelector(".spaces-room:not(.spaces-loading)") !== null &&
      document.querySelector(".chat-message") !== null;

    const onMessage = (event: MessageEvent) => {
      if (event.origin !== window.location.origin) return;
      const data = event.data as { type?: unknown } | null;
      if (data?.type === "caper-demo-ping" && ready) notify();
    };
    window.addEventListener("message", onMessage);

    if (hasPaintedRoom()) {
      markReady();
    } else {
      observer = new MutationObserver(() => {
        if (hasPaintedRoom()) markReady();
      });
      observer.observe(document.body, { childList: true, subtree: true });
      // Never hold the homepage indefinitely if the timeline DOM changes shape.
      fallback = window.setTimeout(markReady, 450);
    }

    return () => {
      window.removeEventListener("message", onMessage);
      observer?.disconnect();
      window.clearTimeout(fallback);
      cancelAnimationFrame(rafA);
      cancelAnimationFrame(rafB);
    };
  }, []);

  return (
    <div className="demo-shell">
      <Spaces {...Route.useLoaderData()} />
    </div>
  );
}
