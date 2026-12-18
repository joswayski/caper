import { Link, createFileRoute } from "@tanstack/react-router";
import { CopyButton, DocsArticle, DocsSectionHeading, type TocItem } from "../docs/DocsShell";

const TOC: TocItem[] = [
  { id: "basics", label: "What Caper searches" },
  { id: "filters", label: "Filter operators" },
  { id: "has-values", label: "Media & content tags" },
  { id: "boolean", label: "Grouping, OR, and negation" },
  { id: "dates", label: "Date ranges" },
  { id: "typos", label: "Typo hints" },
  { id: "examples", label: "Examples" },
];

const FILTER_ROWS: ReadonlyArray<{ syntax: string; aliases?: string; desc: string }> = [
  {
    syntax: "from:@user",
    aliases: 'from:me, from:username, from:"Display Name"',
    desc: "Match messages sent by a person (or yourself with from:me). Supports groups like from:(ron OR leslie).",
  },
  {
    syntax: "in:#channel",
    aliases: "in:dms, in:@user, in:threads",
    desc: "Limit results to a channel, all direct messages, a specific DM, or threads.",
  },
  {
    syntax: "with:@user",
    aliases: "to:@user, to:me",
    desc: "Match messages in a direct message with someone, or messages mentioning you (to:me).",
  },
  {
    syntax: "mentions:@user",
    aliases: "mentions:me, mention:@user",
    desc: "Find messages that mention a person or yourself.",
  },
  {
    syntax: "has:type",
    aliases: "type:pdf, has:(image OR video)",
    desc: "Filter by attachment or content kind (see Media & content tags below).",
  },
  {
    syntax: "is:pinned",
    aliases: "is:unpinned, is:thread, pinned:true",
    desc: "Match pinned messages, unpinned messages, or thread replies.",
  },
  {
    syntax: "author:type",
    aliases: "author:user, author:guest, author:bot",
    desc: "Filter by account type.",
  },
  {
    syntax: "before:date",
    aliases: "before:2026-12-15, before:yesterday, before:january",
    desc: "Messages sent on or before a date, month, year, or relative window.",
  },
  {
    syntax: "after:date",
    aliases: "after:2026-11-01, after:7d, after:last-week",
    desc: "Messages sent on or after a date, month, year, or relative window.",
  },
  {
    syntax: "during:period",
    aliases: "during:2026-12, during:january, during:2026, on:today",
    desc: "Messages sent within a day, week, month, or year.",
  },
];

const HAS_ROWS: ReadonlyArray<{ value: string; aliases: string; desc: string }> = [
  { value: "has:image", aliases: "photo, photos, pic", desc: "Photos, screenshots, and images" },
  { value: "has:video", aliases: "videos", desc: "Uploaded video clips (matches visual frames and spoken audio)" },
  { value: "has:voice", aliases: "voicenote, transcript", desc: "Recorded voice notes and their transcripts" },
  { value: "has:audio", aliases: "sound", desc: "Uploaded audio files" },
  { value: "has:file", aliases: "pdf, doc, document, attachment", desc: "PDFs and file attachments" },
  { value: "has:gif", aliases: "gifs", desc: "GIFs and animated stickers" },
  { value: "has:emoji", aliases: "emojis", desc: "Messages with custom emoji reactions or uploads" },
  { value: "has:reaction", aliases: "reactions", desc: "Messages that have at least one reaction" },
  { value: "has:link", aliases: "url, links", desc: "Messages containing a web link" },
  { value: "has:embed", aliases: "embeds", desc: "Messages with unfurled link previews" },
  { value: "has:pin", aliases: "pinned", desc: "Pinned messages" },
];

