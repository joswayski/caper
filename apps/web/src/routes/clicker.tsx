import { createFileRoute } from "@tanstack/react-router";
import { getRememberedAccount } from "../account/client";
import { getInitialAccount } from "../account/server";
import CaperClickerPage from "../pages/CaperClicker";

export const Route = createFileRoute("/clicker")({
  head: () => ({
    meta: [
      { title: "Caper Clicker — Caper" },
      { name: "description", content: "Squish the Caper, unlock brine upgrades, and harvest capers." },
      { property: "og:url", content: "https://caper.chat/clicker" },
      { property: "og:title", content: "Caper Clicker" },
      { property: "og:description", content: "Squish the Caper, unlock brine upgrades, and harvest capers." },
    ],
  }),
  // Render the header's account links on the server, so they don't push Stats and Sound aside after hydration.
  loader: async () => ({
    account: (typeof window === "undefined" ? undefined : getRememberedAccount()) ?? (await getInitialAccount()),
  }),
  component: ClickerRoute,
});

function ClickerRoute() {
  return <CaperClickerPage account={Route.useLoaderData().account} />;
}
