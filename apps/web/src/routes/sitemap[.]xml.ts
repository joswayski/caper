import { createFileRoute } from "@tanstack/react-router";
import { buildSitemapXml } from "../docs/api";

const SITEMAP_XML = buildSitemapXml();

export const Route = createFileRoute("/sitemap.xml")({
  server: {
    handlers: {
      GET: () =>
        new Response(SITEMAP_XML, {
          status: 200,
          headers: {
            "content-type": "application/xml; charset=utf-8",
            "cache-control": "public, max-age=300",
          },
        }),
    },
  },
});
