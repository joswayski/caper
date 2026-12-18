import { Link, createFileRoute, notFound } from "@tanstack/react-router";
import { Loader2, Play } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { CopyButton, DocsArticle, DocsSectionHeading, type TocItem } from "../docs/DocsShell";
import { buildCurlExample, buildEndpointPath, getApiEndpointNeighbors, type ApiEndpointDoc } from "../docs/api";

interface LiveResult {
  status: number;
  statusText: string;
  durationMs: number;
  cacheControl: string | null;
  contentType: string | null;
  body: string;
  ok: boolean;
}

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
    values[param.name] = param.required && param.example ? param.example : "";
  }
  return values;
}

export const Route = createFileRoute("/docs/api/$endpoint")({
  // The loader stays in the app's entry chunk, so it loads the API spec on demand instead of on every page.
  loader: async ({ params }) => {
    const { getApiEndpointBySlug } = await import("../docs/api");
    const endpoint = getApiEndpointBySlug(params.endpoint);
    if (!endpoint) throw notFound();
    return endpoint;
  },
  head: ({ loaderData }) => {
    if (!loaderData) {
      return { meta: [{ title: "API — Caper Docs" }] };
    }
    const url = `https://caper.chat/docs/api/${loaderData.slug}`;
    const title = `${loaderData.label} (${loaderData.method} ${loaderData.path}) — Caper API`;
    const description = loaderData.description || loaderData.summary;
    return {
      meta: [
        { title },
        { name: "description", content: description },
        { property: "og:url", content: url },
        { property: "og:title", content: title },
        { property: "og:description", content: description },
      ],
      links: [{ rel: "canonical", href: url }],
    };
  },
  component: ApiEndpointPage,
});

function ApiEndpointPage() {
  const endpoint = Route.useLoaderData();
  const { previous, next } = getApiEndpointNeighbors(endpoint.slug);
  const [paramValues, setParamValues] = useState<Record<string, string>>(() => initialParamValues(endpoint));
  const [loading, setLoading] = useState(false);
  const [live, setLive] = useState<LiveResult | null>(null);
  const [liveError, setLiveError] = useState<string | null>(null);

  useEffect(() => {
    setParamValues(initialParamValues(endpoint));
    setLive(null);
    setLiveError(null);
    setLoading(false);
  }, [endpoint]);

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

  const toc = useMemo<TocItem[]>(() => {
    const items: TocItem[] = [{ id: "request", label: "Request" }];
    if (hasParams) items.push({ id: "parameters", label: "Parameters" });
    if (endpoint.exampleBody) items.push({ id: "example", label: "Example response" });
    if (endpoint.fields.length > 0) items.push({ id: "fields", label: "Response fields" });
    items.push({ id: "responses", label: "Status codes" });
    return items;
  }, [endpoint.exampleBody, endpoint.fields.length, hasParams]);

  const runLiveRequest = async () => {
    setLoading(true);
    setLiveError(null);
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

  return (
    <DocsArticle
      toc={toc}
      previous={
        previous ? { to: `/docs/api/${previous.slug}`, label: previous.label } : { to: "/docs/api", label: "API" }
      }
      next={next ? { to: `/docs/api/${next.slug}`, label: next.label } : undefined}
    >
      <p className="docs-breadcrumb">
        <Link to="/docs">Docs</Link>
        <span aria-hidden="true">/</span>
        <Link to="/docs/api">API</Link>
        <span aria-hidden="true">/</span>
        <span className="docs-breadcrumb-current">{endpoint.label}</span>
      </p>

      <div className="docs-api-page-head" data-tone={endpoint.tone}>
        <span className="docs-api-group-pill">
          <span className="docs-api-tone-dot" aria-hidden="true" />
          <span>{endpoint.tag}</span>
        </span>
        <span className="docs-api-cache">{endpoint.cacheLabel}</span>
      </div>

      <h1 className="docs-title">{endpoint.label}</h1>
      <p className="docs-lead">{endpoint.description || endpoint.summary}</p>

      <section className="docs-section" id="request">
        <DocsSectionHeading id="request">Request</DocsSectionHeading>
        <div className="docs-code-card" data-tone={endpoint.tone}>
          <div className="docs-code-header">
            <span className="docs-endpoint-line">
              <span className="docs-api-dir-method">{endpoint.method}</span>
              <span className="docs-api-path">{formatPathSegments(endpoint.path)}</span>
            </span>
            <div className="docs-api-card-actions">
              <CopyButton text={curlCommand} label="Copy curl" />
              <button
                type="button"
                className="docs-api-try-btn"
                onClick={() => void runLiveRequest()}
                disabled={loading}
              >
                {loading ? (
                  <Loader2 size={13} className="docs-spin" aria-hidden="true" />
                ) : (
                  <Play size={12} aria-hidden="true" />
                )}
                <span>{loading ? "Running" : "Run live"}</span>
              </button>
            </div>
          </div>

          {hasParams && (
            <form
              className="docs-api-runner docs-api-runner-inline"
              onSubmit={(event) => {
                event.preventDefault();
                void runLiveRequest();
              }}
            >
              <div className="docs-api-runner-grid">
                {endpoint.parameters.map((param) => {
                  const inputId = `${endpoint.slug}-param-${param.name}`;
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
            </form>
          )}

          <pre className="docs-pre">
            <code>{curlCommand}</code>
          </pre>
        </div>

        {(loading || live || liveError) && (
          <div className="docs-api-code-wrap docs-api-live-box">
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
      </section>

      {hasParams && (
        <section className="docs-section" id="parameters">
          <DocsSectionHeading id="parameters">Parameters</DocsSectionHeading>
          <div className="docs-table-card">
            <table className="docs-table">
              <thead>
                <tr>
                  <th style={{ width: "26%" }}>Parameter</th>
                  <th style={{ width: "22%" }}>Type</th>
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
        </section>
      )}

      {endpoint.exampleBody && (
        <section className="docs-section" id="example">
          <DocsSectionHeading id="example">Example response</DocsSectionHeading>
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
        </section>
      )}

      {endpoint.fields.length > 0 && (
        <section className="docs-section" id="fields">
          <DocsSectionHeading id="fields">Response fields</DocsSectionHeading>
          <div className="docs-table-card">
            <table className="docs-table">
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
        </section>
      )}

      <section className="docs-section" id="responses">
        <DocsSectionHeading id="responses">Status codes</DocsSectionHeading>
        <div className="docs-table-card">
          <table className="docs-table">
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
      </section>
    </DocsArticle>
  );
}
