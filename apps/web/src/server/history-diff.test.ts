import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import { historyDiffHighlights } from "../chat/history-diff.ts";

const shared = JSON.parse(
  readFileSync(new URL("../../../../shared/messages/history-diff-cases.json", import.meta.url), "utf8"),
);

test("edit history highlights follow the shared contract", () => {
  for (const { note, before, after, ...expected } of shared.cases) {
    assert.deepEqual(historyDiffHighlights(before, after), expected, note);
  }
});
