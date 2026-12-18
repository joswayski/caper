/** Lightweight fenced code block parser and metadata shared between the
 * timeline renderer and the lazily loaded syntax highlighter (`code.ts`).
 */
import { fencedBlockEnd, singleLineFence } from "./formatting.ts";

export type TokenKind =
  | "plain"
  | "keyword"
  | "string"
  | "comment"
  | "number"
  | "type"
  | "function"
  | "attribute"
  | "addition"
  | "deletion";

export type CodeLanguage =
  | "plain"
  | "rust"
  | "typescript"
  | "javascript"
  | "python"
  | "swift"
  | "kotlin"
  | "go"
  | "c"
  | "cpp"
  | "java"
  | "csharp"
  | "sql"
  | "json"
  | "html"
  | "css"
  | "bash"
  | "yaml"
  | "toml"
  | "ruby"
  | "php"
  | "diff";

export interface TokenSpan {
  start: number;
  end: number;
  kind: TokenKind;
}

export const languageDisplayNames: Record<CodeLanguage, string> = {
  plain: "Plain text",
  rust: "Rust",
  typescript: "TypeScript",
  javascript: "JavaScript",
  python: "Python",
  swift: "Swift",
  kotlin: "Kotlin",
  go: "Go",
  c: "C",
  cpp: "C++",
  java: "Java",
  csharp: "C#",
  sql: "SQL",
  json: "JSON",
  html: "HTML",
  css: "CSS",
  bash: "Shell",
  yaml: "YAML",
  toml: "TOML",
  ruby: "Ruby",
  php: "PHP",
  diff: "Diff",
};

const tagAliases: Record<string, CodeLanguage> = {
  rs: "rust",
  rust: "rust",
  ts: "typescript",
  tsx: "typescript",
  typescript: "typescript",
  js: "javascript",
  jsx: "javascript",
  mjs: "javascript",
  cjs: "javascript",
  javascript: "javascript",
  py: "python",
  python: "python",
  py3: "python",
  swift: "swift",
  kt: "kotlin",
  kts: "kotlin",
  kotlin: "kotlin",
  go: "go",
  golang: "go",
  c: "c",
  h: "c",
  cpp: "cpp",
  cc: "cpp",
  cxx: "cpp",
  hpp: "cpp",
  "c++": "cpp",
  java: "java",
  cs: "csharp",
  csharp: "csharp",
  "c#": "csharp",
  sql: "sql",
  postgres: "sql",
  postgresql: "sql",
  mysql: "sql",
  sqlite: "sql",
  json: "json",
  jsonc: "json",
  html: "html",
  htm: "html",
  xml: "html",
  svg: "html",
  css: "css",
  scss: "css",
  less: "css",
  sh: "bash",
  bash: "bash",
  zsh: "bash",
  shell: "bash",
  console: "bash",
  yaml: "yaml",
  yml: "yaml",
  toml: "toml",
  rb: "ruby",
  ruby: "ruby",
  php: "php",
  diff: "diff",
  patch: "diff",
  text: "plain",
  txt: "plain",
  plain: "plain",
  plaintext: "plain",
};

export function languageFromTag(tag: string): CodeLanguage | undefined {
  return tagAliases[tag.trim().toLowerCase()];
}

export type MessageBlock =
  | { kind: "prose"; text: string; start: number; end: number }
  | {
      kind: "code";
      declared?: string;
      language: CodeLanguage;
      detected: boolean;
      code: string;
      start: number;
      end: number;
    };

export type RawCodeBlock = {
  kind: "code";
  declared?: string;
  /** Resolved from the fence info string when known; undefined for untagged fences until detected. */
  language?: CodeLanguage;
  code: string;
  start: number;
  end: number;
};

export type RawMessageBlock = { kind: "prose"; text: string; start: number; end: number } | RawCodeBlock;

/** Splits `text` into alternating prose and fenced code block segments without running language detection. */
export function parseMessageFences(text: string): RawMessageBlock[] {
  if (!text.length) return [];
  if (!text.includes("```")) return [{ kind: "prose", text, start: 0, end: text.length }];
  const lines: [number, number][] = [];
  for (let start = 0; ;) {
    const newline = text.indexOf("\n", start);
    const end = newline < 0 ? text.length : newline;
    lines.push([start, end]);
    if (newline < 0) break;
    start = end + 1;
  }

  const out: RawMessageBlock[] = [];
  let proseStart: number | undefined;
  let proseEnd = 0;
  let noMultilineFenceClose = false;
  for (let idx = 0; idx < lines.length;) {
    const [openStart, openEnd] = lines[idx];
    let close: number | undefined;
    if (singleLineFence(text, openStart, openEnd)) {
      close = idx;
    } else if (!noMultilineFenceClose && text.startsWith("```", openStart)) {
      close = fencedBlockEnd(text, lines, idx);
      if (close === undefined) noMultilineFenceClose = true;
    }
    if (close !== undefined) {
      if (proseStart !== undefined && proseStart < proseEnd) {
        out.push({ kind: "prose", text: text.slice(proseStart, proseEnd), start: proseStart, end: proseEnd });
      }
      proseStart = undefined;
      let declared: string | undefined;
      let codeStart: number;
      let codeEnd: number;
      if (close === idx) {
        const single = singleLineFence(text, openStart, openEnd)!;
        codeStart = single[0];
        codeEnd = single[1];
      } else {
        const tag = text.slice(openStart + 3, openEnd).trim();
        declared = tag || undefined;
        codeStart = openEnd + 1;
        codeEnd = close === idx + 1 ? codeStart : lines[close - 1][1];
      }
      const code = text.slice(codeStart, codeEnd);
      const language = declared ? languageFromTag(declared) : undefined;
      out.push({ kind: "code", declared, language, code, start: codeStart, end: codeEnd });
      idx = close + 1;
    } else {
      if (proseStart === undefined) proseStart = openStart;
      proseEnd = openEnd;
      idx++;
    }
  }
  if (proseStart !== undefined && proseStart < proseEnd) {
    out.push({ kind: "prose", text: text.slice(proseStart, proseEnd), start: proseStart, end: proseEnd });
  }
  return out;
}
