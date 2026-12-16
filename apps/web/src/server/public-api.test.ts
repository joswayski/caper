import assert from "node:assert/strict";
import { describe, it } from "vitest";
import {
  apiEndpoints,
  apiSections,
  buildCurlExample,
  buildEndpointPath,
  buildSiteLlmsTxt,
  filterApiSections,
  formatCacheLabel,
  openApiSpec,
} from "../docs/api";

describe("public API docs catalog", () => {
  it("loads OpenAPI 3.1 routes grouped into sections", () => {
    assert.equal(openApiSpec.openapi, "3.1.0");
    assert.ok(apiEndpoints.length >= 10);
    assert.ok(apiSections.some((section) => section.id === "discovery"));
    assert.ok(apiSections.some((section) => section.id === "platform"));
    assert.ok(apiEndpoints.some((endpoint) => endpoint.path === "/api"));
    assert.ok(apiEndpoints.some((endpoint) => endpoint.path === "/api/openapi.json"));
    assert.ok(apiEndpoints.some((endpoint) => endpoint.path === "/api/limits"));
    assert.ok(apiEndpoints.some((endpoint) => endpoint.path === "/api/stats"));
  });

  it("formats cache labels and builds curl/path examples with parameters", () => {
    assert.equal(formatCacheLabel("no-store"), "No cache");
    assert.equal(formatCacheLabel("public, max-age=300"), "Cached 5 min");
    assert.equal(formatCacheLabel("public, max-age=60"), "Cached 1 min");

    const invite = apiEndpoints.find((endpoint) => endpoint.path === "/api/invites/{code}");
    assert.ok(invite);
    assert.equal(buildEndpointPath(invite.path, invite.parameters, { code: "caper" }), "/api/invites/caper");
    assert.equal(
      buildCurlExample(invite.path, invite.parameters, { code: "my space" }),
      'curl -s "https://caper.chat/api/invites/my%20space"',
    );

    const whatsNew = apiEndpoints.find((endpoint) => endpoint.path === "/api/whats-new");
    assert.ok(whatsNew);
    assert.ok(whatsNew.curlExample.includes("platform=web"));
    assert.ok(whatsNew.curlExample.includes("revision="));

    const health = apiEndpoints.find((endpoint) => endpoint.path === "/api/health");
    assert.ok(health);
    assert.equal(health.curlExample, 'curl -i "https://caper.chat/api/health"');
  });

  it("filters endpoints across paths, summaries, parameters, and response fields", () => {
    const byField = filterApiSections(apiSections, "caperSquishes");
    assert.equal(byField.length, 1);
    assert.equal(byField[0].endpoints[0].path, "/api/stats");

    const byParam = filterApiSections(apiSections, "revision");
    assert.equal(byParam.length, 1);
    assert.equal(byParam[0].endpoints[0].path, "/api/whats-new");

    const none = filterApiSections(apiSections, "does-not-exist-xyz");
    assert.equal(none.length, 0);
  });

  it("builds a site-wide llms.txt pointing to docs, /api, and every public route", () => {
    const text = buildSiteLlmsTxt();
    assert.ok(text.startsWith("# Caper\n"));
    assert.ok(text.includes("https://caper.chat/docs/api"));
    assert.ok(text.includes("https://caper.chat/api/openapi.json"));
    assert.ok(text.includes("https://caper.chat/api/llms.txt"));
    for (const endpoint of apiEndpoints) {
      assert.ok(text.includes(`\`GET ${endpoint.path}\``), `missing ${endpoint.path} in llms.txt`);
    }
  });
});
