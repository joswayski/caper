import { Link, createFileRoute } from "@tanstack/react-router";
import { ArrowRight, ArrowUpRight, Search } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { CopyButton, DocsArticle, DocsSectionHeading, type TocItem } from "../docs/DocsShell";
import { OPENAPI_BASE_URL, apiSections, filterApiSections, orderedApiEndpoints } from "../docs/api";

const DISCOVERY_CURL = `curl -s ${OPENAPI_BASE_URL}/api | jq`;
const MARKDOWN_CURL = `curl -s -H "Accept: text/markdown" ${OPENAPI_BASE_URL}/api`;

export const Route = createFileRoute("/docs/api/")({
  head: () => ({
    meta: [
      { title: "API — Caper Docs" },
      {
        name: "description",
        content:
          "Unauthenticated read-only HTTP endpoints on Caper: limits, platform stats, invite previews, release highlights, app updates, and OpenAPI 3.1 schema.",
      },
      { property: "og:url", content: "https://caper.chat/docs/api" },
      { property: "og:title", content: "API — Caper Docs" },
      {
        property: "og:description",
        content:
          "Unauthenticated read-only HTTP endpoints on Caper: limits, platform stats, invite previews, release highlights, app updates, and OpenAPI 3.1 schema.",
      },
    ],
    links: [{ rel: "canonical", href: "https://caper.chat/docs/api" }],
  }),
  component: ApiOverview,
});

function formatPathSegments(path: string) {
  return path.split(/(\{[^}]+\})/gu).map((part, index) => {
    if (part.startsWith("{") && part.endsWith("}")) {
      return (
        <span className="docs-api-param-token" key={`${part}-${index}`}>
          {part}
        </span>
      );
    }
    return <span key={`${part}-${index}`}>{part}</span>;
  });
}

