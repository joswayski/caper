import { Link, createFileRoute } from "@tanstack/react-router";
import rawPermissions from "../../../../shared/permissions/permissions.json";
import { DocsArticle, DocsSectionHeading, type TocItem } from "../docs/DocsShell";

interface PermissionEntry {
  key: string;
  bit: number;
  scope: "channel" | "space";
  label: string;
  description: string;
}

interface RoleTemplate {
  key: string;
  name: string;
  description: string;
  permissions: string;
}

interface PermissionsSpec {
  permissions: PermissionEntry[];
  templates: RoleTemplate[];
  everyoneDefault: string;
  channelMask: string;
}

const spec = rawPermissions as PermissionsSpec;
const channelPermissions = spec.permissions.filter((entry) => entry.scope === "channel");
const spacePermissions = spec.permissions.filter((entry) => entry.scope === "space");

const TOC: TocItem[] = [
  { id: "channel-permissions", label: "Channel permissions" },
  { id: "space-permissions", label: "Space permissions" },
  { id: "role-templates", label: "Role templates" },
  { id: "bitmask-format", label: "Bitmask format" },
];

function bitValue(bit: number): string {
  return (1n << BigInt(bit)).toString();
}

function defaultHas(bit: number): boolean {
  return (BigInt(spec.everyoneDefault) & (1n << BigInt(bit))) !== 0n;
}

export const Route = createFileRoute("/docs/permissions")({
  head: () => ({
    meta: [
      { title: "Permissions — Caper Docs" },
      {
        name: "description",
        content: "Space and channel permission bits, decimal bitmasks, and role templates in Caper.",
      },
      { property: "og:url", content: "https://caper.chat/docs/permissions" },
      { property: "og:title", content: "Permissions — Caper Docs" },
      {
        property: "og:description",
        content: "Space and channel permission bits, decimal bitmasks, and role templates in Caper.",
      },
    ],
  }),
  component: PermissionsDocs,
});

function PermissionTable({ entries }: { entries: PermissionEntry[] }) {
  return (
    <div className="docs-table-card">
      <table className="docs-table">
        <thead>
          <tr>
            <th style={{ width: "33%" }}>Permission</th>
            <th style={{ width: "22%" }}>Bit / Mask</th>
            <th>Description</th>
          </tr>
        </thead>
        <tbody>
          {entries.map((entry) => (
            <tr key={entry.key}>
              <td>
                <div className="docs-limit-name">{entry.label}</div>
                <code className="docs-limit-key">{entry.key}</code>
              </td>
              <td className="docs-limit-value-cell">
                <div className="docs-limit-value">
                  <span>1 &lt;&lt; {entry.bit}</span>
                  {defaultHas(entry.bit) && <span className="docs-tag docs-tag-live">Default</span>}
                </div>
                <span className="docs-limit-sub">{bitValue(entry.bit)}</span>
              </td>
              <td>{entry.description}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function PermissionsDocs() {
  return (
    <DocsArticle toc={TOC} previous={{ to: "/docs/limits", label: "Limits & quotas" }}>
      <p className="docs-breadcrumb">
        <Link to="/docs">Docs</Link>
        <span aria-hidden="true">/</span>
        <span className="docs-breadcrumb-current">Permissions</span>
      </p>

      <h1 className="docs-title">Permissions</h1>
      <p className="docs-lead">
        Spaces use integer bitmasks serialized as decimal strings to represent channel and space-wide capabilities. Bits
        tagged <span className="docs-tag docs-tag-live">Default</span> are granted to{" "}
        <code className="docs-inline-code">@everyone</code> on new spaces.
      </p>

      <div className="docs-meta-row">
        <span className="docs-pill">{spec.permissions.length} permission flags</span>
        <span className="docs-pill docs-pill-mono">@everyone = {spec.everyoneDefault}</span>
        <span className="docs-pill docs-pill-mono">channelMask = {spec.channelMask}</span>
      </div>

      <section className="docs-section" id="channel-permissions">
        <DocsSectionHeading id="channel-permissions">Channel permissions</DocsSectionHeading>
        <p className="docs-section-desc">
          Bits 0–9 apply per channel and can be allowed, inherited, or denied on individual channels for{" "}
          <code className="docs-inline-code">@everyone</code>, roles, and specific members.
        </p>
        <PermissionTable entries={channelPermissions} />
      </section>

      <section className="docs-section" id="space-permissions">
        <DocsSectionHeading id="space-permissions">Space permissions</DocsSectionHeading>
        <p className="docs-section-desc">
          Bits 16–26 apply across the entire space. Space owners implicitly hold every permission, and{" "}
          <code className="docs-inline-code">ADMINISTRATOR</code> bypasses channel-level denials.
        </p>
        <PermissionTable entries={spacePermissions} />
      </section>

      <section className="docs-section" id="role-templates">
        <DocsSectionHeading id="role-templates">Role templates</DocsSectionHeading>
        <p className="docs-section-desc">Built-in starting presets available when creating a role in space settings.</p>
        <div className="docs-table-card">
          <table className="docs-table">
            <thead>
              <tr>
                <th style={{ width: "26%" }}>Template</th>
                <th style={{ width: "22%" }}>Bitmask</th>
                <th>Description</th>
              </tr>
            </thead>
            <tbody>
              {spec.templates.map((template) => (
                <tr key={template.key}>
                  <td>
                    <div className="docs-limit-name">{template.name}</div>
                    <code className="docs-limit-key">{template.key}</code>
                  </td>
                  <td className="docs-limit-value-cell">
                    <code className="docs-limit-key">{template.permissions}</code>
                  </td>
                  <td>{template.description}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      <section className="docs-section" id="bitmask-format">
        <DocsSectionHeading id="bitmask-format">Bitmask format</DocsSectionHeading>
        <p className="docs-section-desc">
          Permission sets travel in JSON as base-10 strings (for example{" "}
          <code className="docs-inline-code">&quot;{spec.everyoneDefault}&quot;</code>) so flags remain lossless across
          JavaScript, Swift, Kotlin, and Rust clients as higher bits are added.
        </p>
        <div className="docs-callout">
          <strong>Single source of truth:</strong> Generated directly from{" "}
          <code className="docs-inline-code">shared/permissions/permissions.json</code>, which is test-verified against
          the API and every native client.
        </div>
      </section>
    </DocsArticle>
  );
}
