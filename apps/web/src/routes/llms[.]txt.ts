import { createFileRoute } from "@tanstack/react-router";
import { buildSiteLlmsTxt } from "../docs/api";

const LLMS_TXT = buildSiteLlmsTxt();

export const Route = createFileRoute("/llms.txt")({
  server: {
    handlers: {
      GET: () =>
        new Response(LLMS_TXT, {
          status: 200,
          headers: {
            "content-type": "text/plain; charset=utf-8",
            "cache-control": "public, max-age=300",
          },
        }),
    },
  },
});
