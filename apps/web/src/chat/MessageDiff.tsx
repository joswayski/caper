import { useMemo } from "react";
import { historyDiffHighlights } from "./history-diff.ts";
import type { MessageVersion } from "./types.ts";

export const ready = Promise.resolve();

export default function MessageDiff({
  before,
  after,
}: {
  messageId: string;
  before: MessageVersion;
  after: MessageVersion;
}) {
  const diff = useMemo(
    () => historyDiffHighlights(before.content.text, after.content.text),
    [before.content.text, after.content.text],
  );
  return (
    <div className="chat-code-diff">
      <div className="chat-diff-split">
        <pre className="chat-diff-pane" aria-label="Before">
          {diff.old.map(([text, changed], index) =>
            changed ? (
              <del key={index} className="chat-diff-del">
                {text}
              </del>
            ) : (
              <span key={index}>{text}</span>
            ),
          )}
        </pre>
        <pre className="chat-diff-pane" aria-label="After">
          {diff.new.map(([text, changed], index) =>
            changed ? (
              <ins key={index} className="chat-diff-ins">
                {text}
              </ins>
            ) : (
              <span key={index}>{text}</span>
            ),
          )}
        </pre>
      </div>
      <div className="sr-only">
        <p>Before: {before.content.text}</p>
        <p>After: {after.content.text}</p>
      </div>
    </div>
  );
}
