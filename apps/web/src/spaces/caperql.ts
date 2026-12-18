/**
 * CaperQL — Caper's search query parser, syntax highlighter, typo suggester,
 * and fuzzy/boolean local evaluator (shared by SearchDialog, /demo, and the
 * homepage showcase, mirroring `apps/api/src/search/query.rs`).
 */

export interface CaperQLCorrection {
  from: string;
  to: string;
}

export interface CaperQLDidYouMean {
  query: string;
  corrections: CaperQLCorrection[];
}

export type CaperQLPredicate =
  | { kind: "from"; value: string }
  | { kind: "in"; value: string }
  | { kind: "mentions"; value: string }
  | { kind: "has"; value: string }
  | { kind: "author"; value: string }
  | { kind: "pinned"; value: boolean }
  | { kind: "thread"; value: boolean }
  | { kind: "after"; value: string }
  | { kind: "before"; value: string }
  | { kind: "text"; value: string; exact: boolean };

export type CaperQLNode =
  | { type: "and"; items: CaperQLNode[] }
  | { type: "or"; items: CaperQLNode[] }
  | { type: "not"; child: CaperQLNode }
  | { type: "pred"; pred: CaperQLPredicate };

export interface ParsedCaperQL {
  ast: CaperQLNode | null;
  didYouMean: CaperQLDidYouMean | null;
  /** Active positive `has:` tags (for UI button highlighting). */
  positiveHas: string[];
  /** Positive free-text terms (for snippet `<mark>` highlighting). */
  highlightTerms: string[];
}

export type HighlightSpanKind =
  | "plain"
  | "key"
  | "user"
  | "channel"
  | "media"
  | "value"
  | "operator"
  | "paren"
  | "neg"
  | "quote"
  | "typo";

export interface HighlightSpan {
  text: string;
  kind: HighlightSpanKind;
}

const CANONICAL_FILTER_KEYS = [
  "from",
  "in",
  "with",
  "to",
  "mentions",
  "has",
  "type",
  "is",
  "pinned",
  "author",
  "before",
  "after",
  "during",
  "on",
] as const;

const KNOWN_FILTER_KEYS = new Set<string>([
  ...CANONICAL_FILTER_KEYS,
  "channel",
  "mention",
  "filetype",
  "author_type",
  "authortype",
]);

const CANONICAL_HAS_VALUES = [
  "image",
  "video",
  "audio",
  "voice",
  "file",
  "gif",
  "link",
  "embed",
  "reaction",
  "emoji",
  "pin",
] as const;

const URL_SCHEMES = new Set(["http", "https", "mailto", "ftp"]);

export function normalizeHasValue(raw: string): string | null {
  switch (raw.trim().toLowerCase()) {
    case "image":
    case "images":
    case "photo":
    case "photos":
    case "pic":
    case "pics":
    case "picture":
    case "pictures":
    case "png":
    case "jpg":
    case "jpeg":
    case "webp":
      return "image";
    case "video":
    case "videos":
    case "clip":
    case "clips":
    case "mp4":
    case "mov":
      return "video";
    case "audio":
    case "sound":
    case "mp3":
    case "wav":
      return "audio";
    case "voice":
    case "voicenote":
    case "voice_note":
    case "voice-note":
    case "voicememo":
    case "voice_memo":
    case "transcript":
      return "voice";
    case "file":
    case "files":
    case "attachment":
    case "attachments":
    case "document":
    case "documents":
    case "doc":
    case "docs":
    case "pdf":
    case "pdfs":
    case "spreadsheet":
    case "csv":
    case "zip":
    case "slides":
    case "presentation":
    case "code":
    case "text":
      return "file";
    case "gif":
    case "gifs":
      return "gif";
    case "link":
    case "links":
    case "url":
    case "urls":
      return "link";
    case "embed":
    case "embeds":
      return "embed";
    case "reaction":
    case "reactions":
      return "reaction";
    case "emoji":
    case "emojis":
    case "custom-emoji":
    case "custom_emoji":
    case "customemoji":
      return "emoji";
    case "pin":
    case "pinned":
      return "pin";
    default:
      return null;
  }
}

export function normalizeAuthorTypeValue(raw: string): string | null {
  switch (raw.trim().toLowerCase()) {
    case "user":
    case "users":
    case "member":
    case "human":
      return "user";
    case "guest":
    case "guests":
      return "guest";
    case "bot":
    case "bots":
    case "webhook":
    case "app":
      return "bot";
    default:
      return null;
  }
}

