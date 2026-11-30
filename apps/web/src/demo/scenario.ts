/**
 * The homepage demo's cast and storyline. Everything here is fictional and is
 * shown only inside the labelled homepage simulation (`/demo`). The app that
 * renders it is the real one; only this data and the timing are invented.
 */

/** IDs follow the API's 12-character alphanumeric format. */
export const people = [
  { id: "demomaya0001", username: "maya", displayName: "Maya", avatarId: 0 },
  { id: "demotheo0002", username: "theo", displayName: "Theo", avatarId: 1 },
  { id: "demojune0003", username: "june", displayName: "June", avatarId: 2 },
  { id: "demoleo00004", username: "leo", displayName: "Leo", avatarId: 3 },
  { id: "demonoor0005", username: "noor", displayName: "Noor", avatarId: 14 },
  { id: "demosam00006", username: "sam", displayName: "Sam", avatarId: 27 },
] as const;

/** The visitor watches as Maya, the Caper space's owner. */
export const ME = 0;
export const [MAYA, THEO, JUNE, LEO, NOOR, SAM] = [0, 1, 2, 3, 4, 5];

export const spaces = {
  caper: { id: "democaper001", name: "Caper", icon: "/images/demo-emoji/1f913.svg" },
  iced: { id: "demoiced0001", name: "Iced out", icon: "/images/demo-spaces/dario-bling.webp" },
  smackdown: { id: "demosmack001", name: "Smackdown", icon: "/images/demo-spaces/jbl-cowboy.webp" },
};

export const channels = {
  general: { id: "demogeneral1", spaceId: spaces.caper.id, name: "general" },
  feedback: { id: "demofeedbk01", spaceId: spaces.caper.id, name: "feedback" },
  iced: { id: "demoicedchn1", spaceId: spaces.iced.id, name: "general" },
  smackdown: { id: "demosmackch1", spaceId: spaces.smackdown.id, name: "general" },
};

export const directs = {
  notes: { id: "demodmnotes1", peer: MAYA },
  theo: { id: "demodmtheo01", peer: THEO, unread: 2 },
  june: { id: "demodmjune01", peer: JUNE, unread: 0 },
};

export const meme = {
  path: "/images/demo-tiny-hat.webp",
  name: "tiny-hat.webp",
  width: 384,
  height: 384,
  alt: "A capybara wearing a tiny hat. Caption: Tiny hat. Huge energy.",
};

type ChannelKey = keyof typeof channels;

/** Already in the channels when the visitor arrives, oldest first. */
export interface SeedPost {
  ref?: string;
  channel: ChannelKey;
  person: number;
  minutesAgo: number;
  text: string;
  meme?: boolean;
  pinnedBy?: number;
  reactions?: [emoji: string, people: number[]][];
  replies?: { person: number; text: string }[];
}

export const seed: SeedPost[] = [
  {
    channel: "feedback",
    ref: "petition",
    person: JUNE,
    minutesAgo: 95,
    text: "petition for everyone to wear a tiny hat to game night",
    reactions: [["🔥", [THEO, NOOR]]],
  },
  { channel: "feedback", person: THEO, minutesAgo: 80, text: "seconded. hats mandatory" },
  { channel: "general", person: THEO, minutesAgo: 52, text: "who stole the aux. confess" },
  { channel: "general", person: JUNE, minutesAgo: 51, text: "it was me and i regret nothing" },
  { channel: "general", person: SAM, minutesAgo: 34, text: "fun fact: a group of owls is called a parliament 🦉" },
  {
    channel: "general",
    ref: "game-night",
    person: LEO,
    minutesAgo: 20,
    text: "game night at 8. who’s in? 🎲",
    pinnedBy: MAYA,
    reactions: [["👏", [THEO, JUNE, NOOR]]],
  },
  {
    channel: "general",
    ref: "meme",
    person: MAYA,
    minutesAgo: 6,
    text: "okay, this made my entire morning",
    meme: true,
    reactions: [["😂", [THEO, JUNE]]],
    replies: [{ person: LEO, text: "the HAT. i can’t" }],
  },
];

/**
 * One loop of live activity, in seconds. People in voice talk out loud, so the
 * typing comes from people outside it; the demo account (Maya) never acts.
 */
