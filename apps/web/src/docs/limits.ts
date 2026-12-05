import rawSpec from "../../../../shared/limits/limits.json";

export type LimitUnit =
  | "characters"
  | "bytes"
  | "px"
  | "seconds"
  | "minutes"
  | "days"
  | "kbps"
  | "fps"
  | "files"
  | "mentions"
  | "previews"
  | "emoji"
  | "reactions"
  | "pins"
  | "forwards"
  | "drafts"
  | "messages"
  | "people"
  | "shares"
  | "spaces"
  | "channels"
  | "categories"
  | "roles"
  | "links"
  | "uses"
  | "names"
  | "per_minute"
  | "per_day"
  | "concurrent";

export interface LimitSpecItem {
  key: string;
  label: string;
  value: number;
  min?: number;
  unit: LimitUnit;
  scope: string;
  configurable?: boolean;
  note: string;
}

export interface LimitSpecSection {
  id: string;
  title: string;
  description: string;
  limits: LimitSpecItem[];
}

export interface LimitsSpec {
  schemaVersion: number;
  sections: LimitSpecSection[];
}

export interface LiveLimitsResponse {
  schemaVersion: number;
  values: Record<string, number>;
}

export interface ResolvedLimitItem extends LimitSpecItem {
  defaultValue: number;
  overridden: boolean;
  formattedValue: string;
  exactDetail?: string;
}

export interface ResolvedLimitSection {
  id: string;
  title: string;
  description: string;
  limits: ResolvedLimitItem[];
}

export const limitsSpec = rawSpec as LimitsSpec;

const GIB = 1024 ** 3;
const MIB = 1024 ** 2;
const KIB = 1024;

function number(value: number): string {
  return value.toLocaleString("en-US");
}

function plural(value: number, singular: string, pluralWord = `${singular}s`): string {
  return `${number(value)} ${value === 1 ? singular : pluralWord}`;
}

export function formatBytes(bytes: number): string {
  if (bytes >= GIB) {
    const gib = bytes / GIB;
    return `${Number.isInteger(gib) ? number(gib) : gib.toFixed(1)} GiB`;
  }
  if (bytes >= MIB) {
    const mib = bytes / MIB;
    return `${Number.isInteger(mib) ? number(mib) : mib.toFixed(1)} MiB`;
  }
  if (bytes >= KIB) {
    const kib = bytes / KIB;
    return `${Number.isInteger(kib) ? number(kib) : kib.toFixed(1)} KiB`;
  }
  return plural(bytes, "byte");
}

export function formatLimitValue(value: number, unit: LimitUnit, min?: number, configurable?: boolean): string {
  if (min !== undefined) {
    const range = `${number(min)}–${number(value)}`;
    if (unit === "characters") return `${range} characters`;
    return `${range} ${unit}`;
  }
  if (value === 0 && configurable) {
    if (unit === "px") return "Original (no resize)";
    if (unit === "shares") return "Disabled";
  }
  switch (unit) {
    case "bytes":
      return formatBytes(value);
    case "seconds":
      if (value > 0 && value % 3_600 === 0) return plural(value / 3_600, "hour");
      if (value > 0 && value % 60 === 0) return plural(value / 60, "minute");
      return plural(value, "second");
    case "minutes":
      return plural(value, "minute");
    case "days":
      return plural(value, "day");
    case "px":
      return `${number(value)} px`;
    case "kbps":
      return `${number(value)} kbps`;
    case "fps":
      return `${number(value)} fps`;
    case "characters":
      return plural(value, "character");
    case "files":
      return plural(value, "file");
    case "mentions":
      return plural(value, "mention");
    case "previews":
      return plural(value, "preview");
    case "emoji":
      return `${number(value)} emoji`;
    case "reactions":
      return plural(value, "reaction");
    case "pins":
      return plural(value, "pin");
    case "forwards":
      return plural(value, "forward");
    case "drafts":
      return plural(value, "draft");
    case "messages":
      return plural(value, "message");
    case "people":
      return value === 1 ? "1 person" : `${number(value)} people`;
    case "shares":
      return plural(value, "share");
    case "spaces":
      return plural(value, "space");
    case "channels":
      return plural(value, "channel");
    case "categories":
      return plural(value, "category", "categories");
    case "roles":
      return plural(value, "role");
    case "links":
      return plural(value, "link");
    case "uses":
      return plural(value, "use");
    case "names":
      return plural(value, "name");
    case "per_minute":
      return `${number(value)} / min`;
    case "per_day":
      return `${number(value)} / day`;
    case "concurrent":
      return `${number(value)} concurrent`;
  }
}

export function resolveLimitSections(live: LiveLimitsResponse | null): ResolvedLimitSection[] {
  const overrides = live?.values ?? {};
  return limitsSpec.sections.map((section) => ({
    id: section.id,
    title: section.title,
    description: section.description,
    limits: section.limits.map((item) => {
      const liveValue = overrides[item.key];
      const value = typeof liveValue === "number" && Number.isFinite(liveValue) ? liveValue : item.value;
      return {
        ...item,
        defaultValue: item.value,
        value,
        overridden: value !== item.value,
        formattedValue: formatLimitValue(value, item.unit, item.min, item.configurable),
        exactDetail: item.unit === "bytes" ? `${number(value)} bytes` : undefined,
      };
    }),
  }));
}

export function filterLimitSections(sections: ResolvedLimitSection[], query: string): ResolvedLimitSection[] {
  const tokens = query.trim().toLowerCase().split(/\s+/u).filter(Boolean);
  if (tokens.length === 0) return sections;
  return sections
    .map((section) => {
      const sectionText = `${section.title} ${section.description}`.toLowerCase();
      const matching = section.limits.filter((item) => {
        const numeric = item.unit === "bytes" ? "" : String(item.value);
        const haystack =
          `${sectionText} ${item.label} ${item.key} ${item.formattedValue} ${item.scope} ${item.note} ${numeric}`.toLowerCase();
        return tokens.every((token) => haystack.includes(token));
      });
      return { ...section, limits: matching };
    })
    .filter((section) => section.limits.length > 0);
}

export function buildLimitsPayload(sections: ResolvedLimitSection[]): LiveLimitsResponse {
  const values: Record<string, number> = {};
  for (const section of sections) {
    for (const item of section.limits) {
      values[item.key] = item.value;
    }
  }
  return {
    schemaVersion: limitsSpec.schemaVersion,
    values,
  };
}
