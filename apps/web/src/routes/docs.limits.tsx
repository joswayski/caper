import { Link, createFileRoute } from "@tanstack/react-router";
import { createServerFn } from "@tanstack/react-start";
import { getRequest, setResponseHeader } from "@tanstack/react-start/server";
import { Search } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { CopyButton, DocsArticle, DocsSectionHeading, type TocItem } from "../docs/DocsShell";
import {
  buildLimitsPayload,
  filterLimitSections,
  limitsSpec,
  resolveLimitSections,
  type LiveLimitsResponse,
} from "../docs/limits";

const LIMITS_TIMEOUT_MS = 2_500;
const CURL_EXAMPLE = "curl -s https://caper.chat/api/limits";

const getLiveLimits = createServerFn({ method: "GET" }).handler(async (): Promise<LiveLimitsResponse | null> => {
  const request = getRequest();
  const origin = process.env.CAPER_API_ORIGIN || (import.meta.env.DEV ? new URL(request.url).origin : undefined);
  if (!origin) return null;
  const response = await fetch(new URL("/api/limits", origin), {
    redirect: "error",
    signal: AbortSignal.any([request.signal, AbortSignal.timeout(LIMITS_TIMEOUT_MS)]),
  }).catch(() => null);
  if (!response?.ok) return null;
  const payload = (await response.json().catch(() => null)) as LiveLimitsResponse | null;
  if (payload && typeof payload === "object" && payload.values && typeof payload.values === "object") {
    setResponseHeader("Cache-Control", "public, max-age=300");
    return payload;
  }
  return null;
});

export const Route = createFileRoute("/docs/limits")({
  loader: () => getLiveLimits(),
  head: () => ({
    meta: [
      { title: "Limits & quotas — Caper Docs" },
      {
        name: "description",
        content:
          "Current limits across Caper: message lengths, file uploads, storage quotas, profile pictures, voice calls, spaces, channels, and invites.",
      },
      { property: "og:url", content: "https://caper.chat/docs/limits" },
      { property: "og:title", content: "Limits & quotas — Caper Docs" },
      {
        property: "og:description",
        content:
          "Current limits across Caper: message lengths, file uploads, storage quotas, profile pictures, voice calls, spaces, channels, and invites.",
      },
    ],
  }),
  component: LimitsDocs,
});

function LimitsDocs() {
  const live = Route.useLoaderData();
  const [query, setQuery] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);

  const sections = useMemo(() => resolveLimitSections(live), [live]);
  const filtered = useMemo(() => filterLimitSections(sections, query), [sections, query]);
  const totalCount = useMemo(() => sections.reduce((sum, section) => sum + section.limits.length, 0), [sections]);
  const visibleCount = useMemo(() => filtered.reduce((sum, section) => sum + section.limits.length, 0), [filtered]);
  const jsonPreview = useMemo(() => JSON.stringify(buildLimitsPayload(sections), null, 2), [sections]);

  const toc = useMemo<TocItem[]>(
    () => [
      ...filtered.map((section) => ({ id: section.id, label: section.title })),
      { id: "endpoint", label: "JSON endpoint" },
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
      previous={{ to: "/docs", label: "Overview" }}
      next={{ to: "/docs/permissions", label: "Permissions" }}
    >
      <p className="docs-breadcrumb">
        <Link to="/docs">Docs</Link>
        <span aria-hidden="true">/</span>
        <span className="docs-breadcrumb-current">Limits &amp; quotas</span>
      </p>

      <h1 className="docs-title">Limits &amp; quotas</h1>
      <p className="docs-lead">
        Current bounds enforced by the Caper API across messages, uploads, voice calls, spaces, and profiles. Stable
        keys shown beneath each item match the public JSON payload and will carry directly into future API tooling.
      </p>

      <div className="docs-meta-row">
        <span className={`docs-pill ${live ? "docs-pill-live" : ""}`}>
          {live && <span className="docs-live-dot" aria-hidden="true" />}
          {live ? "Synced with live API" : "Default specification"}
        </span>
        <a className="docs-pill docs-pill-mono" href="#endpoint">
          GET /api/limits
        </a>
        <span className="docs-pill">Schema v{limitsSpec.schemaVersion}</span>
        <span className="docs-pill">{totalCount} documented limits</span>
      </div>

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
          placeholder="Filter limits by name, key, or value (e.g. avatar, 5 GiB, voice)..."
          aria-label="Filter documented limits"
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
          <p>No limits matched “{query}”.</p>
          <button type="button" className="docs-copy-btn" onClick={() => setQuery("")}>
            Reset filter
          </button>
        </div>
      ) : (
        filtered.map((section) => (
          <section className="docs-section" id={section.id} key={section.id}>
            <DocsSectionHeading id={section.id}>{section.title}</DocsSectionHeading>
            <p className="docs-section-desc">{section.description}</p>
            <div className="docs-table-card">
              <table className="docs-table">
                <thead>
                  <tr>
                    <th style={{ width: "36%" }}>Limit</th>
                    <th style={{ width: "22%" }}>Value</th>
                    <th>Details</th>
                  </tr>
                </thead>
                <tbody>
                  {section.limits.map((item) => (
                    <tr key={item.key}>
                      <td>
                        <div className="docs-limit-name">{item.label}</div>
                        <code className="docs-limit-key">{item.key}</code>
                      </td>
                      <td className="docs-limit-value-cell">
                        <div className="docs-limit-value">
                          <span>{item.formattedValue}</span>
                          {item.configurable && (
                            <span
                              className="docs-tag docs-tag-live"
                              title={
                                item.overridden
                                  ? "Live production value overrides the default"
                                  : "Configurable at runtime via API environment"
                              }
                            >
                              Live
                            </span>
                          )}
                        </div>
                        <span className="docs-limit-scope">{item.scope}</span>
                        {item.exactDetail && <span className="docs-limit-sub">{item.exactDetail}</span>}
                      </td>
                      <td>{item.note}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </section>
        ))
      )}

      <section className="docs-section" id="endpoint">
        <DocsSectionHeading id="endpoint">Machine-readable endpoint</DocsSectionHeading>
        <p className="docs-section-desc">
          Fetch the active limits directly as JSON without authentication. Runtime-configurable quotas reflect the
          serving deployment’s live configuration and are cached publicly for 5 minutes.
        </p>

        <div className="docs-code-card">
          <div className="docs-code-header">
            <span className="docs-endpoint-line">
              <span className="docs-method-get">GET</span>
              <span>/api/limits</span>
            </span>
            <div className="flex items-center gap-2">
              <CopyButton text={CURL_EXAMPLE} label="Copy curl" />
              <CopyButton text={jsonPreview} label="Copy JSON" />
            </div>
          </div>
          <pre className="docs-pre">
            <code>{jsonPreview}</code>
          </pre>
        </div>

        <div className="docs-callout">
          <strong>Always up to date:</strong> Fixed limits are checked against the API’s Rust constants on every test
          run via <code className="docs-inline-code">shared/limits/limits.json</code>, and runtime-configurable limits
          are read live from <code className="docs-inline-code">GET /api/limits</code>.
        </div>
      </section>
    </DocsArticle>
  );
}
