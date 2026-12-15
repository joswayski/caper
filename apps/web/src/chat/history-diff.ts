/**
 * Edit-history highlights matching `shared/messages/history_diff.rs` and
 * `shared/messages/history-diff-cases.json`: lines are diffed first with Myers,
 * changed line blocks are realigned by similarity, paired lines are diffed by
 * words, and unpaired lines are highlighted whole.
 */

type Change = 0 | 1 | 2; // 0 = same, 1 = removed, 2 = added
type Span = [start: number, end: number];
export type DiffRun = [text: string, highlighted: boolean];

const SAME: Change = 0;
const REMOVED: Change = 1;
const ADDED: Change = 2;

const JS_SPACE = /^[\s\ufeff]$/;
const EXTENDED_WORD =
  /^[a-zA-Z0-9_\u00AD\u00C0-\u00D6\u00D8-\u00F6\u00F8-\u02C6\u02C8-\u02D7\u02DE-\u02FF\u1E00-\u1EFF]$/;

function isJsSpace(ch: string): boolean {
  return ch !== "\u0085" && JS_SPACE.test(ch);
}

function splitLines(text: string): Span[] {
  const out: Span[] = [];
  let start = 0;
  for (let i = 0; i < text.length; i++) {
    if (text.charCodeAt(i) === 10) {
      out.push([start, i + 1]);
      start = i + 1;
    }
  }
  if (start < text.length) out.push([start, text.length]);
  return out;
}

function stripTrailingNewline(text: string, span: Span): Span {
  let end = span[1];
  if (end > span[0] && text.charCodeAt(end - 1) === 10) {
    end--;
    if (end > span[0] && text.charCodeAt(end - 1) === 13) end--;
  }
  return [span[0], end];
}

function tokenizeWords(text: string): Span[] {
  const out: Span[] = [];
  let i = 0;
  while (i < text.length) {
    const start = i;
    const ch = text[i];
    if (ch === "\r" && text[i + 1] === "\n") {
      i += 2;
    } else if (EXTENDED_WORD.test(ch)) {
      i++;
      while (i < text.length && EXTENDED_WORD.test(text[i])) i++;
    } else if (isJsSpace(ch) && ch !== "\n" && ch !== "\r") {
      i++;
      while (i < text.length && isJsSpace(text[i]) && text[i] !== "\n" && text[i] !== "\r") i++;
    } else {
      const code = text.codePointAt(i)!;
      i += code > 0xffff ? 2 : 1;
    }
    out.push([start, i]);
  }
  return out;
}

interface Component {
  count: number;
  change: Change;
  previous: number;
}

interface Path {
  old: number;
  last: number;
}

