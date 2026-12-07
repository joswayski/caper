import { Link, createFileRoute } from "@tanstack/react-router";
import { ArrowRight, Shield, SlidersHorizontal } from "lucide-react";
import { CopyButton, DocsArticle, DocsSectionHeading, type TocItem } from "../docs/DocsShell";
import { formatLimitValue, limitsSpec } from "../docs/limits";

const TOC: TocItem[] = [
  { id: "reference", label: "Reference guides" },
  { id: "highlights", label: "Common limits" },
  { id: "machine-readable", label: "Limits as JSON" },
];

const CURL_SNIPPET = "curl -s https://caper.chat/api/limits | jq";

function defaultValue(key: string): string {
  for (const section of limitsSpec.sections) {
    const found = section.limits.find((item) => item.key === key);
    if (found) return formatLimitValue(found.value, found.unit, found.min, found.configurable);
  }
  return "—";
}

export const Route = createFileRoute("/docs/")({
  head: () => ({
    meta: [
      { title: "Docs — Caper" },
      {
        name: "description",
        content: "Caper’s limits, quotas, and space permissions.",
      },
      { property: "og:url", content: "https://caper.chat/docs" },
      { property: "og:title", content: "Caper Documentation" },
      {
        property: "og:description",
        content: "Caper’s limits, quotas, and space permissions.",
      },
    ],
  }),
  component: DocsOverview,
});

function DocsOverview() {
  const highlights = [
    { value: defaultValue("messages.maxCharacters"), label: "Max message length" },
    { value: defaultValue("files.maxFileBytes"), label: "Largest photo or video" },
    { value: defaultValue("files.storageQuotaBytes"), label: "Storage per account" },
    { value: defaultValue("profiles.pictureMaxBytes"), label: "Largest profile picture" },
  ];

  return (
    <DocsArticle toc={TOC} next={{ to: "/docs/limits", label: "Limits & quotas" }}>
      <p className="docs-breadcrumb">
        <span className="docs-breadcrumb-current">Docs</span>
      </p>
      <h1 className="docs-title">Caper Documentation</h1>
      <p className="docs-lead">
        What Caper allows today: message and file limits, storage, and who can do what in a space.
      </p>

      <section className="docs-section" id="reference">
        <DocsSectionHeading id="reference">Reference guides</DocsSectionHeading>
        <div className="docs-cards">
          <Link className="docs-card" to="/docs/limits">
            <div className="docs-card-head">
              <span className="docs-card-icon">
                <SlidersHorizontal size={16} aria-hidden="true" />
              </span>
              <ArrowRight size={15} className="docs-sidebar-icon" aria-hidden="true" />
            </div>
            <h3 className="docs-card-title">Limits &amp; quotas</h3>
            <p className="docs-card-desc">
              Message length, attachments, storage, profile pictures, voice calls, spaces, channels, and invite links.
            </p>
          </Link>

          <Link className="docs-card" to="/docs/permissions">
            <div className="docs-card-head">
              <span className="docs-card-icon">
                <Shield size={16} aria-hidden="true" />
              </span>
              <ArrowRight size={15} className="docs-sidebar-icon" aria-hidden="true" />
            </div>
            <h3 className="docs-card-title">Permissions</h3>
            <p className="docs-card-desc">
              What each space and channel permission allows, and the built-in role templates.
            </p>
          </Link>
        </div>
      </section>

      <section className="docs-section" id="highlights">
        <DocsSectionHeading id="highlights">Common limits</DocsSectionHeading>
        <div className="docs-highlights">
          {highlights.map((item) => (
            <div className="docs-stat-tile" key={item.label}>
              <div className="docs-stat-value">{item.value}</div>
              <div className="docs-stat-label">{item.label}</div>
            </div>
          ))}
        </div>
      </section>

      <section className="docs-section" id="machine-readable">
        <DocsSectionHeading id="machine-readable">Limits as JSON</DocsSectionHeading>
        <p className="docs-section-desc">
          The current limits are also available as JSON at <code className="docs-inline-code">GET /api/limits</code>,
          without signing in.
        </p>
        <div className="docs-code-card">
          <div className="docs-code-header">
            <span className="docs-endpoint-line">
              <span className="docs-method-get">GET</span>
              <span>/api/limits</span>
            </span>
            <CopyButton text={CURL_SNIPPET} label="Copy curl" />
          </div>
          <pre className="docs-pre">
            <code>{CURL_SNIPPET}</code>
          </pre>
        </div>
      </section>
    </DocsArticle>
  );
}