/** Optimal String Alignment (Damerau-Levenshtein) distance: transpositions like `form` <-> `from` cost 1. */
export function damerauLevenshtein(a: string, b: string): number {
  const m = a.length;
  const n = b.length;
  if (m === 0) return n;
  if (n === 0) return m;
  const dp: number[][] = Array.from({ length: m + 1 }, () => Array.from({ length: n + 1 }, () => 0));
  for (let i = 0; i <= m; i++) dp[i][0] = i;
  for (let j = 0; j <= n; j++) dp[0][j] = j;
  for (let i = 1; i <= m; i++) {
    for (let j = 1; j <= n; j++) {
      const cost = a[i - 1] === b[j - 1] ? 0 : 1;
      let val = Math.min(dp[i - 1][j] + 1, dp[i][j - 1] + 1, dp[i - 1][j - 1] + cost);
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) {
        val = Math.min(val, dp[i - 2][j - 2] + 1);
      }
      dp[i][j] = val;
    }
  }
  return dp[m][n];
}

function suggestFromList(raw: string, candidates: readonly string[], maxDist: number): string | null {
  const lower = raw.toLowerCase();
  let best: { value: string; dist: number } | null = null;
  for (const candidate of candidates) {
    const d = damerauLevenshtein(lower, candidate);
    if (d > 0 && d <= maxDist && (!best || d < best.dist)) {
      best = { value: candidate, dist: d };
    }
  }
  return best?.value ?? null;
}

export function suggestFilterKey(raw: string): string | null {
  const lower = raw.toLowerCase();
  if (lower.length < 2 || URL_SCHEMES.has(lower) || KNOWN_FILTER_KEYS.has(lower)) return null;
  if (lower === "chanel" || lower === "channle" || lower === "channnel") return "in";
  const maxDist = lower.length <= 4 ? 1 : 2;
  return suggestFromList(lower, CANONICAL_FILTER_KEYS, maxDist);
}

export function suggestHasValue(raw: string): string | null {
  const lower = raw.toLowerCase();
  if (lower.length < 2 || normalizeHasValue(lower)) return null;
  const maxDist = lower.length <= 4 ? 1 : 2;
  return suggestFromList(lower, CANONICAL_HAS_VALUES, maxDist);
}

interface RawToken {
  type: "lparen" | "rparen" | "and" | "or" | "not" | "minus" | "word" | "field_group";
  raw: string;
  start: number;
  end: number;
  quoted?: boolean;
  negated?: boolean;
  key?: string;
  valuesRaw?: string;
}

function tokenize(input: string): RawToken[] {
  const len = input.length;
  const out: RawToken[] = [];
  let i = 0;

  while (i < len) {
    while (i < len && /\s/.test(input[i])) i++;
    if (i >= len) break;
    const start = i;
    const ch = input[i];

    if (ch === "(") {
      out.push({ type: "lparen", raw: "(", start, end: i + 1 });
      i++;
      continue;
    }
    if (ch === ")") {
      out.push({ type: "rparen", raw: ")", start, end: i + 1 });
      i++;
      continue;
    }
    if (ch === "-" && input[i + 1] === "(") {
      out.push({ type: "minus", raw: "-", start, end: i + 1 });
      i++;
      continue;
    }
    if (ch === '"' || (ch === "-" && input[i + 1] === '"')) {
      if (ch === "-") {
        out.push({ type: "minus", raw: "-", start, end: i + 1 });
        i++;
      }
      const qStart = i;
      i++;
      while (i < len && input[i] !== '"') i++;
      if (i < len && input[i] === '"') i++;
      out.push({ type: "word", raw: input.slice(qStart, i), start: qStart, end: i, quoted: true });
      continue;
    }

    let inQuotes = false;
    let matchedGroup = false;
    while (i < len) {
      const c = input[i];
      if (c === '"') {
        inQuotes = !inQuotes;
        i++;
        continue;
      }
      if (!inQuotes) {
        if (c === "(" && i > start && input[i - 1] === ":") {
          const prefix = input.slice(start, i - 1);
          const negated = prefix.startsWith("-");
          const key = negated ? prefix.slice(1) : prefix;
          if (/^[a-z0-9_]+$/i.test(key) && !URL_SCHEMES.has(key.toLowerCase())) {
            const gStart = i + 1;
            let depth = 1;
            let gQuotes = false;
            i++;
            while (i < len && depth > 0) {
              const gc = input[i];
              if (gc === '"') gQuotes = !gQuotes;
              else if (!gQuotes) {
                if (gc === "(") depth++;
                else if (gc === ")") depth--;
              }
              i++;
            }
            const gEnd = depth === 0 ? i - 1 : i;
            out.push({
              type: "field_group",
              raw: input.slice(start, i),
              start,
              end: i,
              negated,
              key,
              valuesRaw: input.slice(gStart, gEnd),
            });
            matchedGroup = true;
            break;
          }
        }
        if (/\s/.test(c) || c === "(" || c === ")") break;
      }
      i++;
    }

    if (matchedGroup) continue;
    const raw = input.slice(start, i);
    if (raw === "AND" || raw === "&&") out.push({ type: "and", raw, start, end: i });
    else if (raw === "OR" || raw === "||") out.push({ type: "or", raw, start, end: i });
    else if (raw === "NOT") out.push({ type: "not", raw, start, end: i });
    else if (raw === "-") out.push({ type: "minus", raw, start, end: i });
    else out.push({ type: "word", raw, start, end: i, quoted: false });
  }

  return out;
}

