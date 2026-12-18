import rawOpenApi from "../../../../shared/api/openapi.json";

export interface OpenApiSchema {
  $ref?: string;
  type?: string | string[];
  format?: string;
  const?: string | number | boolean;
  enum?: Array<string | number>;
  pattern?: string;
  description?: string;
  example?: unknown;
  required?: string[];
  properties?: Record<string, OpenApiSchema>;
  additionalProperties?: boolean | OpenApiSchema;
  items?: OpenApiSchema;
}

export interface OpenApiParameter {
  name: string;
  in: "path" | "query" | "header";
  required?: boolean;
  description?: string;
  example?: string | number | boolean;
  schema?: OpenApiSchema;
}

interface OpenApiMediaType {
  schema?: OpenApiSchema;
  example?: unknown;
}

interface OpenApiResponse {
  description: string;
  headers?: Record<string, { description?: string; schema?: OpenApiSchema }>;
  content?: Record<string, OpenApiMediaType>;
}

interface OpenApiOperation {
  operationId: string;
  "x-slug"?: string;
  "x-label"?: string;
  tags?: string[];
  summary: string;
  description?: string;
  parameters?: OpenApiParameter[];
  responses: Record<string, OpenApiResponse>;
}

interface OpenApiSpec {
  openapi: string;
  info: {
    title: string;
    version: string;
    description: string;
  };
  servers?: Array<{ url: string; description?: string }>;
  tags?: Array<{ name: string; description?: string }>;
  paths: Record<string, { get?: OpenApiOperation }>;
  components?: {
    schemas?: Record<string, OpenApiSchema>;
  };
}

export type ApiGroupTone = "discovery" | "platform" | "invites" | "releases";

export interface ApiFieldDoc {
  name: string;
  type: string;
  required: boolean;
  description?: string;
}

export interface ApiParameterDoc {
  name: string;
  location: "path" | "query" | "header";
  required: boolean;
  type: string;
  description: string;
  example?: string;
  enumValues?: string[];
}

export interface ApiResponseDoc {
  status: string;
  description: string;
  contentType?: string;
}

export interface ApiEndpointDoc {
  id: string;
  slug: string;
  label: string;
  operationId: string;
  method: "GET";
  path: string;
  tag: string;
  tone: ApiGroupTone;
  summary: string;
  description: string;
  cacheControl: string;
  cacheLabel: string;
  parameters: ApiParameterDoc[];
  responses: ApiResponseDoc[];
  exampleStatus: string;
  exampleContentType?: string;
  exampleBody?: string;
  fields: ApiFieldDoc[];
  curlExample: string;
}

export interface ApiSectionDoc {
  id: string;
  title: string;
  tone: ApiGroupTone;
  description: string;
  endpoints: ApiEndpointDoc[];
}

export const OPENAPI_BASE_URL = "https://caper.chat";
export const openApiSpec = rawOpenApi as OpenApiSpec;

function slugify(value: string): string {
  return value
    .toLowerCase()
    .replace(/[^a-z0-9]+/gu, "-")
    .replace(/^-+|-+$/gu, "");
}

function toneForTag(tag: string): ApiGroupTone {
  switch (tag.toLowerCase()) {
    case "discovery":
      return "discovery";
    case "platform":
      return "platform";
    case "invites":
      return "invites";
    case "releases":
      return "releases";
    default:
      return "platform";
  }
}

function resolveSchema(schema: OpenApiSchema | undefined): OpenApiSchema | undefined {
  if (!schema) return undefined;
  if (schema.$ref) {
    const prefix = "#/components/schemas/";
    if (schema.$ref.startsWith(prefix)) {
      const name = schema.$ref.slice(prefix.length);
      return openApiSpec.components?.schemas?.[name];
    }
  }
  return schema;
}