function myers(oldTokens: string[], newTokens: string[]): [number, Change][] {
  const oldLen = oldTokens.length;
  const newLen = newTokens.length;
  const components: Component[] = [];

  const extract = (path: Path, diagonal: number): number => {
    let o = path.old;
    let n = path.old - diagonal;
    let common = 0;
    while (n + 1 < newLen && o + 1 < oldLen && oldTokens[o + 1] === newTokens[n + 1]) {
      n++;
      o++;
      common++;
    }
    if (common > 0) {
      components.push({ count: common, change: SAME, previous: path.last });
      path.last = components.length - 1;
    }
    path.old = o;
    return n;
  };

  const addToPath = (path: Path, change: Change, step: number): Path => {
    const last = path.last >= 0 ? components[path.last] : undefined;
    if (last && last.change === change) {
      components.push({ count: last.count + 1, change, previous: last.previous });
    } else {
      components.push({ count: 1, change, previous: path.last });
    }
    return { old: path.old + step, last: components.length - 1 };
  };

  const maxEdit = oldLen + newLen;
  const offset = maxEdit + 1;
  const best: (Path | undefined)[] = Array.from({ length: 2 * offset + 1 });
  const seed: Path = { old: -1, last: -1 };
  const initialN = extract(seed, 0);
  let finished = -1;

  if (seed.old + 1 >= oldLen && initialN + 1 >= newLen) {
    finished = seed.last;
  } else {
    best[offset] = seed;
    let minDiag = -Infinity;
    let maxDiag = Infinity;
    search: for (let edit = 1; edit <= maxEdit; edit++) {
      const startDiag = Math.max(minDiag, -edit);
      const endDiag = Math.min(maxDiag, edit);
      for (let diag = startDiag; diag <= endDiag; diag += 2) {
        const remove = best[diag - 1 + offset];
        best[diag - 1 + offset] = undefined;
        const add = best[diag + 1 + offset];
        const canAdd = add !== undefined && add.old - diag >= 0 && add.old - diag < newLen;
        const canRemove = remove !== undefined && remove.old + 1 < oldLen;
        if (!canAdd && !canRemove) {
          best[diag + offset] = undefined;
          continue;
        }
        const adds = !canRemove || (canAdd && remove!.old < add!.old);
        const path = adds ? addToPath(add!, ADDED, 0) : addToPath(remove!, REMOVED, 1);
        const n = extract(path, diag);
        if (path.old + 1 >= oldLen && n + 1 >= newLen) {
          finished = path.last;
          break search;
        }
        best[diag + offset] = path;
        if (path.old + 1 >= oldLen) maxDiag = Math.min(maxDiag, diag - 1);
        if (n + 1 >= newLen) minDiag = Math.max(minDiag, diag + 1);
      }
    }
  }

  const out: [number, Change][] = [];
  for (let idx = finished; idx >= 0;) {
    const comp = components[idx];
    out.push([comp.count, comp.change]);
    idx = comp.previous;
  }
  out.reverse();
  return out;
}

function stripSpace(line: string): string {
  let out = "";
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (!isJsSpace(ch)) out += ch;
  }
  return out;
}

function similarity(a: string, b: string): number {
  if (a === b) return 1;
  const longest = Math.max(a.length, b.length);
  const shortest = Math.min(a.length, b.length);
  if (shortest === 0) return 0;
  let prefix = 0;
  while (prefix < shortest && a.charCodeAt(prefix) === b.charCodeAt(prefix)) prefix++;
  let suffix = 0;
  const maxSuffix = shortest - prefix;
  while (suffix < maxSuffix && a.charCodeAt(a.length - 1 - suffix) === b.charCodeAt(b.length - 1 - suffix)) {
    suffix++;
  }
  return (prefix + suffix) / longest;
}

function realign(
  oldTokens: string[],
  newTokens: string[],
  delStart: number,
  delEnd: number,
  addStart: number,
  addEnd: number,
): [number | undefined, number | undefined][] {
  const deletions = delEnd - delStart;
  const additions = addEnd - addStart;
  const pairs = Math.min(deletions, additions);
  const surplus = Math.abs(deletions - additions);
  let offset = 0;

  if (pairs > 0 && surplus > 0 && pairs * (surplus + 1) <= 4096) {
    const oldStripped = Array.from({ length: deletions }, (_, i) => stripSpace(oldTokens[delStart + i]));
    const newStripped = Array.from({ length: additions }, (_, i) => stripSpace(newTokens[addStart + i]));
    const longer = additions > deletions;
    let best = -1;
    for (let candidate = 0; candidate <= surplus; candidate++) {
      let score = 0;
      for (let pair = 0; pair < pairs; pair++) {
        const d = longer ? pair : pair + candidate;
        const a = longer ? pair + candidate : pair;
        score += similarity(oldStripped[d], newStripped[a]);
      }
      if (candidate === 0) best = score + pairs * 0.5;
      else if (score > best) {
        best = score;
        offset = candidate;
      }
    }
  }

  const skipOld = additions > deletions ? 0 : offset;
  const skipNew = additions > deletions ? offset : 0;
  const out: [number | undefined, number | undefined][] = [];
  for (let i = 0; i < skipOld; i++) out.push([delStart + i, undefined]);
  for (let i = 0; i < skipNew; i++) out.push([undefined, addStart + i]);
  if (offset === 0) {
    const max = Math.max(deletions, additions);
    for (let i = 0; i < max; i++) {
      out.push([i < deletions ? delStart + i : undefined, i < additions ? addStart + i : undefined]);
    }
  } else {
    for (let i = 0; i < pairs; i++) out.push([delStart + skipOld + i, addStart + skipNew + i]);
    for (let i = skipOld + pairs; i < deletions; i++) out.push([delStart + i, undefined]);
    for (let i = skipNew + pairs; i < additions; i++) out.push([undefined, addStart + i]);
  }
  return out;
}