function unquote(value: string): string {
  return value.length >= 2 && value.startsWith('"') && value.endsWith('"') ? value.slice(1, -1) : value;
}

function parseGroupValues(raw: string): string[] {
  const values: string[] = [];
  let current = "";
  let inQuotes = false;
  const flush = () => {
    const cleaned = unquote(current.trim()).trim();
    current = "";
    if (!cleaned || /^(?:or|and)$/i.test(cleaned)) return;
    if (!values.some((v) => v.toLowerCase() === cleaned.toLowerCase())) values.push(cleaned);
  };
  for (const ch of raw) {
    if (ch === '"') {
      inQuotes = !inQuotes;
      current += ch;
    } else if (!inQuotes && (ch === "," || ch === "|" || /\s/.test(ch))) {
      flush();
    } else {
      current += ch;
    }
  }
  flush();
  return values;
}

function splitFilterToken(token: string): [string, string] | null {
  if (token.startsWith('"')) return null;
  const idx = token.indexOf(":");
  if (idx <= 0) return null;
  const key = token.slice(0, idx);
  if (!/^[a-z0-9_]+$/i.test(key) || /^\d+$/.test(key) || URL_SCHEMES.has(key.toLowerCase())) return null;
  return [key, token.slice(idx + 1)];
}

export function parseCaperQL(raw: string): ParsedCaperQL {
  const tokens = tokenize(raw);
  let pos = 0;
  const corrections: Array<{ start: number; end: number; from: string; to: string }> = [];
  const positiveHas: string[] = [];
  const highlightTerms: string[] = [];

  const peek = () => tokens[pos];
  const next = () => tokens[pos++];

  const buildSinglePredicate = (
    key: string,
    cleaned: string,
    start: number,
    end: number,
    negated: boolean,
  ): CaperQLNode | null => {
    const kl = key.toLowerCase();
    const vl = cleaned.toLowerCase();

    if (kl === "from" || (kl === "author" && !["user", "guest", "bot", "webhook"].includes(vl))) {
      const target = cleaned.replace(/^@/, "").trim();
      return target ? { type: "pred", pred: { kind: "from", value: target } } : null;
    }
    if (kl === "author" || kl === "author_type" || kl === "authortype") {
      const norm = normalizeAuthorTypeValue(cleaned);
      if (norm) return { type: "pred", pred: { kind: "author", value: norm } };
      const sug = suggestFromList(cleaned, ["user", "guest", "bot"], 1);
      if (sug) {
        corrections.push({ start, end, from: raw.slice(start, end), to: `${negated ? "-" : ""}author:${sug}` });
      }
      return null;
    }
    if (kl === "in" || kl === "channel") {
      if (vl === "thread" || vl === "threads") {
        return { type: "pred", pred: { kind: "thread", value: true } };
      }
      const target = cleaned.replace(/^#/, "").trim();
      return target ? { type: "pred", pred: { kind: "in", value: target } } : null;
    }
    if (kl === "with" || kl === "to") {
      const target = cleaned.replace(/^@/, "").trim();
      if (!target) return null;
      if (kl === "to" && target.toLowerCase() === "me") {
        return { type: "pred", pred: { kind: "mentions", value: "me" } };
      }
      return { type: "pred", pred: { kind: "in", value: `@${target}` } };
    }
    if (kl === "mentions" || kl === "mention") {
      const target = cleaned.replace(/^@/, "").trim();
      return target ? { type: "pred", pred: { kind: "mentions", value: target } } : null;
    }
    if (kl === "has" || kl === "type" || kl === "filetype") {
      const norm = normalizeHasValue(cleaned);
      if (norm) return { type: "pred", pred: { kind: "has", value: norm } };
      const sug = suggestHasValue(cleaned);
      if (sug) {
        corrections.push({ start, end, from: raw.slice(start, end), to: `${negated ? "-" : ""}${kl}:${sug}` });
      }
      return null;
    }
    if (kl === "pinned") {
      if (["true", "yes", "1"].includes(vl)) return { type: "pred", pred: { kind: "pinned", value: true } };
      if (["false", "no", "0"].includes(vl)) return { type: "pred", pred: { kind: "pinned", value: false } };
      const sug = suggestFromList(cleaned, ["true", "false"], 1);
      if (sug) {
        corrections.push({ start, end, from: raw.slice(start, end), to: `${negated ? "-" : ""}pinned:${sug}` });
      }
      return null;
    }
    if (kl === "is") {
      if (vl === "pinned" || vl === "pin") return { type: "pred", pred: { kind: "pinned", value: true } };
      if (vl === "unpinned") return { type: "pred", pred: { kind: "pinned", value: false } };
      if (vl === "thread" || vl === "threads") return { type: "pred", pred: { kind: "thread", value: true } };
      const sug = suggestFromList(cleaned, ["pinned", "unpinned", "thread"], 2);
      if (sug) {
        corrections.push({ start, end, from: raw.slice(start, end), to: `${negated ? "-" : ""}is:${sug}` });
      }
      return null;
    }
    if (kl === "before") return { type: "pred", pred: { kind: "before", value: cleaned } };
    if (kl === "after") return { type: "pred", pred: { kind: "after", value: cleaned } };
    if (kl === "during" || kl === "on") {
      return {
        type: "and",
        items: [
          { type: "pred", pred: { kind: "after", value: cleaned } },
          { type: "pred", pred: { kind: "before", value: cleaned } },
        ],
      };
    }
    return null;
  };

  const parsePrimary = (): CaperQLNode | null => {
    const tok = next();
    if (!tok) return null;
    if (tok.type === "lparen") {
      const inner = parseOr();
      if (peek()?.type === "rparen") next();
      return inner;
    }
    if (tok.type === "field_group" && tok.key && tok.valuesRaw !== undefined) {
      const values = parseGroupValues(tok.valuesRaw);
      if (values.length === 0) return null;
      const preds = values
        .map((v) => buildSinglePredicate(tok.key!, v, tok.start, tok.end, !!tok.negated))
        .filter((n): n is CaperQLNode => n !== null);
      if (preds.length > 0) {
        const node: CaperQLNode = preds.length === 1 ? preds[0] : { type: "or", items: preds };
        return tok.negated ? { type: "not", child: node } : node;
      }
      const sugKey = suggestFilterKey(tok.key);
      if (sugKey) {
        corrections.push({
          start: tok.start,
          end: tok.end,
          from: tok.raw,
          to: `${tok.negated ? "-" : ""}${sugKey}:(${tok.valuesRaw})`,
        });
      }
      return { type: "pred", pred: { kind: "text", value: tok.raw, exact: false } };
    }
    if (tok.type === "word") {
      if (tok.quoted) {
        const phrase = unquote(tok.raw).trim();
        return phrase ? { type: "pred", pred: { kind: "text", value: phrase, exact: true } } : null;
      }
      const negated = tok.raw.startsWith("-") && tok.raw.length > 1;
      const body = negated ? tok.raw.slice(1) : tok.raw;
      const pair = splitFilterToken(body);
      if (pair) {
        const [key, value] = pair;
        const cleaned = unquote(value).trim();
        if (!cleaned) return null;
        const node = buildSinglePredicate(key, cleaned, tok.start, tok.end, negated);
        if (node) return negated ? { type: "not", child: node } : node;
        const sugKey = suggestFilterKey(key);
        if (sugKey) {
          corrections.push({
            start: tok.start,
            end: tok.end,
            from: tok.raw,
            to: `${negated ? "-" : ""}${sugKey}:${value}`,
          });
        }
      }
      const textNode: CaperQLNode = { type: "pred", pred: { kind: "text", value: body, exact: false } };
      return negated ? { type: "not", child: textNode } : textNode;
    }
    return null;
  };

  const parseUnary = (): CaperQLNode | null => {
    const t = peek();
    if (t && (t.type === "not" || t.type === "minus")) {
      next();
      const child = parseUnary();
      return child ? { type: "not", child } : null;
    }
    return parsePrimary();
  };

  const parseAnd = (): CaperQLNode | null => {
    const items: CaperQLNode[] = [];
    while (peek()) {
      const t = peek()!;
      if (t.type === "rparen" || t.type === "or") break;
      if (t.type === "and") {
        next();
        continue;
      }
      const node = parseUnary();
      if (node) items.push(node);
      else break;
    }
    if (items.length === 0) return null;
    return items.length === 1 ? items[0] : { type: "and", items };
  };

  const parseOr = (): CaperQLNode | null => {
    const first = parseAnd();
    if (!first) return null;
    const items: CaperQLNode[] = [first];
    while (peek()?.type === "or") {
      next();
      const right = parseAnd();
      if (right) items.push(right);
    }
    return items.length === 1 ? items[0] : { type: "or", items };
  };

  const ast = parseOr();

  // Collect positive `has:` tags and positive free-text highlight terms
  const walk = (node: CaperQLNode, neg: boolean) => {
    if (node.type === "not") {
      walk(node.child, !neg);
    } else if (node.type === "and" || node.type === "or") {
      for (const item of node.items) walk(item, neg);
    } else if (!neg) {
      if (node.pred.kind === "has" && !positiveHas.includes(node.pred.value)) {
        positiveHas.push(node.pred.value);
      } else if (node.pred.kind === "text" && node.pred.value.length >= 2) {
        if (!highlightTerms.includes(node.pred.value)) highlightTerms.push(node.pred.value);
      }
    }
  };
  if (ast) walk(ast, false);

  let didYouMean: CaperQLDidYouMean | null = null;
  if (corrections.length > 0) {
    const sorted = [...corrections].sort((a, b) => a.start - b.start);
    let rebuilt = "";
    let cursor = 0;
    const unique: CaperQLCorrection[] = [];
    for (const c of sorted) {
      if (c.start < cursor || c.end > raw.length) continue;
      rebuilt += raw.slice(cursor, c.start) + c.to;
      cursor = c.end;
      unique.push({ from: c.from, to: c.to });
    }
    rebuilt += raw.slice(cursor);
    if (unique.length > 0 && rebuilt !== raw) {
      didYouMean = { query: rebuilt, corrections: unique };
    }
  }

  return { ast, didYouMean, positiveHas, highlightTerms };
}

export function detectCaperQLTypos(raw: string): CaperQLDidYouMean | null {
  return parseCaperQL(raw).didYouMean;
}

function fieldValueKind(keyLower: string): HighlightSpanKind {
  switch (keyLower) {
    case "from":
    case "mentions":
    case "mention":
    case "with":
    case "to":
      return "user";
    case "in":
    case "channel":
      return "channel";
    case "has":
    case "type":
    case "filetype":
      return "media";
    default:
      return "value";
  }
}

/**
 * Clean, text-only syntax colorizer for a native `<input>` backdrop.
 * Preserves 100% identical character widths and native Ctrl/Cmd+A, selection, copy/paste.
 */
export function tokenizeCaperQLForHighlight(raw: string): HighlightSpan[] {
  if (!raw) return [];
  const spans: HighlightSpan[] = [];
  let i = 0;
  const len = raw.length;
  const groupKeyStack: (string | null)[] = [];
  let pendingGroupKey: string | null = null;

  const push = (text: string, kind: HighlightSpanKind) => {
    if (!text) return;
    const prev = spans[spans.length - 1];
    if (prev && prev.kind === kind) prev.text += text;
    else spans.push({ text, kind });
  };

  const activeGroupKey = () => {
    for (let k = groupKeyStack.length - 1; k >= 0; k--) {
      if (groupKeyStack[k] !== null) return groupKeyStack[k];
    }
    return null;
  };

  const classifyFieldVal = (kl: string, val: string): HighlightSpanKind => {
    if (
      (kl === "has" || kl === "type" || kl === "filetype") &&
      val &&
      !val.startsWith("(") &&
      !normalizeHasValue(unquote(val)) &&
      suggestHasValue(unquote(val))
    ) {
      return "typo";
    }
    if (
      kl === "is" &&
      val &&
      !["pinned", "pin", "unpinned", "thread", "threads"].includes(unquote(val).toLowerCase()) &&
      suggestFromList(unquote(val), ["pinned", "unpinned", "thread"], 2)
    ) {
      return "typo";
    }
    return fieldValueKind(kl);
  };

  while (i < len) {
    const ch = raw[i];
    if (/\s/.test(ch)) {
      pendingGroupKey = null;
      let end = i + 1;
      while (end < len && /\s/.test(raw[end])) end++;
      push(raw.slice(i, end), "plain");
      i = end;
      continue;
    }
    if (ch === "(") {
      groupKeyStack.push(pendingGroupKey);
      pendingGroupKey = null;
      push(ch, "paren");
      i++;
      continue;
    }
    if (ch === ")") {
      pendingGroupKey = null;
      if (groupKeyStack.length > 0) groupKeyStack.pop();
      push(ch, "paren");
      i++;
      continue;
    }
    if (activeGroupKey() && (ch === "," || ch === "|")) {
      pendingGroupKey = null;
      push(ch, "paren");
      i++;
      continue;
    }
    if (ch === '"') {
      pendingGroupKey = null;
      let end = i + 1;
      while (end < len && raw[end] !== '"') end++;
      if (end < len) end++;
      const seg = raw.slice(i, end);
      const gk = activeGroupKey();
      push(seg, gk ? classifyFieldVal(gk, seg) : "quote");
      i = end;
      continue;
    }

    pendingGroupKey = null;
    const gk = activeGroupKey();
    // Read contiguous non-space/non-paren segment (allowing quoted values like `from:"Leslie Knope"`)
    let end = i;
    let inQuotes = false;
    while (end < len) {
      const c = raw[end];
      if (c === '"') {
        inQuotes = !inQuotes;
        end++;
        continue;
      }
      if (!inQuotes && (/\s/.test(c) || c === "(" || c === ")" || (gk && (c === "," || c === "|")))) break;
      end++;
    }
    const seg = raw.slice(i, end);

    if (seg === "OR" || seg === "AND" || seg === "NOT" || seg === "||" || seg === "&&") {
      push(seg, "operator");
      i = end;
      continue;
    }

    if (gk) {
      const neg = seg.startsWith("-") && seg.length > 1;
      const body = neg ? seg.slice(1) : seg;
      if (neg) push("-", "neg");
      push(body, classifyFieldVal(gk, body));
      i = end;
      continue;
    }

    const neg = seg.startsWith("-") && seg.length > 1;
    const body = neg ? seg.slice(1) : seg;
    const pair = splitFilterToken(body);

    if (pair) {
      const [key, val] = pair;
      const kl = key.toLowerCase();
      if (KNOWN_FILTER_KEYS.has(kl)) {
        if (neg) push("-", "neg");
        push(`${key}:`, "key");
        if (!val && raw[end] === "(") {
          pendingGroupKey = kl;
        } else if (val) {
          push(val, classifyFieldVal(kl, val));
        }
        i = end;
        continue;
      }
      const suggestedKey = suggestFilterKey(key);
      if (suggestedKey) {
        if (neg) push("-", "neg");
        push(`${key}:`, "typo");
        if (!val && raw[end] === "(") {
          pendingGroupKey = suggestedKey;
        } else if (val) {
          push(val, classifyFieldVal(suggestedKey, val));
        }
        i = end;
        continue;
      }
    }

    if (neg) {
      push("-", "neg");
      push(body, "plain");
    } else {
      push(seg, "plain");
    }
    i = end;
  }

  return spans;
}

/** Lightweight English inflection normalizer so `staying` matches `stayin'`, `waffles` matches `waffle`, etc. */
export function normalizeStem(word: string): string {
  const clean = word
    .toLowerCase()
    .replace(/['’`]/g, "")
    .replace(/[^a-z0-9]/g, "");
  if (clean.length <= 3) return clean;
  if (clean.endsWith("ing") && clean.length > 5) return clean.slice(0, -3);
  if (clean.endsWith("in") && clean.length > 4) return clean.slice(0, -2);
  if (clean.endsWith("ies") && clean.length > 5) return `${clean.slice(0, -3)}y`;
  if (clean.endsWith("es") && clean.length > 4) return clean.slice(0, -2);
  if (clean.endsWith("ed") && clean.length > 4) return clean.slice(0, -2);
  if (clean.endsWith("s") && !clean.endsWith("ss") && clean.length > 3) return clean.slice(0, -1);
  return clean;
}

export function extractNormalizedWords(text: string): string[] {
  return text
    .toLowerCase()
    .replace(/['’`]/g, "")
    .split(/[^a-z0-9]+/)
    .filter(Boolean);
}

/**
 * Typo-tolerant & stem-aware word matcher:
 * - `"staying"` matches `"stayin’"` (both normalize to stem `"stay"` AND edit distance = 1!)
 * - `"waffle"` matches `"waffles"`
 * - `"magnets"` matches `"magnet"`
 */
export function fuzzyWordMatches(term: string, textLower: string, words: readonly string[]): boolean {
  const clean = term.toLowerCase().replace(/['’`]/g, "");
  if (!clean) return true;
  if (textLower.includes(clean)) return true;
  const termStem = normalizeStem(clean);
  const maxDist = clean.length >= 7 ? 2 : clean.length >= 4 ? 1 : 0;

  for (const w of words) {
    if (w === clean || w.startsWith(clean)) return true;
    if (termStem.length >= 3 && normalizeStem(w) === termStem) return true;
    if (maxDist > 0 && Math.abs(w.length - clean.length) <= maxDist && damerauLevenshtein(clean, w) <= maxDist) {
      return true;
    }
  }
  return false;
}

export interface EvaluableSearchDoc {
  author: string;
  authorHandle: string;
  isSelf?: boolean;
  space: string;
  channel: string;
  hasTags: readonly string[];
  mentions?: readonly string[];
  pinned?: boolean;
  inThread?: boolean;
  authorType?: string;
  createdAtMs: number;
  snippet: string;
  fullText: string;
  words: readonly string[];
}

const MONTH_NAMES: Record<string, number> = {
  jan: 0,
  january: 0,
  feb: 1,
  february: 1,
  mar: 2,
  march: 2,
  apr: 3,
  april: 3,
  may: 4,
  jun: 5,
  june: 5,
  jul: 6,
  july: 6,
  aug: 7,
  august: 7,
  sep: 8,
  sept: 8,
  september: 8,
  oct: 9,
  october: 9,
  nov: 10,
  november: 10,
  dec: 11,
  december: 11,
};

function utcDayEdge(year: number, monthIdx: number, day: number, start: boolean): number {
  return start ? Date.UTC(year, monthIdx, day, 0, 0, 0, 0) : Date.UTC(year, monthIdx, day, 23, 59, 59, 999);
}

function parseLocalDateBound(raw: string, startOfPeriod: boolean, nowMs = Date.now()): number | null {
  const s = raw.trim();
  if (!s) return null;
  const lower = s.toLowerCase().replace(/[\s_]+/g, "-");
  const now = new Date(nowMs);
  const y = now.getUTCFullYear();
  const m = now.getUTCMonth();
  const d = now.getUTCDate();

  if (lower === "today") return utcDayEdge(y, m, d, startOfPeriod);
  if (lower === "yesterday") return utcDayEdge(y, m, d - 1, startOfPeriod);
  if (lower === "week" || lower === "this-week") {
    const monOffset = (now.getUTCDay() + 6) % 7;
    return startOfPeriod ? utcDayEdge(y, m, d - monOffset, true) : utcDayEdge(y, m, d - monOffset + 6, false);
  }
  if (lower === "last-week") {
    const monOffset = (now.getUTCDay() + 6) % 7;
    return startOfPeriod ? utcDayEdge(y, m, d - monOffset - 7, true) : utcDayEdge(y, m, d - monOffset - 1, false);
  }
  if (lower === "month" || lower === "this-month") {
    return startOfPeriod ? Date.UTC(y, m, 1, 0, 0, 0, 0) : Date.UTC(y, m + 1, 0, 23, 59, 59, 999);
  }
  if (lower === "last-month") {
    return startOfPeriod ? Date.UTC(y, m - 1, 1, 0, 0, 0, 0) : Date.UTC(y, m, 0, 23, 59, 59, 999);
  }
  if (lower === "year" || lower === "this-year") {
    return startOfPeriod ? Date.UTC(y, 0, 1, 0, 0, 0, 0) : Date.UTC(y, 11, 31, 23, 59, 59, 999);
  }
  if (lower === "last-year") {
    return startOfPeriod ? Date.UTC(y - 1, 0, 1, 0, 0, 0, 0) : Date.UTC(y - 1, 11, 31, 23, 59, 59, 999);
  }
  const relDays = /^(\d+)d$/.exec(lower);
  if (relDays) return nowMs - Number(relDays[1]) * 86_400_000;
  const relHours = /^(\d+)h$/.exec(lower);
  if (relHours) return nowMs - Number(relHours[1]) * 3_600_000;
  if (/^\d{4}$/.test(lower)) {
    const yr = Number(lower);
    return startOfPeriod ? Date.UTC(yr, 0, 1, 0, 0, 0, 0) : Date.UTC(yr, 11, 31, 23, 59, 59, 999);
  }
  if (lower in MONTH_NAMES) {
    const mo = MONTH_NAMES[lower];
    const yr = mo <= m ? y : y - 1;
    return startOfPeriod ? Date.UTC(yr, mo, 1, 0, 0, 0, 0) : Date.UTC(yr, mo + 1, 0, 23, 59, 59, 999);
  }
  const ym = /^(\d{4})-(\d{1,2})$/.exec(lower);
  if (ym) {
    const yr = Number(ym[1]);
    const mo = Number(ym[2]) - 1;
    if (mo >= 0 && mo <= 11) {
      return startOfPeriod ? Date.UTC(yr, mo, 1, 0, 0, 0, 0) : Date.UTC(yr, mo + 1, 0, 23, 59, 59, 999);
    }
  }
  const parsed = Date.parse(s);
  if (!Number.isNaN(parsed)) {
    return startOfPeriod ? parsed : parsed + 86_399_999;
  }
  return null;
}

export function evaluateCaperQL(ast: CaperQLNode | null, doc: EvaluableSearchDoc): { matched: boolean; score: number } {
  if (!ast) return { matched: true, score: 1 };

  const evalNode = (node: CaperQLNode): { matched: boolean; score: number } => {
    switch (node.type) {
      case "and": {
        let total = 0;
        for (const item of node.items) {
          const r = evalNode(item);
          if (!r.matched) return { matched: false, score: 0 };
          total += r.score;
        }
        return { matched: true, score: total || 1 };
      }
      case "or": {
        let best = 0;
        let any = false;
        for (const item of node.items) {
          const r = evalNode(item);
          if (r.matched) {
            any = true;
            if (r.score > best) best = r.score;
          }
        }
        return { matched: any, score: best };
      }
      case "not": {
        const r = evalNode(node.child);
        return { matched: !r.matched, score: r.matched ? 0 : 1 };
      }
      case "pred": {
        const p = node.pred;
        switch (p.kind) {
          case "from": {
            const needle = p.value.toLowerCase();
            if (needle === "me") {
              const ok = Boolean(doc.isSelf) || doc.authorHandle.toLowerCase() === "me";
              return { matched: ok, score: ok ? 2 : 0 };
            }
            const ok = doc.authorHandle.toLowerCase().includes(needle) || doc.author.toLowerCase().includes(needle);
            return { matched: ok, score: ok ? 2 : 0 };
          }
          case "in": {
            const needle = p.value.toLowerCase();
            const ok = doc.channel.toLowerCase().includes(needle) || doc.space.toLowerCase().includes(needle);
            return { matched: ok, score: ok ? 2 : 0 };
          }
          case "mentions": {
            const needle = p.value.toLowerCase();
            const ok =
              (doc.mentions ?? []).some((m) => m.toLowerCase().includes(needle)) || doc.fullText.includes(`@${needle}`);
            return { matched: ok, score: ok ? 2 : 0 };
          }
          case "has": {
            const ok = doc.hasTags.includes(p.value);
            return { matched: ok, score: ok ? 2 : 0 };
          }
          case "author": {
            const ok = (doc.authorType ?? "user") === p.value;
            return { matched: ok, score: ok ? 1 : 0 };
          }
          case "pinned": {
            const ok = Boolean(doc.pinned) === p.value;
            return { matched: ok, score: ok ? 1 : 0 };
          }
          case "thread": {
            const ok = Boolean(doc.inThread) === p.value;
            return { matched: ok, score: ok ? 1 : 0 };
          }
          case "after": {
            const ts = parseLocalDateBound(p.value, true);
            const ok = ts === null ? true : doc.createdAtMs >= ts;
            return { matched: ok, score: ok ? 1 : 0 };
          }
          case "before": {
            const ts = parseLocalDateBound(p.value, false);
            const ok = ts === null ? true : doc.createdAtMs <= ts;
            return { matched: ok, score: ok ? 1 : 0 };
          }
          case "text": {
            if (p.exact) {
              const needle = p.value.toLowerCase().replace(/['’`]/g, "");
              const normFull = doc.fullText.replace(/['’`]/g, "");
              const ok = normFull.includes(needle);
              return { matched: ok, score: ok ? 5 : 0 };
            }
            if (p.value.endsWith("*") && p.value.length >= 3 && !p.value.slice(0, -1).includes("*")) {
              const prefix = p.value.slice(0, -1).toLowerCase();
              const ok = doc.words.some((w) => w.startsWith(prefix));
              return { matched: ok, score: ok ? 4 : 0 };
            }
            const ok = fuzzyWordMatches(p.value, doc.fullText, doc.words);
            if (!ok) return { matched: false, score: 0 };
            const snippetHit = doc.snippet
              .toLowerCase()
              .replace(/['’`]/g, "")
              .includes(p.value.toLowerCase().replace(/['’`]/g, ""));
            return { matched: true, score: snippetHit ? 4 : 2 };
          }
        }
      }
    }
  };

  return evalNode(ast);
}