function formatSchemaType(schema: OpenApiSchema | undefined): string {
  const resolved = resolveSchema(schema);
  if (!resolved) return "unknown";
  if (resolved.const !== undefined) return JSON.stringify(resolved.const);
  if (resolved.enum && resolved.enum.length > 0) {
    return resolved.enum.map((value) => String(value)).join(" | ");
  }
  if (Array.isArray(resolved.type)) {
    return resolved.type.join(" | ");
  }
  if (resolved.type === "array") {
    const itemType = formatSchemaType(resolved.items);
    return `${itemType}[]`;
  }
  if (
    resolved.type === "object" &&
    resolved.additionalProperties &&
    typeof resolved.additionalProperties === "object"
  ) {
    return `Record<string, ${formatSchemaType(resolved.additionalProperties)}>`;
  }
  if (resolved.type === "string" && resolved.format) {
    return `string (${resolved.format})`;
  }
  return resolved.type ?? "object";
}

function extractFields(schema: OpenApiSchema | undefined, prefix = "", depth = 0): ApiFieldDoc[] {
  const resolved = resolveSchema(schema);
  if (!resolved || !resolved.properties || depth > 2) return [];
  const required = new Set(resolved.required ?? []);
  const fields: ApiFieldDoc[] = [];

  for (const [name, rawProp] of Object.entries(resolved.properties)) {
    const prop = resolveSchema(rawProp);
    const fullName = prefix ? `${prefix}.${name}` : name;
    fields.push({
      name: fullName,
      type: formatSchemaType(prop),
      required: required.has(name),
      description: prop?.description,
    });
    if (depth < 1 && prop?.properties) {
      fields.push(...extractFields(prop, fullName, depth + 1));
    } else if (depth < 1 && prop?.type === "array") {
      const itemSchema = resolveSchema(prop.items);
      if (itemSchema?.properties) {
        fields.push(...extractFields(itemSchema, `${fullName}[]`, depth + 1));
      }
    }
  }
  return fields;
}

function cacheControlFor(operation: OpenApiOperation): string {
  for (const status of ["200", "204"]) {
    const headerConst = operation.responses[status]?.headers?.["Cache-Control"]?.schema?.const;
    if (typeof headerConst === "string") return headerConst;
  }
  return "no-store";
}

export function formatCacheLabel(cacheControl: string): string {
  if (cacheControl === "no-store") return "No cache";
  const match = cacheControl.match(/max-age=(\d+)/u);
  if (!match) return cacheControl;
  const seconds = Number(match[1]);
  if (seconds >= 60 && seconds % 60 === 0) {
    const minutes = seconds / 60;
    return `Cached ${minutes} min`;
  }
  return `Cached ${seconds}s`;
}

export function buildEndpointPath(
  path: string,
  parameters: ApiParameterDoc[],
  values?: Record<string, string>,
): string {
  let resolved = path;
  const query = new URLSearchParams();
  for (const param of parameters) {
    const raw = values?.[param.name] ?? param.example ?? "";
    const trimmed = raw.trim();
    if (param.location === "path") {
      const replacement = trimmed || param.example || param.name;
      resolved = resolved.replace(`{${param.name}}`, encodeURIComponent(replacement));
    } else if (param.location === "query" && trimmed) {
      if (values !== undefined || param.required) {
        query.set(param.name, trimmed);
      }
    }
  }
  const qs = query.toString();
  return qs ? `${resolved}?${qs}` : resolved;
}

export function buildCurlExample(path: string, parameters: ApiParameterDoc[], values?: Record<string, string>): string {
  const fullPath = buildEndpointPath(path, parameters, values);
  const url = `${OPENAPI_BASE_URL}${fullPath}`;
  if (path === "/api/health") {
    return `curl -i "${url}"`;
  }
  return `curl -s "${url}"`;
}