function ApiOverview() {
  const [query, setQuery] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);

  const filtered = useMemo(() => filterApiSections(apiSections, query), [query]);
  const totalCount = orderedApiEndpoints.length;
  const visibleCount = useMemo(() => filtered.reduce((sum, section) => sum + section.endpoints.length, 0), [filtered]);
  const firstEndpoint = orderedApiEndpoints[0];

  const toc = useMemo<TocItem[]>(
    () => [
      { id: "machine-readable", label: "For agents & tools" },
      { id: "endpoints", label: "Endpoints" },
      ...filtered.map((section) => ({ id: section.id, label: section.title })),
      { id: "conventions", label: "Conventions" },
    ],
    [filtered],
  );

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "/" || event.metaKey || event.ctrlKey || event.altKey) return;
      const target = event.target as HTMLElement | null;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable)) return;
      event.preventDefault();
      inputRef.current?.focus();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  return (
    <DocsArticle
      toc={toc}
      previous={{ to: "/docs/permissions", label: "Permissions" }}
      next={firstEndpoint ? { to: `/docs/api/${firstEndpoint.slug}`, label: firstEndpoint.label } : undefined}
    >
      <p className="docs-breadcrumb">
        <Link to="/docs">Docs</Link>
        <span aria-hidden="true">/</span>
        <span className="docs-breadcrumb-current">API</span>
      </p>

      <h1 className="docs-title">API</h1>
      <p className="docs-lead">
        Read-only HTTP endpoints you can call without signing in. Pick an endpoint in the sidebar or below to inspect
        fields, copy curl commands, and run live requests. Account, messaging, and bot APIs are not public yet.
      </p>

      <section className="docs-section" id="machine-readable">
        <DocsSectionHeading id="machine-readable">For agents &amp; tools</DocsSectionHeading>
        <p className="docs-section-desc">
          Opening <code className="docs-inline-code">/api</code> in a browser brings you here. Scripts and AI agents
          calling the same URL receive JSON by default, or Markdown with{" "}
          <code className="docs-inline-code">Accept: text/markdown</code>.
        </p>

        <div className="docs-api-resources">
          <a className="docs-api-resource" href="/api?format=json" target="_blank" rel="noreferrer">
            <span className="docs-api-resource-head">
              <code className="docs-inline-code">/api</code>
              <ArrowUpRight size={14} aria-hidden="true" />
            </span>
            <span className="docs-api-resource-desc">Compact JSON or Markdown endpoint index</span>
          </a>

          <a className="docs-api-resource" href="/api/openapi.json" target="_blank" rel="noreferrer">
            <span className="docs-api-resource-head">
              <code className="docs-inline-code">/api/openapi.json</code>
              <ArrowUpRight size={14} aria-hidden="true" />
            </span>
            <span className="docs-api-resource-desc">OpenAPI 3.1 schema for clients and codegen</span>
          </a>

          <a className="docs-api-resource" href="/llms.txt" target="_blank" rel="noreferrer">
            <span className="docs-api-resource-head">
              <code className="docs-inline-code">/llms.txt</code>
              <ArrowUpRight size={14} aria-hidden="true" />
            </span>
            <span className="docs-api-resource-desc">Plain-text summary of docs and API routes</span>
          </a>
        </div>

        <div className="docs-code-card docs-api-quick-code">
          <div className="docs-code-header">
            <span className="docs-endpoint-line">
              <span className="docs-method-get">GET</span>
              <span>/api</span>
            </span>
            <div className="docs-api-card-actions">
              <CopyButton text={DISCOVERY_CURL} label="Copy JSON" />
              <CopyButton text={MARKDOWN_CURL} label="Copy Markdown" />
            </div>
          </div>
          <pre className="docs-pre">
            <code>{`${DISCOVERY_CURL}\n${MARKDOWN_CURL}`}</code>
          </pre>
        </div>
      </section>

      <section className="docs-section" id="endpoints">
        <DocsSectionHeading id="endpoints">Endpoints</DocsSectionHeading>
        <div className="docs-filter-wrap">
          <Search className="docs-filter-icon" aria-hidden="true" />
          <input
            ref={inputRef}
            type="text"
            className="docs-filter-input"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape" && query) setQuery("");
            }}
            placeholder="Filter endpoints by path, field, or topic (e.g. stats, invites, openapi, ios)..."
            aria-label="Filter API endpoints"
          />
          <span className="docs-filter-meta">
            {query ? (
              <>
                <span className="docs-kbd">
                  {visibleCount}/{totalCount}
                </span>
                <button type="button" className="docs-filter-clear" onClick={() => setQuery("")}>
                  Clear
                </button>
              </>
            ) : (
              <kbd className="docs-kbd" aria-hidden="true">
                /
              </kbd>
            )}
          </span>
        </div>

        {filtered.length === 0 ? (
          <div className="docs-empty">
            <p>No endpoints matched “{query}”.</p>
            <button type="button" className="docs-copy-btn" onClick={() => setQuery("")}>
              Reset filter
            </button>
          </div>
        ) : (
          <div className="docs-api-dir-groups">
            {filtered.map((section) => (
              <div className="docs-api-dir-group" data-tone={section.tone} id={section.id} key={section.id}>
                <div className="docs-api-dir-group-head">
                  <span className="docs-api-tone-dot" aria-hidden="true" />
                  <h3 className="docs-api-dir-group-title">
                    <a className="docs-section-anchor" href={`#${section.id}`}>
                      <span>{section.title}</span>
                    </a>
                  </h3>
                  {section.description && <span className="docs-api-dir-group-desc">{section.description}</span>}
                </div>
                <div className="docs-api-dir-list">
                  {section.endpoints.map((endpoint) => (
                    <Link
                      className="docs-api-dir-row"
                      to="/docs/api/$endpoint"
                      params={{ endpoint: endpoint.slug }}
                      key={endpoint.slug}
                    >
                      <div className="docs-api-dir-main">
                        <span className="docs-api-dir-method">{endpoint.method}</span>
                        <code className="docs-api-dir-path">{formatPathSegments(endpoint.path)}</code>
                        <span className="docs-api-dir-summary">{endpoint.summary}</span>
                      </div>
                      <div className="docs-api-dir-right">
                        <span className="docs-api-cache">{endpoint.cacheLabel}</span>
                        <ArrowRight size={14} className="docs-api-dir-arrow" aria-hidden="true" />
                      </div>
                    </Link>
                  ))}
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      <section className="docs-section" id="conventions">
        <DocsSectionHeading id="conventions">Conventions</DocsSectionHeading>
        <div className="docs-table-card">
          <table className="docs-table">
            <thead>
              <tr>
                <th style={{ width: "26%" }}>Topic</th>
                <th>Behavior</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <td>
                  <div className="docs-limit-name">Base URLs</div>
                </td>
                <td>
                  Both <code className="docs-inline-code">https://caper.chat</code> and{" "}
                  <code className="docs-inline-code">https://api.caper.chat</code> serve the same routes.
                </td>
              </tr>
              <tr>
                <td>
                  <div className="docs-limit-name">Errors</div>
                </td>
                <td>
                  Non-2xx responses return JSON with an <code className="docs-inline-code">error</code> message and,
                  when relevant, a <code className="docs-inline-code">code</code> or{" "}
                  <code className="docs-inline-code">retryAfterSeconds</code>.
                </td>
              </tr>
              <tr>
                <td>
                  <div className="docs-limit-name">Caching</div>
                </td>
                <td>
                  Public metadata endpoints send <code className="docs-inline-code">Cache-Control: public</code> with a
                  1–5 minute max-age. Dynamic lookups like invite previews and health checks send{" "}
                  <code className="docs-inline-code">no-store</code>.
                </td>
              </tr>
              <tr>
                <td>
                  <div className="docs-limit-name">Browser callers</div>
                </td>
                <td>
                  Server-side scripts, CLI tools, and agents can call every route directly. Cross-origin browser{" "}
                  <code className="docs-inline-code">fetch()</code> is not enabled via CORS headers.
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>
    </DocsArticle>
  );
}
