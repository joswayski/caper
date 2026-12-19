/** Readable text for the API's DM refusal codes; the server text is lowercase. */
export const directMessageErrors: Record<string, string> = {
  dm_not_accepted: "This person isn’t accepting direct messages.",
  dm_blocked: "You blocked this person. Unblock them to message them.",
  dm_review_account:
    "We got complaints from a few people, so this review account can only message the Caper team. Please message @grok.",
};