const EXAMPLES: ReadonlyArray<{ label: string; query: string }> = [
  {
    label: "Messages from either of two people with a photo or video",
    query: "from:(ron OR leslie) has:(image OR video)",
  },
  {
    label: "Exact phrase plus required words and a wildcard prefix",
    query: '"quarterly budget" waffles AND bacon chees*',
  },
  {
    label: "Find spoken voice notes about waffles, excluding a channel",
    query: "has:voice (waffles OR bacon) -in:#city-hall",
  },
  {
    label: "Combine two separate filter branches with OR",
    query: "(from:ron has:voice) OR (from:leslie has:file)",
  },
  {
    label: "Your own messages with PDFs from the last week",
    query: "from:me type:pdf after:7d",
  },
  {
    label: "Direct messages with someone during January",
    query: "with:@alice during:january -has:gif",
  },
];

export const Route = createFileRoute("/docs/search")({
  head: () => ({
    meta: [
      { title: "Search & CaperQL — Caper Docs" },
      {
        name: "description",
        content: "CaperQL query syntax: filters, grouped OR expressions, negation, date ranges, and typo hints.",
      },
      { property: "og:url", content: "https://caper.chat/docs/search" },
      { property: "og:title", content: "Search & CaperQL — Caper Docs" },
      {
        property: "og:description",
        content: "CaperQL query syntax: filters, grouped OR expressions, negation, date ranges, and typo hints.",
      },
    ],
  }),
  component: SearchDocs,
});