function markWords(
  before: string,
  oldSpan: Span,
  after: string,
  newSpan: Span,
  oldFlags: boolean[],
  newFlags: boolean[],
) {
  const [oStart, oEnd] = stripTrailingNewline(before, oldSpan);
  const [nStart, nEnd] = stripTrailingNewline(after, newSpan);
  if (oEnd - oStart > 8000 || nEnd - nStart > 8000) return;

  const oldSlice = before.slice(oStart, oEnd);
  const newSlice = after.slice(nStart, nEnd);
  const oldWords = tokenizeWords(oldSlice);
  const newWords = tokenizeWords(newSlice);
  const oldTokens = oldWords.map(([s, e]) => oldSlice.slice(s, e));
  const newTokens = newWords.map(([s, e]) => newSlice.slice(s, e));

  let o = 0;
  let n = 0;
  for (const [count, change] of myers(oldTokens, newTokens)) {
    if (change === SAME) {
      o += count;
      n += count;
    } else if (change === REMOVED) {
      oldFlags.fill(true, oStart + oldWords[o][0], oStart + oldWords[o + count - 1][1]);
      o += count;
    } else {
      newFlags.fill(true, nStart + newWords[n][0], nStart + newWords[n + count - 1][1]);
      n += count;
    }
  }
}

function toRuns(text: string, flags: boolean[]): DiffRun[] {
  const out: DiffRun[] = [];
  for (let start = 0, end = 0; start < text.length; start = end) {
    while (end < text.length && flags[end] === flags[start]) end++;
    out.push([text.slice(start, end), flags[start]]);
  }
  return out;
}

export function historyDiffHighlights(before: string, after: string): { old: DiffRun[]; new: DiffRun[] } {
  const oldFlags: boolean[] = Array.from({ length: before.length }, () => false);
  const newFlags: boolean[] = Array.from({ length: after.length }, () => false);

  if (before !== after) {
    const oldLines = splitLines(before);
    const newLines = splitLines(after);
    const oldTokens = oldLines.map(([s, e]) => before.slice(s, e));
    const newTokens = newLines.map(([s, e]) => after.slice(s, e));

    const blocks: [number, number, number, number][] = [];
    let o = 0;
    let n = 0;
    let open: [number, number] | undefined;
    for (const [count, change] of myers(oldTokens, newTokens)) {
      if (change === SAME) {
        if (open) {
          blocks.push([open[0], o, open[1], n]);
          open = undefined;
        }
        o += count;
        n += count;
      } else {
        open ??= [o, n];
        if (change === REMOVED) o += count;
        else n += count;
      }
    }
    if (open) blocks.push([open[0], o, open[1], n]);

    for (const [dStart, dEnd, aStart, aEnd] of blocks) {
      for (const [d, a] of realign(oldTokens, newTokens, dStart, dEnd, aStart, aEnd)) {
        if (d !== undefined && a !== undefined) {
          markWords(before, oldLines[d], after, newLines[a], oldFlags, newFlags);
        } else if (d !== undefined) {
          oldFlags.fill(true, oldLines[d][0], oldLines[d][1]);
        } else if (a !== undefined) {
          newFlags.fill(true, newLines[a][0], newLines[a][1]);
        }
      }
    }
  }

  return { old: toRuns(before, oldFlags), new: toRuns(after, newFlags) };
}
