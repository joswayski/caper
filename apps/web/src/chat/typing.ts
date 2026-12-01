import type { ChatAuthor } from "./types.ts";

/** What the row under a conversation says while people type. One person shows
 * their own typing status ("Rose is yapping…" beside their emoji); two or more
 * keep the plain wording so nobody's status speaks for the group. */
export function typingIndicator(authors: ChatAuthor[]): { label: string; emojis: string[] } {
  const names = authors.map((author) => author.name);
  if (names.length > 2) return { label: "Several people are typing…", emojis: [] };
  if (names.length === 2) return { label: `${names.join(" and ")} are typing…`, emojis: [] };
  if (!names.length) return { label: "", emojis: [] };
  const status = authors[0].typingStatus;
  const emojis = Array.isArray(status?.emojis)
    ? status.emojis.filter((emoji): emoji is string => typeof emoji === "string").slice(0, 3)
    : [];
  const verb = typeof status?.verb === "string" && status.verb.trim() ? status.verb.trim() : "typing";
  return { label: `${names[0]} is ${verb}…`, emojis };
}