function SearchDocs() {
  return (
    <DocsArticle
      toc={TOC}
      previous={{ to: "/docs/permissions", label: "Permissions" }}
      next={{ to: "/docs/api", label: "API" }}
    >
      <p className="docs-breadcrumb">
        <Link to="/docs">Docs</Link>
        <span aria-hidden="true">/</span>
        <span className="docs-breadcrumb-current">Search &amp; CaperQL</span>
      </p>

      <h1 className="docs-title">Search &amp; CaperQL</h1>
      <p className="docs-lead">
        Search matches text, photos, video frames, spoken audio, voice transcripts, GIFs, PDFs, and custom emoji. Use
        CaperQL directly in the search bar to combine filters, boolean groups, and exclusions.
      </p>

      <section className="docs-section" id="basics">
        <DocsSectionHeading id="basics">What Caper searches</DocsSectionHeading>
        <p className="docs-p">
          Every query combines keyword matching and semantic search across messages you have permission to read. Wrap an
          exact phrase in double quotes (<code className="docs-inline-code">"marine biologist"</code>) to match those
          words in exact order, add a trailing <code className="docs-inline-code">*</code> wildcard (
          <code className="docs-inline-code">waffl*</code>) to match any word starting with that prefix, or describe
          what appears in a photo, GIF, or video timestamp.
        </p>
      </section>

      <section className="docs-section" id="filters">
        <DocsSectionHeading id="filters">Filter operators</DocsSectionHeading>
        <div className="docs-table-card">
          <table className="docs-table">
            <thead>
              <tr>
                <th style={{ width: "30%" }}>Filter</th>
                <th style={{ width: "30%" }}>Variants</th>
                <th>Behavior</th>
              </tr>
            </thead>
            <tbody>
              {FILTER_ROWS.map((row) => (
                <tr key={row.syntax}>
                  <td>
                    <code className="docs-inline-code">{row.syntax}</code>
                  </td>
                  <td>
                    <span className="docs-limit-sub">{row.aliases ?? "—"}</span>
                  </td>
                  <td>{row.desc}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      <section className="docs-section" id="has-values">
        <DocsSectionHeading id="has-values">Media &amp; content tags</DocsSectionHeading>
        <div className="docs-table-card">
          <table className="docs-table">
            <thead>
              <tr>
                <th style={{ width: "26%" }}>Tag</th>
                <th style={{ width: "30%" }}>Aliases</th>
                <th>Matches</th>
              </tr>
            </thead>
            <tbody>
              {HAS_ROWS.map((row) => (
                <tr key={row.value}>
                  <td>
                    <code className="docs-inline-code">{row.value}</code>
                  </td>
                  <td>
                    <span className="docs-limit-sub">{row.aliases}</span>
                  </td>
                  <td>{row.desc}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      <section className="docs-section" id="boolean">
        <DocsSectionHeading id="boolean">Grouping, OR, and negation</DocsSectionHeading>
        <p className="docs-p">
          Space-separated terms and filters are combined with <code className="docs-inline-code">AND</code> by default.
          Use uppercase <code className="docs-inline-code">OR</code>, <code className="docs-inline-code">AND</code>, and{" "}
          <code className="docs-inline-code">NOT</code> (or a leading <code className="docs-inline-code">-</code>) with
          parentheses for complex queries:
        </p>
        <ul className="docs-list">
          <li>
            <strong>Grouped field values:</strong> <code className="docs-inline-code">from:(ron OR leslie)</code> or{" "}
            <code className="docs-inline-code">in:(#general, #design)</code> matches any value inside the group. Inside
            field parentheses, <code className="docs-inline-code">OR</code>,{" "}
            <code className="docs-inline-code">or</code>, <code className="docs-inline-code">|</code>, and{" "}
            <code className="docs-inline-code">,</code> all work.
          </li>
          <li>
            <strong>Negation:</strong> prefix any filter, group, or word with{" "}
            <code className="docs-inline-code">-</code> or <code className="docs-inline-code">NOT</code> — for example{" "}
            <code className="docs-inline-code">-from:jerry</code>,{" "}
            <code className="docs-inline-code">-has:(gif OR emoji)</code>, or{" "}
            <code className="docs-inline-code">-calzones</code>.
          </li>
          <li>
            <strong>Nested expressions:</strong> group full branches with parentheses such as{" "}
            <code className="docs-inline-code">(from:ron has:voice) OR (from:leslie has:file)</code>.
          </li>
          <li>
            <strong>Everyday English stays safe:</strong> lowercase <code className="docs-inline-code">and</code>,{" "}
            <code className="docs-inline-code">or</code>, and <code className="docs-inline-code">not</code> outside
            filter parentheses are treated as normal search words so phrases like{" "}
            <code className="docs-inline-code">not hotdog</code> work as expected.
          </li>
        </ul>
      </section>

      <section className="docs-section" id="dates">
        <DocsSectionHeading id="dates">Date ranges</DocsSectionHeading>
        <p className="docs-p">
          Date filters accept exact days (<code className="docs-inline-code">2026-12-15</code>), months (
          <code className="docs-inline-code">2026-12</code> or <code className="docs-inline-code">january</code>), years
          (<code className="docs-inline-code">2026</code>), RFC 3339 timestamps, and relative names like{" "}
          <code className="docs-inline-code">today</code>, <code className="docs-inline-code">yesterday</code>,{" "}
          <code className="docs-inline-code">last-week</code>, <code className="docs-inline-code">last-month</code>,{" "}
          <code className="docs-inline-code">7d</code>, and <code className="docs-inline-code">24h</code>. Combine{" "}
          <code className="docs-inline-code">after:</code> and <code className="docs-inline-code">before:</code> to
          bound a window, or use <code className="docs-inline-code">on:today</code> /{" "}
          <code className="docs-inline-code">during:january</code>.
        </p>
      </section>

      <section className="docs-section" id="typos">
        <DocsSectionHeading id="typos">Typo hints</DocsSectionHeading>
        <p className="docs-p">
          If you mistype a filter name or value — such as <code className="docs-inline-code">form:ron</code> or{" "}
          <code className="docs-inline-code">has:vidoe</code> — Caper flags it and offers a one-click{" "}
          <strong>Did you mean</strong> fix right under the search bar.
        </p>
      </section>

      <section className="docs-section" id="examples">
        <DocsSectionHeading id="examples">Examples</DocsSectionHeading>
        <div style={{ display: "flex", flexDirection: "column", gap: "12px" }}>
          {EXAMPLES.map((ex) => (
            <div key={ex.query} className="docs-code-card">
              <div className="docs-code-header">
                <span className="docs-limit-sub">{ex.label}</span>
                <CopyButton text={ex.query} />
              </div>
              <pre className="docs-pre">
                <code>{ex.query}</code>
              </pre>
            </div>
          ))}
        </div>
      </section>
    </DocsArticle>
  );
}