function buildEndpoints(): ApiEndpointDoc[] {
  const list: ApiEndpointDoc[] = [];

  for (const [path, item] of Object.entries(openApiSpec.paths)) {
    const op = item.get;
    if (!op) continue;
    const tag = op.tags?.[0] ?? "General";
    const slug = op["x-slug"] ?? slugify(op.operationId);
    const label = op["x-label"] ?? op.summary;
    const cacheControl = cacheControlFor(op);
    const parameters: ApiParameterDoc[] = (op.parameters ?? []).map((param) => ({
      name: param.name,
      location: param.in,
      required: Boolean(param.required),
      type: formatSchemaType(param.schema),
      description: param.description ?? "",
      example: param.example !== undefined ? String(param.example) : undefined,
      enumValues: param.schema?.enum?.map((value) => String(value)),
    }));

    const responses: ApiResponseDoc[] = Object.entries(op.responses).map(([status, response]) => {
      const contentType = response.content ? Object.keys(response.content)[0] : undefined;
      return {
        status,
        description: response.description,
        contentType,
      };
    });

    const successStatus = op.responses["200"] ? "200" : op.responses["204"] ? "204" : Object.keys(op.responses)[0];
    const successResponse = op.responses[successStatus];
    const primaryContentType = successResponse?.content ? Object.keys(successResponse.content)[0] : undefined;
    const primaryMedia = primaryContentType ? successResponse?.content?.[primaryContentType] : undefined;

    let exampleBody: string | undefined;
    if (primaryMedia?.example !== undefined) {
      exampleBody =
        typeof primaryMedia.example === "string" ? primaryMedia.example : JSON.stringify(primaryMedia.example, null, 2);
    }

    list.push({
      id: slug,
      slug,
      label,
      operationId: op.operationId,
      method: "GET",
      path,
      tag,
      tone: toneForTag(tag),
      summary: op.summary,
      description: op.description ?? "",
      cacheControl,
      cacheLabel: formatCacheLabel(cacheControl),
      parameters,
      responses,
      exampleStatus: successStatus,
      exampleContentType: primaryContentType,
      exampleBody,
      fields: extractFields(primaryMedia?.schema),
      curlExample: buildCurlExample(path, parameters),
    });
  }

  return list;
}

export const apiEndpoints: ApiEndpointDoc[] = buildEndpoints();

export const apiSections: ApiSectionDoc[] = (() => {
  const tagList = openApiSpec.tags ?? [];
  const seen = new Set<string>();
  const sections: ApiSectionDoc[] = [];

  for (const tag of tagList) {
    const endpoints = apiEndpoints.filter((endpoint) => endpoint.tag === tag.name);
    if (endpoints.length === 0) continue;
    seen.add(tag.name);
    sections.push({
      id: slugify(tag.name),
      title: tag.name,
      tone: toneForTag(tag.name),
      description: tag.description ?? "",
      endpoints,
    });
  }

  for (const endpoint of apiEndpoints) {
    if (seen.has(endpoint.tag)) continue;
    seen.add(endpoint.tag);
    sections.push({
      id: slugify(endpoint.tag),
      title: endpoint.tag,
      tone: endpoint.tone,
      description: "",
      endpoints: apiEndpoints.filter((item) => item.tag === endpoint.tag),
    });
  }

  return sections;
})();

export const orderedApiEndpoints: ApiEndpointDoc[] = apiSections.flatMap((section) => section.endpoints);

export function getApiEndpointBySlug(slug: string): ApiEndpointDoc | undefined {
  return orderedApiEndpoints.find((endpoint) => endpoint.slug === slug);
}

export function getApiEndpointNeighbors(slug: string): {
  previous?: ApiEndpointDoc;
  next?: ApiEndpointDoc;
} {
  const index = orderedApiEndpoints.findIndex((endpoint) => endpoint.slug === slug);
  if (index === -1) return {};
  return {
    previous: index > 0 ? orderedApiEndpoints[index - 1] : undefined,
    next: index + 1 < orderedApiEndpoints.length ? orderedApiEndpoints[index + 1] : undefined,
  };
}

