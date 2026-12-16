import assert from "node:assert/strict";
import { describe, it } from "vitest";
import {
  apiEndpoints,
  apiSections,
  buildCurlExample,
  buildEndpointPath,
  buildSiteLlmsTxt,
  buildSitemapXml,
  filterApiSections,
  formatCacheLabel,
  getApiEndpointBySlug,
  getApiEndpointNeighbors,
  openApiSpec,
  orderedApiEndpoints,
} from "../docs/api";

describe("API docs catalog", () => {
  it("loads OpenAPI 3.1 routes grouped into color-coded sections with unique slugs", () => {
    assert.equal(openApiSpec.openapi, "3.1.0");
    assert.ok(apiEndpoints.length >= 10);
    assert.equal(orderedApiEndpoints.length, apiEndpoints.length);

    const slugs = new Set(orderedApiEndpoints.map((endpoint) => endpoint.slug));
    assert.equal(slugs.size, orderedApiEndpoints.length);

    assert.equal(getApiEndpointBySlug("limits")?.path, "/api/limits");
    assert.equal(getApiEndpointBySlug("stats")?.path, "/api/stats");
    assert.equal(getApiEndpointBySlug("invites")?.path, "/api/invites/{code}");
    assert.equal(getApiEndpointBySlug("missing-endpoint"), undefined);

    const first = orderedApiEndpoints[0];
    const second = orderedApiEndpoints[1];
    assert.equal(getApiEndpointNeighbors(first.slug).previous, undefined);
    assert.equal(getApiEndpointNeighbors(first.slug).next?.slug, second.slug);
    assert.equal(getApiEndpointNeighbors(second.slug).previous?.slug, first.slug);

    assert.ok(apiSections.some((section) => section.tone === "discovery"));
    assert.ok(apiSections.some((section) => section.tone === "platform"));
    assert.ok(apiSections.some((section) => section.tone === "invites"));
    assert.ok(apiSections.some((section) => section.tone === "releases"));
  });

  it("formats cache labels and builds curl/path examples with parameters", () => {
    assert.equal(formatCacheLabel("no-store"), "No cache");
    assert.equal(formatCacheLabel("public, max-age=300"), "Cached 5 min");
    assert.equal(formatCacheLabel("public, max-age=60"), "Cached 1 min");

    const invite = getApiEndpointBySlug("invites");
    assert.ok(invite);
    assert.equal(buildEndpointPath(invite.path, invite.parameters, { code: "caper" }), "/api/invites/caper");
    assert.equal(
      buildCurlExample(invite.path, invite.parameters, { code: "my space" }),
      'curl -s "https://caper.chat/api/invites/my%20space"',
    );

    const whatsNew = getApiEndpointBySlug("whats-new");
    assert.ok(whatsNew);
    assert.ok(whatsNew.curlExample.includes("platform=web"));
    assert.ok(whatsNew.curlExample.includes("revision="));

    const health = getApiEndpointBySlug("health");
    assert.ok(health);
    assert.equal(health.curlExample, 'curl -i "https://caper.chat/api/health"');
  });

  it("filters endpoints across paths, labels, summaries, parameters, and response fields", () => {
    const byField = filterApiSections(apiSections, "caperSquishes");
    assert.equal(byField.length, 1);
    assert.equal(byField[0].endpoints[0].path, "/api/stats");

    const byParam = filterApiSections(apiSections, "revision");
    assert.equal(byParam.length, 1);
    assert.equal(byParam[0].endpoints[0].path, "/api/whats-new");

    const none = filterApiSections(apiSections, "does-not-exist-xyz");
    assert.equal(none.length, 0);
  });

  it("builds llms.txt and sitemap.xml linking directly to every endpoint page", () => {
    const text = buildSiteLlmsTxt();
    assert.ok(text.startsWith("# Caper\n"));
    assert.ok(text.includes("https://caper.chat/docs/api"));
    assert.ok(text.includes("https://caper.chat/api/openapi.json"));
    assert.ok(text.includes("https://caper.chat/terms"));

    const sitemap = buildSitemapXml();
    assert.ok(sitemap.includes("<loc>https://caper.chat/docs/api</loc>"));
    for (const endpoint of orderedApiEndpoints) {
      assert.ok(
        text.includes(`https://caper.chat/docs/api/${endpoint.slug}`),
        `missing /docs/api/${endpoint.slug} in llms.txt`,
      );
      assert.ok(
        sitemap.includes(`<loc>https://caper.chat/docs/api/${endpoint.slug}</loc>`),
        `missing /docs/api/${endpoint.slug} in sitemap.xml`,
      );
    }
  });
});