export type Step =
  | { at: number; post: { person: number; text: string; ref?: string; meme?: boolean; forward?: string } }
  | { at: number; react: { ref: string; person: number; emoji: string } }
  | { at: number; reply: { ref: string; person: number; text: string } }
  | { at: number; edit: { ref: string; text: string } }
  | { at: number; voice: { person: number; joined: boolean } }
  | { at: number; presence: { person: number; online: boolean } };

export const loopSeconds = 49;

/** Voice in #general and who is online when each loop starts. */
export const initialVoice = [THEO, JUNE];
export const initialOnline = [MAYA, THEO, JUNE, LEO, NOOR];

export const steps: Step[] = [
  { at: 1.25, react: { ref: "meme", person: LEO, emoji: "😂" } },
  { at: 2, reply: { ref: "meme", person: NOOR, text: "framing this" } },
  { at: 3, post: { person: NOOR, text: "in! sounds like the voice crew started without us" } },
  { at: 4.75, post: { person: LEO, ref: "always", text: "they ALWAYS do 😂" } },
  { at: 5.5, react: { ref: "always", person: NOOR, emoji: "💀" } },
  { at: 6, edit: { ref: "game-night", text: "game night at 8:30. who’s in? 🎲" } },
  { at: 7.5, post: { person: NOOR, text: "anyway… whose turn is it to pick the game?" } },
  { at: 9.25, post: { person: LEO, ref: "rule", text: "rule one: **nobody** lets june choose the map" } },
  { at: 10.25, react: { ref: "rule", person: NOOR, emoji: "😂" } },
  { at: 11.25, post: { person: NOOR, text: "the lava one. never again" } },
  { at: 11.75, post: { person: LEO, text: "save me a spot, hopping in voice" } },
  { at: 12.5, post: { person: NOOR, text: "_rude_. leaving me alone in here" } },
  { at: 13, voice: { person: LEO, joined: true } },
  { at: 15, presence: { person: SAM, online: true } },
  { at: 16.25, post: { person: SAM, text: "hello hello! what did i miss?" } },
  { at: 16.5, reply: { ref: "meme", person: SAM, text: "where can i get one of these hats" } },
  { at: 16.75, post: { person: NOOR, text: "bringing this over from #feedback", forward: "petition" } },
  { at: 20.25, post: { person: SAM, text: "excellent. i brought snacks 🍿" } },
  { at: 22, react: { ref: "meme", person: SAM, emoji: "❤️" } },
  { at: 24, post: { person: NOOR, text: "no promises" } },
  { at: 28.25, post: { person: SAM, text: "we’re waiting for theo’s 400-song playlist" } },
  { at: 29.5, voice: { person: THEO, joined: false } },
  { at: 30.5, post: { person: THEO, text: "it’s called having range" } },
  {
    at: 32.25,
    post: { person: NOOR, text: "i’m requesting exactly one ridiculous song: ||the capybara song, on loop||" },
  },
  {
    at: 34.75,
    post: {
      person: SAM,
      ref: "fact",
      text: "fun fact: capybaras are excellent swimmers https://en.wikipedia.org/wiki/Capybara",
    },
  },
  { at: 35, voice: { person: THEO, joined: true } },
  { at: 35.75, react: { ref: "fact", person: NOOR, emoji: "👏" } },
  { at: 36.25, post: { person: NOOR, text: "so our mascot can carry us on the water map?" } },
  { at: 37.5, post: { person: SAM, text: "joining voice to defend this theory" } },
  { at: 38.5, voice: { person: SAM, joined: true } },
  { at: 39, voice: { person: JUNE, joined: false } },
  { at: 39.25, presence: { person: JUNE, online: false } },
  { at: 42.75, post: { person: NOOR, text: "okay fine, joining. the hat really ties the whole team together" } },
  { at: 43.5, voice: { person: NOOR, joined: true } },
  { at: 44, presence: { person: JUNE, online: true } },
  { at: 45, post: { person: JUNE, ref: "cookies", text: "back with cookies. let’s gooo" } },
  { at: 45.75, react: { ref: "cookies", person: SAM, emoji: "🔥" } },
  { at: 46, voice: { person: JUNE, joined: true } },
  // The loop starts over with its first voice roster.
  { at: 48, voice: { person: LEO, joined: false } },
  { at: 48.25, voice: { person: NOOR, joined: false } },
  { at: 48.5, voice: { person: SAM, joined: false } },
  { at: 48.75, presence: { person: SAM, online: false } },
];