export function filterApiSections(sections: ApiSectionDoc[], query: string): ApiSectionDoc[] {
  const tokens = query.trim().toLowerCase().split(/\s+/u).filter(Boolean);
  if (tokens.length === 0) return sections;
  return sections
    .map((section) => {
      const sectionText = `${section.title} ${section.description}`.toLowerCase();
      const matching = section.endpoints.filter((endpoint) => {
        const paramText = endpoint.parameters.map((param) => `${param.name} ${param.description}`).join(" ");
        const fieldText = endpoint.fields.map((field) => `${field.name} ${field.description ?? ""}`).join(" ");
        const haystack =
          `${sectionText} ${endpoint.method} ${endpoint.path} ${endpoint.label} ${endpoint.summary} ${endpoint.description} ${endpoint.cacheLabel} ${paramText} ${fieldText}`.toLowerCase();
        return tokens.every((token) => haystack.includes(token));
      });
      return { ...section, endpoints: matching };
    })
    .filter((section) => section.endpoints.length > 0);
}

export function buildSiteLlmsTxt(): string {
  const lines: string[] = [
    "# Caper",
    "",
    "> Caper is a messaging and voice chat app with spaces, channels, direct messages, and screen sharing.",
    "",
    "## Documentation",
    "",
    `- [Docs overview](${OPENAPI_BASE_URL}/docs): Limits, permissions, and API overview.`,
    `- [API reference](${OPENAPI_BASE_URL}/docs/api): Interactive reference for all unauthenticated HTTP endpoints.`,
    `- [Limits & quotas](${OPENAPI_BASE_URL}/docs/limits): Current message, upload, storage, voice, space, and profile limits.`,
    `- [Permissions](${OPENAPI_BASE_URL}/docs/permissions): Space and channel permission bits, defaults, and role templates.`,
    `- [Search & CaperQL](${OPENAPI_BASE_URL}/docs/search): CaperQL filter syntax, boolean grouping, negation, date ranges, and typo hints.`,
    `- [Live stats](${OPENAPI_BASE_URL}/stats): Anonymized platform totals.`,
    `- [Privacy](${OPENAPI_BASE_URL}/privacy): How Caper handles account and media data.`,
    `- [Terms](${OPENAPI_BASE_URL}/terms): Terms of service.`,
    "",
    "## Machine-readable endpoints",
    "",
    `- [API index (JSON or Markdown)](${OPENAPI_BASE_URL}/api): Content-negotiated discovery endpoint (JSON by default, Markdown with Accept: text/markdown, redirects browsers to /docs/api).`,
    `- [OpenAPI 3.1 schema](${OPENAPI_BASE_URL}/api/openapi.json): Full OpenAPI 3.1 specification for Caper's public read-only API.`,
    `- [API summary for agents](${OPENAPI_BASE_URL}/api/llms.txt): Concise Markdown summary of every API endpoint.`,
    "",
    "## API routes",
    "",
    "All public endpoints below are read-only GET routes and require no authentication. Account, messaging, and bot APIs are not publicly exposed yet.",
    "",
  ];

  for (const section of apiSections) {
    lines.push(`### ${section.title}`, "");
    for (const endpoint of section.endpoints) {
      lines.push(
        `- [${endpoint.label}](${OPENAPI_BASE_URL}/docs/api/${endpoint.slug}) — \`GET ${endpoint.path}\` (${endpoint.cacheLabel}): ${endpoint.summary}`,
      );
    }
    lines.push("");
  }

  return `${lines.join("\n").trimEnd()}\n`;
}

export function buildSitemapXml(): string {
  const urls = [
    `${OPENAPI_BASE_URL}/`,
    `${OPENAPI_BASE_URL}/docs`,
    `${OPENAPI_BASE_URL}/docs/limits`,
    `${OPENAPI_BASE_URL}/docs/permissions`,
    `${OPENAPI_BASE_URL}/docs/search`,
    `${OPENAPI_BASE_URL}/docs/api`,
    ...orderedApiEndpoints.map((endpoint) => `${OPENAPI_BASE_URL}/docs/api/${endpoint.slug}`),
    `${OPENAPI_BASE_URL}/stats`,
    `${OPENAPI_BASE_URL}/privacy`,
    `${OPENAPI_BASE_URL}/terms`,
  ];
  const entries = urls.map((url) => `  <url><loc>${url}</loc></url>`).join("\n");
  return `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${entries}\n</urlset>\n`;
}
