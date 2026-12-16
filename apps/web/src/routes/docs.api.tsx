import { Link, createFileRoute } from "@tanstack/react-router";
import { ArrowUpRight, Loader2, Play, Search, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { CopyButton, DocsArticle, DocsSectionHeading, type TocItem } from "../docs/DocsShell";
import {
  OPENAPI_BASE_URL,
  apiSections,
  buildCurlExample,
  buildEndpointPath,
  filterApiSections,
  type ApiEndpointDoc,
} from "../docs/api";

const DISCOVERY_CURL = `curl -s ${OPENAPI_BASE_URL}/api | jq`;
const MARKDOWN_CURL = `curl -s -H "Accept: text/markdown" ${OPENAPI_BASE_URL}/api`;

type DetailTab = "example" | "fields" | "responses" | "live";

interface LiveResult {
  status: number;
  statusText: string;
  durationMs: number;
  cacheControl: string | null;
  contentType: string | null;
  body: string;
  ok: boolean;
}

export const Route = createFileRoute("/docs/api")({
  head: () => ({
    meta: [
      { title: "Public API — Caper Docs" },
      {
        name: "description",
        content:
          "Unauthenticated read-only HTTP endpoints on Caper: limits, platform stats, invite previews, release highlights, app updates, and OpenAPI 3.1 schema.",
      },
      { property: "og:url", content: "https://caper.chat/docs/api" },
      { property: "og:title", content: "Public API — Caper Docs" },
      {
        property: "og:description",
        content:
          "Unauthenticated read-only HTTP endpoints on Caper: limits, platform stats, invite previews, release highlights, app updates, and OpenAPI 3.1 schema.",
      },
    ],
  }),
  component: ApiDocs,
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

function initialParamValues(endpoint: ApiEndpointDoc): Record<string, string> {
  const values: Record<string, string> = {};
  for (const param of endpoint.parameters) {
    if (param.required && param.example) {
      values[param.name] = param.example;
    } else {
      values[param.name] = "";
    }
  }
  return values;
}

function EndpointCard({ endpoint }: { endpoint: ApiEndpointDoc }) {
  const defaultTab: DetailTab = endpoint.exampleBody ? "example" : endpoint.fields.length > 0 ? "fields" : "responses";
  const [tab, setTab] = useState<DetailTab>(defaultTab);
  const [paramValues, setParamValues] = useState<Record<string, string>>(() => initialParamValues(endpoint));
  const [runnerOpen, setRunnerOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const [live, setLive] = useState<LiveResult | null>(null);
  const [liveError, setLiveError] = useState<string | null>(null);

  const hasParams = endpoint.parameters.length > 0;
  const activeValues = hasParams ? paramValues : undefined;
  const curlCommand = useMemo(
    () => buildCurlExample(endpoint.path, endpoint.parameters, activeValues),
    [endpoint.path, endpoint.parameters, activeValues],
  );
  const requestPath = useMemo(
    () => buildEndpointPath(endpoint.path, endpoint.parameters, activeValues),
    [endpoint.path, endpoint.parameters, activeValues],
  );

  const runLiveRequest = async () => {
    setLoading(true);
    setLiveError(null);
    setTab("live");
    const started = performance.now();
    try {
      const headers: Record<string, string> = {};
      if (endpoint.path === "/api") {
        const format = paramValues.format?.trim().toLowerCase();
        headers.Accept = format === "md" || format === "markdown" ? "text/markdown" : "application/json";
      } else {
        headers.Accept = "application/json, text/plain;q=0.9, */*;q=0.8";
      }
      const response = await fetch(requestPath, { headers });
      const durationMs = Math.max(1, Math.round(performance.now() - started));
      const contentType = response.headers.get("content-type");
      const cacheControl = response.headers.get("cache-control");
      const rawText = response.status === 204 ? "" : await response.text();
      let formattedBody = rawText;
      if (rawText && contentType?.includes("json")) {
        try {
          formattedBody = JSON.stringify(JSON.parse(rawText), null, 2);
        } catch {
          formattedBody = rawText;
        }
      }
      setLive({
        status: response.status,
        statusText: response.statusText,
        durationMs,
        cacheControl,
        contentType,
        body: formattedBody,
        ok: response.ok,
      });
    } catch {
      setLive(null);
      setLiveError("Request couldn’t reach the API. Try again or run the curl command.");
    } finally {
      setLoading(false);
    }
  };

  const onTryClick = () => {
    if (hasParams && !runnerOpen) {
      setRunnerOpen(true);
      return;
    }
    void runLiveRequest();
  };

  return (
    <div className="docs-api-card" id={endpoint.id}>
      <div className="docs-api-card-head">
        <div className="docs-api-card-title-row">
          <span className="docs-endpoint-line">
            <span className="docs-method-get">{endpoint.method}</span>
            <span className="docs-api-path">{formatPathSegments(endpoint.path)}</span>
          </span>
          <span className="docs-api-cache">{endpoint.cacheLabel}</span>
        </div>
        <div className="docs-api-card-actions">
          <CopyButton text={curlCommand} label="Copy curl" />
          <button
            type="button"
            className="docs-api-try-btn"
            onClick={onTryClick}
            disabled={loading}
            aria-label={`Try ${endpoint.method} ${endpoint.path}`}
          >
            {loading ? (
              <Loader2 size={13} className="docs-spin" aria-hidden="true" />
            ) : (
              <Play size={12} aria-hidden="true" />
            )}
            <span>{loading ? "Running" : hasParams && !runnerOpen ? "Try" : "Run"}</span>
          </button>
        </div>
      </div>

      <div className="docs-api-card-body">
        <p className="docs-api-summary">{endpoint.summary}</p>
        {endpoint.description && <p className="docs-api-desc">{endpoint.description}</p>}

        {hasParams && (
          <div className="docs-api-params">
            <table className="docs-table docs-api-subtable">
              <thead>
                <tr>
                  <th style={{ width: "26%" }}>Parameter</th>
                  <th style={{ width: "20%" }}>Type</th>
                  <th>Details</th>
                </tr>
              </thead>
              <tbody>
                {endpoint.parameters.map((param) => (
                  <tr key={param.name}>
                    <td>
                      <code className="docs-inline-code">{param.name}</code>
                      <span className="docs-api-param-meta">
                        {param.location}
                        {param.required ? " · required" : " · optional"}
                      </span>
                    </td>
                    <td>
                      <span className="docs-api-type">{param.type}</span>
                    </td>
                    <td>{param.description}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}

        {hasParams && runnerOpen && (
          <form
            className="docs-api-runner"
            onSubmit={(event) => {
              event.preventDefault();
              void runLiveRequest();
            }}
          >
            <div className="docs-api-runner-grid">
              {endpoint.parameters.map((param) => {
                const inputId = `${endpoint.id}-param-${param.name}`;
                return (
                  <label className="docs-api-runner-field" htmlFor={inputId} key={param.name}>
                    <span className="docs-api-runner-label">
                      <code>{param.name}</code>
                      {param.required ? "" : " (optional)"}
                    </span>
                    {param.enumValues ? (
                      <select
                        id={inputId}
                        className="docs-api-runner-input"
                        value={paramValues[param.name] ?? ""}
                        onChange={(event) =>
                          setParamValues((current) => ({ ...current, [param.name]: event.target.value }))
                        }
                      >
                        {!param.required && <option value="">Default</option>}
                        {param.enumValues.map((option) => (
                          <option value={option} key={option}>
                            {option}
                          </option>
                        ))}
                      </select>
                    ) : (
                      <input
                        id={inputId}
                        type="text"
                        className="docs-api-runner-input"
                        value={paramValues[param.name] ?? ""}
                        placeholder={param.example ?? param.name}
                        onChange={(event) =>
                          setParamValues((current) => ({ ...current, [param.name]: event.target.value }))
                        }
                      />
                    )}
                  </label>
                );
              })}
            </div>
            <div className="docs-api-runner-footer">
              <code className="docs-api-runner-url">{requestPath}</code>
              <div className="docs-api-runner-buttons">
                <button type="submit" className="docs-api-run-submit" disabled={loading}>
                  {loading ? "Sending..." : "Send request"}
                </button>
                <button
                  type="button"
                  className="docs-copy-btn"
                  onClick={() => setRunnerOpen(false)}
                  aria-label="Hide parameter inputs"
                >
                  <X size={13} aria-hidden="true" />
                  <span>Hide</span>
                </button>
              </div>
            </div>
          </form>
        )}

        <div className="docs-api-tabs-bar" role="tablist" aria-label={`${endpoint.path} details`}>
          {endpoint.exampleBody && (
            <button
              type="button"
              role="tab"
              aria-selected={tab === "example"}
              className="docs-api-tab"
              data-active={tab === "example"}
              onClick={() => setTab("example")}
            >
              Example ({endpoint.exampleStatus})
            </button>
          )}
          {endpoint.fields.length > 0 && (
            <button
              type="button"
              role="tab"
              aria-selected={tab === "fields"}
              className="docs-api-tab"
              data-active={tab === "fields"}
              onClick={() => setTab("fields")}
            >
              Fields ({endpoint.fields.length})
            </button>
          )}
          <button
            type="button"
            role="tab"
            aria-selected={tab === "responses"}
            className="docs-api-tab"
            data-active={tab === "responses"}
            onClick={() => setTab("responses")}
          >
            Responses
          </button>
          {(live || liveError || loading) && (
            <button
              type="button"
              role="tab"
              aria-selected={tab === "live"}
              className="docs-api-tab"
              data-active={tab === "live"}
              onClick={() => setTab("live")}
            >
              Live{live ? ` (${live.status})` : ""}
            </button>
          )}
        </div>

        <div className="docs-api-panel">
          {tab === "example" && endpoint.exampleBody && (
            <div className="docs-api-code-wrap">
              <div className="docs-api-code-meta">
                <span>
                  {endpoint.exampleStatus}
                  {endpoint.exampleContentType ? ` · ${endpoint.exampleContentType}` : ""}
                </span>
                <CopyButton text={endpoint.exampleBody} label="Copy" />
              </div>
              <pre className="docs-pre docs-api-pre">
                <code>{endpoint.exampleBody}</code>
              </pre>
            </div>
          )}

          {tab === "fields" && endpoint.fields.length > 0 && (
            <div className="docs-api-fields-wrap">
              <table className="docs-table docs-api-subtable">
                <thead>
                  <tr>
                    <th style={{ width: "36%" }}>Field</th>
                    <th style={{ width: "26%" }}>Type</th>
                    <th>Notes</th>
                  </tr>
                </thead>
                <tbody>
                  {endpoint.fields.map((field) => (
                    <tr key={field.name}>
                      <td>
                        <code className="docs-limit-key docs-api-field-key">{field.name}</code>
                      </td>
                      <td>
                        <span className="docs-api-type">{field.type}</span>
                      </td>
                      <td>{field.description ?? (field.required ? "Always returned" : "Included when set")}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}

          {tab === "responses" && (
            <div className="docs-api-fields-wrap">
              <table className="docs-table docs-api-subtable">
                <thead>
                  <tr>
                    <th style={{ width: "16%" }}>Status</th>
                    <th style={{ width: "28%" }}>Content-Type</th>
                    <th>Meaning</th>
                  </tr>
                </thead>
                <tbody>
                  {endpoint.responses.map((response) => (
                    <tr key={response.status}>
                      <td>
                        <code className="docs-inline-code">{response.status}</code>
                      </td>
                      <td>
                        <span className="docs-api-type">{response.contentType ?? "Empty body"}</span>
                      </td>
                      <td>{response.description}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}

          {tab === "live" && (
            <div className="docs-api-code-wrap">
              {loading && <p className="docs-api-live-state">Fetching {requestPath}...</p>}
              {!loading && liveError && <p className="docs-api-live-error">{liveError}</p>}
              {!loading && live && (
                <>
                  <div className="docs-api-code-meta">
                    <span className={live.ok ? "docs-api-status-ok" : "docs-api-status-err"}>
                      {live.status} {live.statusText || (live.ok ? "OK" : "Error")} · {live.durationMs} ms
                      {live.cacheControl ? ` · ${live.cacheControl}` : ""}
                    </span>
                    {live.body && <CopyButton text={live.body} label="Copy response" />}
                  </div>
                  <pre className="docs-pre docs-api-pre">
                    <code>{live.body || "(Empty response body)"}</code>
                  </pre>
                </>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

function ApiDocs() {
  const [query, setQuery] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);

  const filtered = useMemo(() => filterApiSections(apiSections, query), [query]);
  const totalCount = useMemo(() => apiSections.reduce((sum, section) => sum + section.endpoints.length, 0), []);
  const visibleCount = useMemo(() => filtered.reduce((sum, section) => sum + section.endpoints.length, 0), [filtered]);

  const toc = useMemo<TocItem[]>(
    () => [
      { id: "machine-readable", label: "For agents & tools" },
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
    <DocsArticle toc={toc} previous={{ to: "/docs/permissions", label: "Permissions" }}>
      <p className="docs-breadcrumb">
        <Link to="/docs">Docs</Link>
        <span aria-hidden="true">/</span>
        <span className="docs-breadcrumb-current">Public API</span>
      </p>

      <h1 className="docs-title">Public API</h1>
      <p className="docs-lead">
        Read-only HTTP endpoints you can call without signing in. Responses are JSON unless noted. Account, messaging,
        and bot APIs are not public yet.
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
            <span className="docs-api-resource-desc">Plain-text summary of docs and public routes</span>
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
          aria-label="Filter public API endpoints"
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
        filtered.map((section) => (
          <section className="docs-section" id={section.id} key={section.id}>
            <DocsSectionHeading id={section.id}>{section.title}</DocsSectionHeading>
            {section.description && <p className="docs-section-desc">{section.description}</p>}
            <div className="docs-api-list">
              {section.endpoints.map((endpoint) => (
                <EndpointCard endpoint={endpoint} key={endpoint.path} />
              ))}
            </div>
          </section>
        ))
      )}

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
