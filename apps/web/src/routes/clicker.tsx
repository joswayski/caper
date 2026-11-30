import { createFileRoute } from "@tanstack/react-router";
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
  component: CaperClickerPage,
});
