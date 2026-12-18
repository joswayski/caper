import { describe, expect, it } from "vitest";
import {
  detectCaperQLTypos,
  evaluateCaperQL,
  extractNormalizedWords,
  fuzzyWordMatches,
  parseCaperQL,
  tokenizeCaperQLForHighlight,
  type EvaluableSearchDoc,
} from "./caperql";

function makeDoc(partial: Partial<EvaluableSearchDoc> & { snippet: string }): EvaluableSearchDoc {
  const fullText =
    `${partial.snippet} ${partial.author ?? "Ron"} ${partial.space ?? "Parks & Rec"} ${partial.channel ?? "#jjs-diner"}`.toLowerCase();
  return {
    author: partial.author ?? "Ron",
    authorHandle: partial.authorHandle ?? "ron",
    isSelf: partial.isSelf,
    space: partial.space ?? "Parks & Rec",
    channel: partial.channel ?? "#jjs-diner",
    hasTags: partial.hasTags ?? [],
    mentions: partial.mentions ?? [],
    pinned: partial.pinned ?? false,
    inThread: partial.inThread ?? false,
    authorType: partial.authorType ?? "user",
    createdAtMs: partial.createdAtMs ?? Date.UTC(2026, 11, 18),
    snippet: partial.snippet,
    fullText,
    words: extractNormalizedWords(fullText),
  };
}

describe("CaperQL parser, evaluator, and typo hints", () => {
  it("evaluates grouped OR filters like from:(ron OR leslie)", () => {
    const parsed = parseCaperQL("from:(ron OR leslie) waffles");
    const ronDoc = makeDoc({ author: "Ron", authorHandle: "ron", snippet: "Give me waffles and bacon." });
    const leslieDoc = makeDoc({ author: "Leslie", authorHandle: "leslie", snippet: "Friends, waffles, work." });
    const jerryDoc = makeDoc({ author: "Jerry", authorHandle: "jerry", snippet: "Waffles at Monk's." });

    expect(evaluateCaperQL(parsed.ast, ronDoc).matched).toBe(true);
    expect(evaluateCaperQL(parsed.ast, leslieDoc).matched).toBe(true);
    expect(evaluateCaperQL(parsed.ast, jerryDoc).matched).toBe(false);
  });

  it("evaluates negation with - and NOT", () => {
    const parsed = parseCaperQL("-from:jerry NOT has:emoji waffles");
    const leslieDoc = makeDoc({ author: "Leslie", authorHandle: "leslie", snippet: "Waffles time" });
    const jerryDoc = makeDoc({ author: "Jerry", authorHandle: "jerry", snippet: "Waffles time" });
    const emojiDoc = makeDoc({
      author: "Leslie",
      authorHandle: "leslie",
      hasTags: ["emoji"],
      snippet: "Waffles time",
    });

    expect(evaluateCaperQL(parsed.ast, leslieDoc).matched).toBe(true);
    expect(evaluateCaperQL(parsed.ast, jerryDoc).matched).toBe(false);
    expect(evaluateCaperQL(parsed.ast, emojiDoc).matched).toBe(false);
  });

  it("matches staying alive against stayin' alive via stem and fuzzy matching", () => {
    const doc = makeDoc({
      author: "Michael",
      authorHandle: "michael",
      snippet: "First I was afraid, I was petrified... Ah, ah, ah, ah, stayin’ alive, stayin’ alive!",
    });
    expect(fuzzyWordMatches("staying", doc.fullText, doc.words)).toBe(true);
    const parsed = parseCaperQL("staying alive");
    expect(evaluateCaperQL(parsed.ast, doc).matched).toBe(true);
  });

  it("detects filter key and value typos like form:ron and has:vidoe", () => {
    const dym = detectCaperQLTypos("form:ron has:vidoe waffles");
    expect(dym).toEqual({
      query: "from:ron has:video waffles",
      corrections: [
        { from: "form:ron", to: "from:ron" },
        { from: "has:vidoe", to: "has:video" },
      ],
    });
  });

  it("detects grouped key typos like form:(ron OR leslie)", () => {
    const dym = detectCaperQLTypos("form:(ron OR leslie)");
    expect(dym?.query).toBe("from:(ron OR leslie)");
  });

  it("supports Slack-style quotes, explicit AND, prefix wildcards, and type: filters", () => {
    const parsed = parseCaperQL(`type:pdf "quarterly budget" waffl* AND bacon`);
    const matchDoc = makeDoc({
      hasTags: ["file"],
      snippet: "Quarterly budget note: bring waffles and bacon.",
    });
    const badPhraseDoc = makeDoc({
      hasTags: ["file"],
      snippet: "Budget for quarterly review: waffles and bacon.",
    });
    expect(evaluateCaperQL(parsed.ast, matchDoc).matched).toBe(true);
    expect(evaluateCaperQL(parsed.ast, badPhraseDoc).matched).toBe(false);
  });

  it("tokenizes syntax spans without losing characters and highlights users, channels, and media values", () => {
    const input = `from:(ron OR leslie) in:#jjs-diner with:@sarah -type:pdf "marine biologist" form:jerry`;
    const spans = tokenizeCaperQLForHighlight(input);
    expect(spans.map((s) => s.text).join("")).toBe(input);
    expect(spans.some((s) => s.kind === "key" && s.text === "from:")).toBe(true);
    expect(spans.some((s) => s.kind === "user" && s.text === "ron")).toBe(true);
    expect(spans.some((s) => s.kind === "user" && s.text === "leslie")).toBe(true);
    expect(spans.some((s) => s.kind === "user" && s.text === "@sarah")).toBe(true);
    expect(spans.some((s) => s.kind === "channel" && s.text === "#jjs-diner")).toBe(true);
    expect(spans.some((s) => s.kind === "media" && s.text === "pdf")).toBe(true);
    expect(spans.some((s) => s.kind === "operator" && s.text === "OR")).toBe(true);
    expect(spans.some((s) => s.kind === "neg" && s.text === "-")).toBe(true);
    expect(spans.some((s) => s.kind === "typo" && s.text === "form:")).toBe(true);
  });

  it("matches from:me strictly against isSelf without matching substrings like Kramer", () => {
    const parsed = parseCaperQL("from:me");
    const kramerDoc = makeDoc({ author: "Kramer", authorHandle: "kramer", isSelf: false, snippet: "yeehaw" });
    const myDoc = makeDoc({ author: "You", authorHandle: "you", isSelf: true, snippet: "tomato soup" });
    expect(evaluateCaperQL(parsed.ast, kramerDoc).matched).toBe(false);
    expect(evaluateCaperQL(parsed.ast, myDoc).matched).toBe(true);
  });
});
