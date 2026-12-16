/**
 * The homepage demo's casts and classic TV show transcripts. Everything here is
 * fictional and is shown only inside the labelled homepage simulation (`/demo`).
 * The app that renders it is the real one; each show becomes a space in the demo
 * and its characters deliver real lines from an iconic episode in the channel.
 */

export interface DemoPerson {
  readonly id: string;
  readonly username: string;
  readonly displayName: string;
  readonly avatarId: number;
}

export interface DemoChannel {
  readonly id: string;
  readonly name: string;
}

export interface DemoDirect {
  readonly id: string;
  readonly peer: number;
  readonly unread?: number;
}

export interface DemoInboxEntry {
  readonly id: string;
  readonly person: number;
  readonly kind: "reply" | "reaction";
  readonly body: string;
  readonly minutesAgo: number;
  readonly emoji?: string;
}

/** Already in the channels when the visitor arrives, oldest first. */
export interface SeedPost {
  readonly ref?: string;
  /** Index into the show's `channels` array (`0` is the main channel). */
  readonly channel: number;
  readonly person: number;
  readonly minutesAgo: number;
  readonly text: string;
  readonly pinnedBy?: number;
  readonly reactions?: readonly (readonly [emoji: string, people: readonly number[]])[];
  readonly replies?: readonly { readonly person: number; readonly text: string }[];
}

/**
 * One loop of live activity, in seconds. People in voice talk out loud, so the
 * typing comes from people outside it; the demo viewer (`viewerIndex`) never acts.
 */
export type Step =
  | {
      readonly at: number;
      readonly post: {
        readonly person: number;
        readonly text: string;
        readonly ref?: string;
        readonly forward?: string;
      };
    }
  | { readonly at: number; readonly react: { readonly ref: string; readonly person: number; readonly emoji: string } }
  | { readonly at: number; readonly reply: { readonly ref: string; readonly person: number; readonly text: string } }
  | { readonly at: number; readonly edit: { readonly ref: string; readonly text: string } }
  | { readonly at: number; readonly voice: { readonly person: number; readonly joined: boolean } }
  | { readonly at: number; readonly presence: { readonly person: number; readonly online: boolean } };

export interface ShowScenario {
  readonly slug: string;
  readonly space: {
    readonly id: string;
    readonly name: string;
    readonly icon: string;
  };
  /** Channel 0 is the landing channel where the transcript plays live. */
  readonly channels: readonly DemoChannel[];
  readonly people: readonly DemoPerson[];
  /** Index into `people` for the demo account watching this show. */
  readonly viewerIndex: number;
  readonly directs: readonly DemoDirect[];
  readonly inbox: readonly DemoInboxEntry[];
  readonly seed: readonly SeedPost[];
  readonly initialVoice: readonly number[];
  readonly initialOnline: readonly number[];
  readonly loopSeconds: number;
  readonly steps: readonly Step[];
}

// ---------------------------------------------------------------------------
// 1. Seinfeld — "The Marine Biologist" (S05E14)
// ---------------------------------------------------------------------------

const [ELAINE, JERRY, GEORGE, KRAMER, NEWMAN, FRANK] = [0, 1, 2, 3, 4, 5] as const;

const seinfeld: ShowScenario = {
  slug: "seinfeld",
  space: { id: "demoseinf001", name: "Seinfeld", icon: "/images/demo-spaces/seinfeld.svg" },
  channels: [
    { id: "demoseinm001", name: "monks-cafe" },
    { id: "demoseina001", name: "apartment-5a" },
  ],
  people: [
    { id: "demoelaine01", username: "elaine", displayName: "Elaine", avatarId: 12 },
    { id: "demojerry002", username: "jerry", displayName: "Jerry", avatarId: 3 },
    { id: "demogeorge03", username: "george", displayName: "George", avatarId: 17 },
    { id: "demokramer04", username: "kramer", displayName: "Kramer", avatarId: 42 },
    { id: "demonewman05", username: "newman", displayName: "Newman", avatarId: 68 },
    { id: "demofrank006", username: "frank", displayName: "Frank", avatarId: 91 },
  ],
  viewerIndex: ELAINE,
  directs: [
    { id: "demodmsein01", peer: ELAINE },
    { id: "demodmsein02", peer: JERRY, unread: 2 },
    { id: "demodmsein03", peer: GEORGE, unread: 0 },
  ],
  inbox: [
    { id: "demosinbx001", person: KRAMER, kind: "reply", body: "Come on George, finish the story.", minutesAgo: 5 },
    {
      id: "demosinbx002",
      person: JERRY,
      kind: "reaction",
      body: "George, I was just reading this thing in the papers, it’s amazing!",
      minutesAgo: 4,
      emoji: "❤️",
    },
    {
      id: "demosinbx003",
      person: GEORGE,
      kind: "reaction",
      body: "George, I was just reading this thing in the papers, it’s amazing!",
      minutesAgo: 3,
      emoji: "😂",
    },
  ],
  seed: [
    {
      channel: 1,
      ref: "golden-boy",
      person: JERRY,
      minutesAgo: 95,
      text: "Six years I’ve had this T-shirt. It’s my best one. I call him Golden Boy.",
      reactions: [["🔥", [GEORGE, KRAMER]]],
    },
    {
      channel: 1,
      person: ELAINE,
      minutesAgo: 88,
      text: "Why don’t you just let Golden Boy soak in the sink with some Woolite?",
    },
    {
      channel: 0,
      ref: "marine-bio",
      person: JERRY,
      minutesAgo: 42,
      text: "Now I should tell you at this point she’s under the impression that you are a marine biologist.",
      pinnedBy: ELAINE,
      reactions: [["😂", [KRAMER, ELAINE]]],
    },
    {
      channel: 0,
      person: GEORGE,
      minutesAgo: 38,
      text: "Why couldn’t you have made me an architect? You know I always wanted to pretend that I was an architect.",
    },
    {
      channel: 0,
      ref: "titleists",
      person: KRAMER,
      minutesAgo: 26,
      text: "I’ve got six hundred Titleists that I got at the driving range in the trunk of my car. Why don’t we drive out to Rockaway and hit ’em into the ocean!",
      reactions: [["🔥", [JERRY]]],
      replies: [{ person: JERRY, text: "Keep your head down." }],
    },
    {
      channel: 0,
      ref: "papers",
      person: ELAINE,
      minutesAgo: 9,
      text: "George, I was just reading this thing in the papers, it’s amazing!",
      reactions: [["❤️", [GEORGE, JERRY]]],
      replies: [{ person: KRAMER, text: "Come on George, finish the story." }],
    },
    {
      channel: 0,
      person: GEORGE,
      minutesAgo: 4,
      text: "So I started to walk into the water. I won’t lie to you boys, I was terrified!",
    },
  ],
  initialVoice: [NEWMAN],
  initialOnline: [ELAINE, JERRY, GEORGE, KRAMER, NEWMAN],
  loopSeconds: 56,
  steps: [
    {
      at: 1.5,
      post: {
        person: GEORGE,
        text: "But I pressed on, and as I made my way past the breakers a strange calm came over me.",
      },
    },
    {
      at: 4.5,
      post: {
        person: GEORGE,
        text: "I don’t know if it was divine intervention or the kinship of all living things, but I tell you Jerry, at that moment, I was a marine biologist.",
      },
    },
    {
      at: 7.75,
      post: {
        person: GEORGE,
        ref: "angry-sea",
        text: "The sea was angry that day, my friends — like an old man trying to send back soup in a deli.",
      },
    },
    { at: 8.75, react: { ref: "angry-sea", person: JERRY, emoji: "😂" } },
    { at: 9.5, react: { ref: "angry-sea", person: KRAMER, emoji: "🔥" } },
    {
      at: 11.25,
      post: {
        person: GEORGE,
        text: "I got about fifty feet out and suddenly, the great beast appeared before me. I tell you he was ten stories high if he was a foot.",
      },
    },
    {
      at: 14.5,
      post: {
        person: GEORGE,
        text: "As if sensing my presence, he let out a great bellow. I said, “Easy, big fella!”",
      },
    },
    {
      at: 17.5,
      post: {
        person: GEORGE,
        text: "From where I was standing, I could see directly into the eye of the great fish.",
      },
    },
    { at: 19.5, post: { person: JERRY, ref: "mammal", text: "Mammal." } },
    { at: 20.5, react: { ref: "mammal", person: KRAMER, emoji: "😂" } },
    { at: 21.5, post: { person: GEORGE, text: "Whatever." } },
    { at: 23.5, post: { person: KRAMER, text: "Well, what did you do next?" } },
    {
      at: 26.5,
      post: {
        person: GEORGE,
        text: "From out of nowhere, a huge tidal wave lifted me, tossed me like a cork, and I found myself right on top of him — face to face with the blowhole.",
      },
    },
    {
      at: 30,
      post: {
        person: GEORGE,
        text: "I could barely see from the waves crashing down upon me, but I knew something was there. So I reached my hand in, felt around, and pulled out the obstruction.",
      },
    },
    { at: 33, post: { person: KRAMER, ref: "titleist", text: "What is that, a Titleist?" } },
    { at: 34, react: { ref: "titleist", person: JERRY, emoji: "💀" } },
    { at: 35.25, post: { person: KRAMER, text: "A hole in one, huh?" } },
    { at: 36.25, presence: { person: FRANK, online: true } },
    { at: 37.5, post: { person: JERRY, text: "Well, the crowd must have gone wild!" } },
    {
      at: 40,
      post: {
        person: GEORGE,
        ref: "rocky",
        text: "Oh yes they did, Jerry, they were all over me. It was like Rocky 1.",
      },
    },
    {
      at: 41,
      edit: {
        ref: "rocky",
        text: "Oh yes they did, Jerry, they were all over me. It was like Rocky I.",
      },
    },
    {
      at: 43,
      post: {
        person: GEORGE,
        text: "It was at that moment I decided to tell her that I was not a marine biologist.",
      },
    },
    { at: 45.25, post: { person: JERRY, text: "Wow! What did she say?" } },
    {
      at: 47.5,
      post: {
        person: GEORGE,
        ref: "bus-home",
        text: "She told me to go to hell, and I took the bus home.",
      },
    },
    { at: 48.5, react: { ref: "bus-home", person: KRAMER, emoji: "😂" } },
    { at: 49.25, reply: { ref: "papers", person: JERRY, text: "He’s a marine biologist, folks." } },
    {
      at: 50.75,
      post: {
        person: JERRY,
        text: "Also, Golden Boy didn’t make it.",
        forward: "golden-boy",
      },
    },
    { at: 52, voice: { person: KRAMER, joined: true } },
    { at: 52.75, voice: { person: GEORGE, joined: true } },
    // Reset voice and presence before the loop restarts.
    { at: 54.75, voice: { person: KRAMER, joined: false } },
    { at: 55, voice: { person: GEORGE, joined: false } },
    { at: 55.25, presence: { person: FRANK, online: false } },
  ],
};

// ---------------------------------------------------------------------------
// 2. The Office — "Stress Relief" (S05E14 — CPR Training)
// ---------------------------------------------------------------------------

const [PAM, MICHAEL, DWIGHT, JIM, ROSE, CREED, ANDY, KEVIN, ANGELA] = [0, 1, 2, 3, 4, 5, 6, 7, 8] as const;

const office: ShowScenario = {
  slug: "office",
  space: { id: "demooffc0001", name: "The Office", icon: "/images/demo-spaces/office.svg" },
  channels: [
    { id: "demooffcs001", name: "scranton" },
    { id: "demooffcp001", name: "party-planning" },
  ],
  people: [
    { id: "demopam00001", username: "pam", displayName: "Pam", avatarId: 21 },
    { id: "demomichl002", username: "michael", displayName: "Michael", avatarId: 5 },
    { id: "demodwght003", username: "dwight", displayName: "Dwight", avatarId: 33 },
    { id: "demojim00004", username: "jim", displayName: "Jim", avatarId: 14 },
    { id: "demorose0005", username: "rose", displayName: "Rose", avatarId: 52 },
    { id: "democreed006", username: "creed", displayName: "Creed", avatarId: 77 },
    { id: "demoandy0007", username: "andy", displayName: "Andy", avatarId: 108 },
    { id: "demokevin008", username: "kevin", displayName: "Kevin", avatarId: 124 },
    { id: "demoangel009", username: "angela", displayName: "Angela", avatarId: 145 },
  ],
  viewerIndex: PAM,
  directs: [
    { id: "demodmoffc01", peer: PAM },
    { id: "demodmoffc02", peer: JIM, unread: 2 },
    { id: "demodmoffc03", peer: MICHAEL, unread: 0 },
  ],
  inbox: [
    { id: "demooinbx001", person: KEVIN, kind: "reply", body: "Call it.", minutesAgo: 6 },
    {
      id: "demooinbx002",
      person: JIM,
      kind: "reaction",
      body: "Okay, Michael’s up next on the dummy.",
      minutesAgo: 4,
      emoji: "😂",
    },
    {
      id: "demooinbx003",
      person: ANDY,
      kind: "reaction",
      body: "Okay, Michael’s up next on the dummy.",
      minutesAgo: 3,
      emoji: "🔥",
    },
  ],
  seed: [
    {
      channel: 1,
      ref: "cpr-memo",
      person: ANGELA,
      minutesAgo: 90,
      text: "Mandatory CPR training in the conference room at 10. Do not be late.",
      reactions: [["👏", [DWIGHT]]],
    },
    {
      channel: 1,
      person: KEVIN,
      minutesAgo: 82,
      text: "Is there going to be cake?",
    },
    {
      channel: 0,
      ref: "abc",
      person: ROSE,
      minutesAgo: 28,
      text: "A-B-C. Okay? That stands for airway, breathing, and circulation.",
      pinnedBy: PAM,
    },
    {
      channel: 0,
      person: MICHAEL,
      minutesAgo: 25,
      text: "Okay, you know what? That could be a little confusing, because in sales A-B-C means “always be closing.”",
      reactions: [["😂", [JIM, PAM]]],
    },
    {
      channel: 0,
      person: DWIGHT,
      minutesAgo: 20,
      text: "This is a farce. I should be teaching this course.",
    },
    {
      channel: 0,
      ref: "call-it",
      person: KEVIN,
      minutesAgo: 12,
      text: "I can’t keep doing this forever.",
      reactions: [["😂", [JIM]]],
      replies: [
        { person: ROSE, text: "It’s been 20 seconds." },
        { person: KEVIN, text: "Call it." },
      ],
    },
    {
      channel: 0,
      ref: "ready",
      person: PAM,
      minutesAgo: 5,
      text: "Okay, Michael’s up next on the dummy.",
      reactions: [["😂", [JIM, ANDY]]],
    },
  ],
  initialVoice: [KEVIN],
  initialOnline: [PAM, MICHAEL, DWIGHT, JIM, ROSE, CREED, ANDY, KEVIN],
  loopSeconds: 56,
  steps: [
    {
      at: 1.5,
      post: {
        person: ROSE,
        ref: "bpm",
        text: "Everyone, we need to pump at a pace of 100 beats per minute.",
      },
    },
    {
      at: 4,
      post: {
        person: MICHAEL,
        text: "Okay, that’s hard to keep track. How many is that per hour?",
      },
    },
    { at: 6.25, post: { person: JIM, text: "How’s that gonna help you?" } },
    { at: 8.25, post: { person: MICHAEL, text: "I will divide and then count to it." } },
    { at: 10, post: { person: JIM, text: "Right." } },
    {
      at: 12.25,
      post: {
        person: ROSE,
        text: "Okay, well a good trick is to pump to the tune of “Stayin’ Alive” by the Bee Gees. Do you know that song?",
      },
    },
    { at: 15, post: { person: MICHAEL, text: "Yes, yes I do. I love that song." } },
    {
      at: 17.25,
      post: { person: MICHAEL, ref: "petrified", text: "First I was afraid, I was petrified..." },
    },
    { at: 18.25, react: { ref: "petrified", person: JIM, emoji: "😂" } },
    { at: 19, react: { ref: "petrified", person: ANDY, emoji: "👏" } },
    {
      at: 20.5,
      post: { person: ROSE, text: "No, it’s — Ah, ah, ah, ah, stayin’ alive, stayin’ alive." },
    },
    { at: 22.75, post: { person: MICHAEL, text: "Okay, I got it." } },
    {
      at: 25,
      post: {
        person: CREED,
        ref: "parking-lot",
        text: "You were in the parking lot earlier! That’s how I know you.",
      },
    },
    { at: 26, react: { ref: "parking-lot", person: JIM, emoji: "💀" } },
    {
      at: 27.75,
      post: { person: MICHAEL, text: "Ah, ah, ah, ah, stayin’ alive, stayin’ alive" },
    },
    {
      at: 30.5,
      post: {
        person: ANDY,
        ref: "andy-sing",
        text: "Well you can tell by the way I use my walk, I’m a woman’s man, no time to talk!",
      },
    },
    { at: 31.75, presence: { person: ANGELA, online: true } },
    {
      at: 33.75,
      post: {
        person: ROSE,
        text: "Okay! You didn’t maintain 100 beats per minute, and the ambulance didn’t arrive because nobody called 911. So you lost him.",
      },
    },
    {
      at: 37,
      post: {
        person: DWIGHT,
        text: "Okay, he’s dead. Anyone know what we do next? Anybody? Rose?",
      },
    },
    { at: 39.25, post: { person: ROSE, text: "I have no idea." } },
    {
      at: 41.5,
      post: {
        person: DWIGHT,
        ref: "harvest",
        text: "Wrong. Check for an organ donor card. If he has one, we only have minutes to harvest.",
      },
    },
    { at: 44.25, post: { person: CREED, ref: "wallet", text: "He has no wallet, I checked." } },
    { at: 45.25, react: { ref: "wallet", person: JIM, emoji: "😂" } },
    { at: 46.25, post: { person: MICHAEL, text: "He is an organ donor." } },
    {
      at: 48.25,
      post: {
        person: DWIGHT,
        ref: "bucket",
        text: "He is? Get me some ice and a styrofoam bucket. Here we go.",
      },
    },
    {
      at: 49.25,
      edit: {
        ref: "bucket",
        text: "He is? Get me some ice and a Styrofoam bucket. Here we go.",
      },
    },
    { at: 50.5, post: { person: ANGELA, ref: "dwight-omg", text: "Oh my God! Dwight!", forward: "cpr-memo" } },
    { at: 51.5, react: { ref: "dwight-omg", person: JIM, emoji: "💀" } },
    { at: 52, reply: { ref: "ready", person: JIM, text: "He really just did that." } },
    { at: 52.75, voice: { person: ANDY, joined: true } },
    { at: 53.5, voice: { person: JIM, joined: true } },
    // Reset voice and presence before the loop restarts.
    { at: 54.75, voice: { person: ANDY, joined: false } },
    { at: 55, voice: { person: JIM, joined: false } },
    { at: 55.25, presence: { person: ANGELA, online: false } },
  ],
};

// ---------------------------------------------------------------------------
// 3. Friends — "The One With the Embryos" (S04E12 — The Lightning Round)
// ---------------------------------------------------------------------------

const [PHOEBE, ROSS, MONICA, RACHEL, CHANDLER, JOEY, GUNTHER] = [0, 1, 2, 3, 4, 5, 6] as const;

const friends: ShowScenario = {
  slug: "friends",
  space: { id: "demofrnd0001", name: "Friends", icon: "/images/demo-spaces/friends.svg" },
  channels: [
    { id: "demofrnda001", name: "apartment-20" },
    { id: "demofrndc001", name: "central-perk" },
  ],
  people: [
    { id: "demophoeb001", username: "phoebe", displayName: "Phoebe", avatarId: 9 },
    { id: "demoross0002", username: "ross", displayName: "Ross", avatarId: 26 },
    { id: "demomonic003", username: "monica", displayName: "Monica", avatarId: 48 },
    { id: "demorachl004", username: "rachel", displayName: "Rachel", avatarId: 63 },
    { id: "demochand005", username: "chandler", displayName: "Chandler", avatarId: 84 },
    { id: "demojoey0006", username: "joey", displayName: "Joey", avatarId: 112 },
    { id: "demogunt0007", username: "gunther", displayName: "Gunther", avatarId: 137 },
  ],
  viewerIndex: PHOEBE,
  directs: [
    { id: "demodmfrnd01", peer: PHOEBE },
    { id: "demodmfrnd02", peer: RACHEL, unread: 2 },
    { id: "demodmfrnd03", peer: JOEY, unread: 0 },
  ],
  inbox: [
    { id: "demofinbx001", person: MONICA, kind: "reply", body: "I knew that!", minutesAgo: 7 },
    {
      id: "demofinbx002",
      person: JOEY,
      kind: "reaction",
      body: "Actually, it’s Miss Chanandler Bong.",
      minutesAgo: 5,
      emoji: "😂",
    },
    {
      id: "demofinbx003",
      person: CHANDLER,
      kind: "reaction",
      body: "Wait — you guys are seriously betting the apartment?!",
      minutesAgo: 3,
      emoji: "🔥",
    },
  ],
  seed: [
    {
      channel: 1,
      ref: "rooster",
      person: JOEY,
      minutesAgo: 92,
      text: "The vet seems to think the chick is becoming a rooster. We’re getting a second opinion.",
      reactions: [["😂", [CHANDLER, PHOEBE]]],
    },
    {
      channel: 1,
      person: PHOEBE,
      minutesAgo: 85,
      text: "You guys really should get rid of those animals.",
    },
    {
      channel: 0,
      ref: "rules",
      person: ROSS,
      minutesAgo: 32,
      text: "The test is ready. Categories: Fears & Pet Peeves, Ancient History, Literature, and It’s All Relative.",
      pinnedBy: PHOEBE,
    },
    {
      channel: 0,
      person: ROSS,
      minutesAgo: 22,
      text: "Every week the TV Guide comes to Chandler and Joey’s apartment. What name appears on the address label?",
    },
    {
      channel: 0,
      person: RACHEL,
      minutesAgo: 21,
      text: "Chandler gets it! It’s Chandler Bing!",
    },
    {
      channel: 0,
      person: ROSS,
      minutesAgo: 20,
      text: "I’m afraid the TV Guide comes to “Chanandler Bong.”",
    },
    {
      channel: 0,
      ref: "bong",
      person: CHANDLER,
      minutesAgo: 19,
      text: "Actually, it’s **Miss** Chanandler Bong.",
      reactions: [["😂", [JOEY, PHOEBE]]],
      replies: [{ person: MONICA, text: "I knew that!" }],
    },
    {
      channel: 0,
      ref: "bet",
      person: PHOEBE,
      minutesAgo: 6,
      text: "Wait — you guys are seriously betting the apartment?!",
      reactions: [["🔥", [CHANDLER, MONICA]]],
    },
  ],
  initialVoice: [GUNTHER],
  initialOnline: [PHOEBE, ROSS, MONICA, RACHEL, CHANDLER, JOEY, GUNTHER],
  loopSeconds: 56,
  steps: [
    {
      at: 1.5,
      post: {
        person: ROSS,
        text: "All right. We have a tie. Luckily, I’ve prepared for such an event: the lightning round!",
      },
    },
    {
      at: 4,
      post: {
        person: ROSS,
        text: "Gentlemen, you’re up first. Monica’s nickname when she was a field hockey goalie?",
      },
    },
    { at: 6, post: { person: JOEY, text: "Big Fat Goalie." } },
    { at: 7.75, post: { person: ROSS, text: "Correct! Rachel claims this is her favorite movie..." } },
    { at: 9.75, post: { person: CHANDLER, text: "Dangerous Liaisons." } },
    { at: 11.5, post: { person: ROSS, text: "Her actual favorite movie is...?" } },
    { at: 13.5, post: { person: JOEY, ref: "bernies", text: "Weekend at Bernie’s." } },
    { at: 14.5, react: { ref: "bernies", person: CHANDLER, emoji: "😂" } },
    {
      at: 16.25,
      post: { person: ROSS, text: "Monica categorizes her towels. How many categories are there?" },
    },
    {
      at: 18.75,
      post: { person: JOEY, text: "Everyday use. Fancy. Guest. Fancy guest... Eleven?" },
    },
    {
      at: 21,
      post: {
        person: ROSS,
        text: "Unbelievable! Eleven is correct! That’s four for the guys.",
      },
    },
    {
      at: 23.75,
      post: {
        person: ROSS,
        text: "Ladies, you’re up! Thirty seconds on the clock. Joey’s favorite food?",
      },
    },
    { at: 26, post: { person: MONICA, text: "Sandwiches!" } },
    {
      at: 28,
      post: {
        person: ROSS,
        text: "Correct. Joey had an imaginary childhood friend. His name was...?",
      },
    },
    { at: 30, post: { person: MONICA, text: "Maurice!" } },
    { at: 31.75, post: { person: ROSS, text: "His profession was...?" } },
    { at: 33.5, post: { person: RACHEL, text: "Space cowboy!" } },
    {
      at: 35.5,
      post: { person: ROSS, ref: "job-q", text: "Correct! What is Chandler Bing’s job?" },
    },
    {
      at: 38,
      post: { person: RACHEL, text: "Oh gosh, it has something to do with numbers!" },
    },
    { at: 39.75, post: { person: MONICA, text: "And processing!" } },
    { at: 41.5, post: { person: RACHEL, text: "He carries a briefcase." } },
    { at: 43.25, post: { person: ROSS, text: "Ten seconds. You need this or you lose." } },
    { at: 45.25, post: { person: MONICA, text: "Something to do with transponding..." } },
    {
      at: 47,
      post: { person: RACHEL, ref: "transponster", text: "Oh-oh-oh — he’s a transponster!" },
    },
    {
      at: 48.75,
      post: { person: MONICA, ref: "not-a-word", text: "THAT’S NOT EVEN A WORD!" },
    },
    { at: 49.5, react: { ref: "transponster", person: CHANDLER, emoji: "💀" } },
    { at: 50, react: { ref: "not-a-word", person: JOEY, emoji: "😂" } },
    { at: 50.75, post: { person: JOEY, text: "YEAH!! YES!!", forward: "rooster" } },
    { at: 52.25, post: { person: CHANDLER, ref: "shotgun", text: "I call Monica’s room." } },
    { at: 53, edit: { ref: "shotgun", text: "I call Monica’s room. Standard shotgun rules." } },
    { at: 53.5, reply: { ref: "bet", person: ROSS, text: "Don’t blame the questions!" } },
    { at: 54, voice: { person: JOEY, joined: true } },
    { at: 54.5, voice: { person: CHANDLER, joined: true } },
    // Reset voice before the loop restarts.
    { at: 55.25, voice: { person: JOEY, joined: false } },
    { at: 55.5, voice: { person: CHANDLER, joined: false } },
  ],
};

// ---------------------------------------------------------------------------
// 4. Arrested Development — "Top Banana" (S01E02 — The Banana Stand)
// ---------------------------------------------------------------------------

const [BUSTER, MICHAEL_B, GEORGE_SR, GOB, GEORGE_MICHAEL, TOBIAS, LINDSAY] = [0, 1, 2, 3, 4, 5, 6] as const;

const arrested: ShowScenario = {
  slug: "arrested",
  space: { id: "demoarrd0001", name: "Arrested Dev.", icon: "/images/demo-spaces/arrested.svg" },
  channels: [
    { id: "demoarrb0001", name: "banana-stand" },
    { id: "demoarrm0001", name: "model-home" },
  ],
  people: [
    { id: "demobustr001", username: "buster", displayName: "Buster", avatarId: 19 },
    { id: "demoamich002", username: "michael", displayName: "Michael", avatarId: 7 },
    { id: "demoageor003", username: "georgesr", displayName: "George Sr.", avatarId: 38 },
    { id: "demogob00004", username: "gob", displayName: "G.O.B.", avatarId: 55 },
    { id: "demogm000005", username: "georgemichael", displayName: "George Michael", avatarId: 72 },
    { id: "demotobia006", username: "tobias", displayName: "Tobias", avatarId: 95 },
    { id: "demolinds007", username: "lindsay", displayName: "Lindsay", avatarId: 118 },
  ],
  viewerIndex: BUSTER,
  directs: [
    { id: "demodmarrd01", peer: BUSTER },
    { id: "demodmarrd02", peer: MICHAEL_B, unread: 2 },
    { id: "demodmarrd03", peer: GOB, unread: 0 },
  ],
  inbox: [
    {
      id: "demoainbx001",
      person: GOB,
      kind: "reply",
      body: "You didn’t eat that, did you?",
      minutesAgo: 8,
    },
    {
      id: "demoainbx002",
      person: LINDSAY,
      kind: "reaction",
      body: "Well, manager. We just say manager.",
      minutesAgo: 5,
      emoji: "😂",
    },
    {
      id: "demoainbx003",
      person: MICHAEL_B,
      kind: "reaction",
      body: "Are we having a family meeting? Mother didn’t tell me.",
      minutesAgo: 3,
      emoji: "❤️",
    },
  ],
  seed: [
    {
      channel: 1,
      ref: "dead-dove",
      person: MICHAEL_B,
      minutesAgo: 94,
      text: "The only thing I found in the freezer was a dead dove in a bag. I don’t know what I expected.",
      reactions: [["💀", [LINDSAY, BUSTER]]],
      replies: [
        { person: GOB, text: "You didn’t eat that, did you? ’Cause I’ve only got a couple days left to return it." },
      ],
    },
    {
      channel: 0,
      ref: "mr-manager",
      person: MICHAEL_B,
      minutesAgo: 38,
      text: "Welcome aboard, Mr. Manager.",
      pinnedBy: BUSTER,
    },
    {
      channel: 0,
      person: GEORGE_MICHAEL,
      minutesAgo: 36,
      text: "Wow. I’m Mr. Manager.",
    },
    {
      channel: 0,
      ref: "just-manager",
      person: MICHAEL_B,
      minutesAgo: 35,
      text: "Well, manager. We just say manager.",
      reactions: [["😂", [LINDSAY, BUSTER]]],
      replies: [{ person: GEORGE_MICHAEL, text: "I know, but you said—" }],
    },
    {
      channel: 0,
      person: GEORGE_MICHAEL,
      minutesAgo: 33,
      text: "Right, it’s up to me now. I’m Mr. Manager.",
    },
    {
      channel: 0,
      person: MICHAEL_B,
      minutesAgo: 32,
      text: "Manager. We just say manager.",
    },
    {
      channel: 0,
      ref: "family-meeting",
      person: BUSTER,
      minutesAgo: 7,
      text: "Are we having a family meeting? Mother didn’t tell me.",
      reactions: [["❤️", [MICHAEL_B]]],
    },
  ],
  initialVoice: [GOB],
  initialOnline: [BUSTER, MICHAEL_B, GEORGE_SR, GOB, GEORGE_MICHAEL, LINDSAY],
  loopSeconds: 56,
  steps: [
    {
      at: 1.5,
      post: {
        person: MICHAEL_B,
        text: "I need the flight records, Dad. I’m trying to find some money for the family.",
      },
    },
    {
      at: 4.25,
      post: { person: GEORGE_SR, ref: "always-money", text: "There’s always money in the banana stand." },
    },
    {
      at: 7,
      post: {
        person: MICHAEL_B,
        text: "The SEC has locked up our funds. These guys aren’t messing around.",
      },
    },
    {
      at: 10,
      post: {
        person: GEORGE_SR,
        text: "I haven’t had a vacation in years. This is my vacation. I’m exercising, I’m sleeping well.",
      },
    },
    { at: 12.75, post: { person: MICHAEL_B, text: "You’re doing time." } },
    { at: 14.75, post: { person: GEORGE_SR, text: "I’m doing the time of my life." } },
    { at: 16, presence: { person: TOBIAS, online: true } },
    {
      at: 17.75,
      post: {
        person: TOBIAS,
        ref: "fire-sale",
        text: "Oh, my God, we’re having a FIRE... sale! Oh, the burning! It burns me! Evacuate all the schoolchildren!",
      },
    },
    { at: 18.75, react: { ref: "fire-sale", person: GOB, emoji: "😂" } },
    { at: 20.5, post: { person: LINDSAY, text: "Honey, it’s one line." } },
    { at: 22.5, post: { person: TOBIAS, text: "Not if I do my job right." } },
    { at: 25.25, post: { person: MICHAEL_B, text: "George Michael, hey, what are you doing?" } },
    {
      at: 27.75,
      post: {
        person: GEORGE_MICHAEL,
        text: "I was just, uh... I was burning down the banana stand.",
      },
    },
    { at: 29.75, post: { person: MICHAEL_B, text: "What?!" } },
    {
      at: 32,
      post: {
        person: GEORGE_MICHAEL,
        text: "I’m sorry, Dad, I screwed it all up. I’ve no right to call myself Mr. Manager.",
      },
    },
    { at: 34.5, post: { person: MICHAEL_B, text: "Manager. Burn it down." } },
    {
      at: 37,
      post: {
        person: MICHAEL_B,
        ref: "insurance",
        text: "You mailed that insurance check, right, G.O.B.?",
        forward: "dead-dove",
      },
    },
    { at: 39.5, post: { person: GEORGE_SR, text: "You what?!" } },
    { at: 41.5, post: { person: MICHAEL_B, text: "Burned it right down to the ground." } },
    {
      at: 44,
      post: {
        person: GEORGE_SR,
        text: "Are you crazy? There was money in that banana stand!",
      },
    },
    {
      at: 46.75,
      post: {
        person: GEORGE_SR,
        ref: "250k",
        text: "There was $250,000 lining the walls of the banana stand. Cash, Michael!",
      },
    },
    { at: 47.75, react: { ref: "250k", person: TOBIAS, emoji: "💀" } },
    { at: 48.25, react: { ref: "250k", person: GOB, emoji: "🔥" } },
    { at: 49.5, post: { person: MICHAEL_B, text: "Why didn’t you tell me that?!" } },
    {
      at: 51.5,
      post: {
        person: GEORGE_SR,
        ref: "clearer",
        text: "How much clearer can I say, “There’s always money in the banana stand!”",
      },
    },
    {
      at: 52.5,
      edit: {
        ref: "clearer",
        text: "How much clearer can I say, **“There’s always money in the banana stand!”**",
      },
    },
    { at: 53, reply: { ref: "family-meeting", person: TOBIAS, text: "And scene." } },
    { at: 53.75, voice: { person: TOBIAS, joined: true } },
    // Reset voice and presence before the loop restarts.
    { at: 55, voice: { person: TOBIAS, joined: false } },
    { at: 55.25, presence: { person: TOBIAS, online: false } },
  ],
};

// ---------------------------------------------------------------------------
// 5. Breaking Bad — "Live Free or Die" / "Fly" / "Cornered"
// ---------------------------------------------------------------------------

const [SAUL, WALT, JESSE, SKYLER, HANK, MIKE, GUS] = [0, 1, 2, 3, 4, 5, 6] as const;

const breakingBad: ShowScenario = {
  slug: "breaking-bad",
  space: { id: "demobrkbd001", name: "Breaking Bad", icon: "/images/demo-spaces/breaking-bad.svg" },
  channels: [
    { id: "demobrklb001", name: "superlab" },
    { id: "demobrkcw001", name: "car-wash" },
  ],
  people: [
    { id: "demosaul0001", username: "saul", displayName: "Saul", avatarId: 16 },
    { id: "demowalt0002", username: "heisenberg", displayName: "Walter", avatarId: 4 },
    { id: "demojess0003", username: "capncook", displayName: "Jesse", avatarId: 29 },
    { id: "demoskyl0004", username: "skyler", displayName: "Skyler", avatarId: 44 },
    { id: "demohank0005", username: "asacschrader", displayName: "Hank", avatarId: 61 },
    { id: "demomike0006", username: "mike", displayName: "Mike", avatarId: 88 },
    { id: "demogus00007", username: "gus", displayName: "Gus", avatarId: 103 },
  ],
  viewerIndex: SAUL,
  directs: [
    { id: "demodmbrkb01", peer: SAUL },
    { id: "demodmbrkb02", peer: WALT, unread: 2 },
    { id: "demodmbrkb03", peer: MIKE, unread: 0 },
  ],
  inbox: [
    { id: "demobinbx001", person: JESSE, kind: "reply", body: "Yo, we need a giant magnet.", minutesAgo: 7 },
    {
      id: "demobinbx002",
      person: WALT,
      kind: "reaction",
      body: "Just a reminder: you don’t want a criminal lawyer. You want a *criminal* lawyer.",
      minutesAgo: 5,
      emoji: "❤️",
    },
    {
      id: "demobinbx003",
      person: MIKE,
      kind: "reaction",
      body: "Just a reminder: you don’t want a criminal lawyer. You want a *criminal* lawyer.",
      minutesAgo: 3,
      emoji: "💀",
    },
  ],
  seed: [
    {
      channel: 1,
      ref: "challenger",
      person: SKYLER,
      minutesAgo: 92,
      text: "Walt, why is there a brand-new Dodge Challenger sitting in the driveway?",
      reactions: [["💀", [SAUL, JESSE]]],
      replies: [{ person: SAUL, text: "Have an A1 day." }],
    },
    {
      channel: 1,
      person: WALT,
      minutesAgo: 86,
      text: "It’s a lease. For Junior. We can afford it.",
    },
    {
      channel: 0,
      ref: "contaminant",
      person: WALT,
      minutesAgo: 44,
      text: "There is a contaminant in the lab. Everything stops until we find it.",
      pinnedBy: SAUL,
      reactions: [["😂", [JESSE, SAUL]]],
    },
    {
      channel: 0,
      person: JESSE,
      minutesAgo: 40,
      text: "Yo, Mr. White, it’s a fly. One single housefly.",
    },
    {
      channel: 0,
      ref: "minerals",
      person: HANK,
      minutesAgo: 25,
      text: "Jesus, Marie, they’re minerals! How many times do I have to say it?",
      reactions: [["🔥", [JESSE]]],
      replies: [{ person: MIKE, text: "Take it to the rock channel, Hank." }],
    },
    {
      channel: 0,
      ref: "criminal-lawyer",
      person: SAUL,
      minutesAgo: 11,
      text: "Just a reminder: you don’t want a criminal lawyer. You want a *criminal* lawyer.",
      reactions: [["❤️", [WALT, JESSE]]],
      replies: [{ person: JESSE, text: "Yo, we need a giant magnet." }],
    },
    {
      channel: 0,
      person: WALT,
      minutesAgo: 4,
      text: "Jesse, put down the flyswatter. We have a problem with the evidence room.",
    },
  ],
  initialVoice: [GUS],
  initialOnline: [SAUL, WALT, JESSE, HANK, MIKE, GUS],
  loopSeconds: 56,
  steps: [
    {
      at: 1.5,
      post: {
        person: JESSE,
        text: "Wait — what if we use a magnet? Like a huge scrapyard electromagnet in the back of a truck?",
      },
    },
    {
      at: 4.5,
      post: {
        person: MIKE,
        text: "You’re telling me you want to drive a giant magnet up to the side of a police station.",
      },
    },
    {
      at: 7.25,
      post: {
        person: JESSE,
        ref: "magnets",
        text: "Yeah, magnets! Oh! Pulls the laptop right off the shelf.",
      },
    },
    { at: 8.25, react: { ref: "magnets", person: WALT, emoji: "🔥" } },
    { at: 9, react: { ref: "magnets", person: HANK, emoji: "😂" } },
    {
      at: 11,
      post: {
        person: WALT,
        text: "Wait. Actually, the field strength scales with the current. Two dozen car batteries wired in series might do it.",
      },
    },
    {
      at: 14,
      post: {
        person: JESSE,
        ref: "yeah-science",
        text: "Yeah, Mr. White! Yeah, science!",
      },
    },
    { at: 15, react: { ref: "yeah-science", person: MIKE, emoji: "💀" } },
    {
      at: 17.25,
      post: {
        person: MIKE,
        ref: "half-measures",
        text: "No more half measures, Walter.",
      },
    },
    { at: 18.5, presence: { person: SKYLER, online: true } },
    {
      at: 20.5,
      post: {
        person: SKYLER,
        text: "Walt, I’m worried someone is going to come to the front door.",
      },
    },
    {
      at: 23.25,
      post: {
        person: WALT,
        text: "Who are you talking to right now? Who is it you think you see?",
      },
    },
    {
      at: 26.25,
      post: {
        person: WALT,
        text: "A guy opens his door and gets shot, and you think that of me? No.",
      },
    },
    {
      at: 29,
      post: {
        person: WALT,
        ref: "who-knocks",
        text: "I am the one who knocks.",
      },
    },
    {
      at: 30.25,
      edit: {
        ref: "who-knocks",
        text: "**I am the one who knocks.**",
      },
    },
    { at: 31, react: { ref: "who-knocks", person: JESSE, emoji: "💀" } },
    { at: 31.75, react: { ref: "who-knocks", person: MIKE, emoji: "🔥" } },
    {
      at: 34,
      post: {
        person: GUS,
        text: "I hide in plain sight, same as you.",
      },
    },
    {
      at: 36.75,
      post: {
        person: GUS,
        text: "Is everything to your satisfaction?",
      },
    },
    {
      at: 39.5,
      post: {
        person: HANK,
        text: "Also, who signed off on the lease papers for that car?",
        forward: "challenger",
      },
    },
    {
      at: 42.5,
      post: {
        person: MIKE,
        text: "We had a good thing. We had a lab. Everything ran like clockwork.",
      },
    },
    {
      at: 45.75,
      post: {
        person: WALT,
        ref: "say-my-name",
        text: "Say my name.",
      },
    },
    { at: 47.5, post: { person: JESSE, text: "Yo, Heisenberg. Can we get some Funyuns now?" } },
    { at: 48.5, react: { ref: "say-my-name", person: HANK, emoji: "😂" } },
    { at: 49.5, reply: { ref: "criminal-lawyer", person: MIKE, text: "Better call Saul." } },
    { at: 51.5, voice: { person: MIKE, joined: true } },
    { at: 52.5, voice: { person: WALT, joined: true } },
    // Reset voice and presence before the loop restarts.
    { at: 54.75, voice: { person: MIKE, joined: false } },
    { at: 55, voice: { person: WALT, joined: false } },
    { at: 55.25, presence: { person: SKYLER, online: false } },
  ],
};

// ---------------------------------------------------------------------------
// 6. Parks and Recreation — "Treat Yo Self" / "Pawnee City Hall"
// ---------------------------------------------------------------------------

const [BEN, LESLIE, RON, APRIL, ANDY_P, TOM, DONNA] = [0, 1, 2, 3, 4, 5, 6] as const;

const parks: ShowScenario = {
  slug: "parks",
  space: { id: "demoparks001", name: "Parks & Rec", icon: "/images/demo-spaces/parks.svg" },
  channels: [
    { id: "demoprkc0001", name: "city-hall" },
    { id: "demoprkj0001", name: "jjs-diner" },
  ],
  people: [
    { id: "demoben00001", username: "ben", displayName: "Ben", avatarId: 24 },
    { id: "demolesl0002", username: "leslie", displayName: "Leslie", avatarId: 8 },
    { id: "demoron00003", username: "ron", displayName: "Ron", avatarId: 39 },
    { id: "demoaprl0004", username: "april", displayName: "April", avatarId: 58 },
    { id: "demoandp0005", username: "burtmacklin", displayName: "Andy", avatarId: 76 },
    { id: "demotom00006", username: "tom", displayName: "Tom", avatarId: 99 },
    { id: "demodona0007", username: "donna", displayName: "Donna", avatarId: 129 },
  ],
  viewerIndex: BEN,
  directs: [
    { id: "demodmprks01", peer: BEN },
    { id: "demodmprks02", peer: LESLIE, unread: 2 },
    { id: "demodmprks03", peer: RON, unread: 0 },
  ],
  inbox: [
    { id: "demopinbx001", person: LESLIE, kind: "reply", body: "Calzones are pointless, Ben.", minutesAgo: 6 },
    {
      id: "demopinbx002",
      person: TOM,
      kind: "reaction",
      body: "Did anyone actually approve the budget for Treat Yo Self Day?",
      minutesAgo: 4,
      emoji: "😂",
    },
    {
      id: "demopinbx003",
      person: DONNA,
      kind: "reaction",
      body: "Did anyone actually approve the budget for Treat Yo Self Day?",
      minutesAgo: 2,
      emoji: "🔥",
    },
  ],
  seed: [
    {
      channel: 1,
      ref: "bacon-eggs",
      person: RON,
      minutesAgo: 96,
      text: "Wait, wait. I’m worried what you just heard was, “Give me a lot of bacon and eggs.” What I said was, “Give me all the bacon and eggs you have.”",
      reactions: [["🔥", [ANDY_P, LESLIE]]],
      replies: [{ person: LESLIE, text: "And four orders of waffles with whipped cream." }],
    },
    {
      channel: 1,
      person: LESLIE,
      minutesAgo: 90,
      text: "We need to remember what’s important in life: friends, waffles, work.",
    },
    {
      channel: 0,
      ref: "harvest-binder",
      person: LESLIE,
      minutesAgo: 40,
      text: "I color-coded the 400-page Harvest Festival binder. Please read tabs A through Q before 9:00.",
      pinnedBy: BEN,
      reactions: [["❤️", [BEN, ANDY_P]]],
    },
    {
      channel: 0,
      person: APRIL,
      minutesAgo: 35,
      text: "I threw my binder into the river.",
    },
    {
      channel: 0,
      ref: "half-ass",
      person: RON,
      minutesAgo: 24,
      text: "Never half-ass two things. Whole-ass one thing.",
      reactions: [["🔥", [DONNA, APRIL]]],
      replies: [{ person: ANDY_P, text: "Writing that on my guitar." }],
    },
    {
      channel: 0,
      ref: "budget-check",
      person: BEN,
      minutesAgo: 9,
      text: "Did anyone actually approve the budget for Treat Yo Self Day?",
      reactions: [["😂", [TOM, DONNA]]],
      replies: [{ person: LESLIE, text: "Calzones are pointless, Ben." }],
    },
    {
      channel: 0,
      person: TOM,
      minutesAgo: 3,
      text: "Once a year, Donna and I spend a day treating ourselves. Clothes. Fragrances. Massages. Mimosas. Fine leather goods.",
    },
  ],
  initialVoice: [RON],
  initialOnline: [BEN, LESLIE, RON, APRIL, ANDY_P, TOM],
  loopSeconds: 56,
  steps: [
    {
      at: 1.5,
      post: {
        person: TOM,
        ref: "treat-yo-self",
        text: "It’s the best day of the year. Treat Yo Self!",
      },
    },
    { at: 2.5, react: { ref: "treat-yo-self", person: LESLIE, emoji: "🔥" } },
    { at: 4.5, presence: { person: DONNA, online: true } },
    {
      at: 6,
      post: {
        person: DONNA,
        text: "Treat Yo Self 2026! Ben, you’re coming with us. Put down the spreadsheet.",
      },
    },
    {
      at: 9.25,
      post: {
        person: ANDY_P,
        ref: "network-connectivity",
        text: "Leslie, I typed your symptoms into the thing up here and it says you could have “network connectivity problems.”",
      },
    },
    { at: 10.25, react: { ref: "network-connectivity", person: APRIL, emoji: "😂" } },
    { at: 11, react: { ref: "network-connectivity", person: TOM, emoji: "💀" } },
    {
      at: 13.5,
      post: {
        person: LESLIE,
        text: "Andy, that’s the Wi-Fi error page.",
      },
    },
    {
      at: 16.5,
      post: {
        person: ANDY_P,
        text: "Sounds like a case for Burt Macklin, FBI.",
      },
    },
    {
      at: 19.5,
      post: {
        person: APRIL,
        text: "Burt Macklin is dead. I’m Janet Snakehole.",
      },
    },
    {
      at: 22.75,
      post: {
        person: RON,
        ref: "know-more",
        text: "Just came back from the hardware store. Told the clerk, “I know more than you.”",
      },
    },
    { at: 23.75, react: { ref: "know-more", person: APRIL, emoji: "❤️" } },
    {
      at: 26.5,
      post: {
        person: LESLIE,
        text: "Ron, we still have four department meetings on the calendar today.",
      },
    },
    {
      at: 29.5,
      post: {
        person: RON,
        ref: "march-31",
        text: "April scheduled all of them for March 31st because she didn’t think March 31st existed.",
      },
    },
    {
      at: 30.75,
      edit: {
        ref: "march-31",
        text: "April scheduled **ninety-four** meetings for March 31st because she didn’t think March 31st existed.",
      },
    },
    { at: 31.75, react: { ref: "march-31", person: TOM, emoji: "😂" } },
    {
      at: 34,
      post: {
        person: APRIL,
        text: "Thirty days has September, April, March, and November. Not my fault.",
      },
    },
    {
      at: 37.5,
      post: {
        person: LESLIE,
        text: "Emergency breakfast meeting at JJ’s right now. Bringing Ron’s order.",
        forward: "bacon-eggs",
      },
    },
    {
      at: 41,
      post: {
        person: TOM,
        text: "Also I’m pitching a new app: it’s like Caper, but every message plays a DJ airhorn.",
      },
    },
    { at: 44, post: { person: DONNA, text: "No." } },
    { at: 46.25, post: { person: RON, text: "Delete all pictures of Ron." } },
    { at: 48.5, reply: { ref: "budget-check", person: TOM, text: "Ben bought a Batman suit. Case closed." } },
    { at: 51, voice: { person: LESLIE, joined: true } },
    { at: 52, voice: { person: ANDY_P, joined: true } },
    // Reset voice and presence before the loop restarts.
    { at: 54.75, voice: { person: LESLIE, joined: false } },
    { at: 55, voice: { person: ANDY_P, joined: false } },
    { at: 55.25, presence: { person: DONNA, online: false } },
  ],
};

// ---------------------------------------------------------------------------
// 7. Silicon Valley — "Not Hotdog" / "Tabs vs. Spaces"
// ---------------------------------------------------------------------------

const [JARED, RICHARD, GILFOYLE, DINESH, ERLICH, JIAN_YANG, MONICA_SV] = [0, 1, 2, 3, 4, 5, 6] as const;

const siliconValley: ShowScenario = {
  slug: "silicon-valley",
  space: { id: "demosilv0001", name: "Pied Piper", icon: "/images/demo-spaces/silicon-valley.svg" },
  channels: [
    { id: "demosilw0001", name: "war-room" },
    { id: "demosilh0001", name: "hacker-hostel" },
  ],
  people: [
    { id: "demojard0001", username: "jared", displayName: "Jared", avatarId: 31 },
    { id: "demorich0002", username: "richard", displayName: "Richard", avatarId: 11 },
    { id: "demogilf0003", username: "gilfoyle", displayName: "Gilfoyle", avatarId: 47 },
    { id: "demodine0004", username: "dinesh", displayName: "Dinesh", avatarId: 66 },
    { id: "demoerli0005", username: "erlich", displayName: "Erlich", avatarId: 83 },
    { id: "demojian0006", username: "jianyang", displayName: "Jian-Yang", avatarId: 115 },
    { id: "demomons0007", username: "monica", displayName: "Monica", avatarId: 141 },
  ],
  viewerIndex: JARED,
  directs: [
    { id: "demodmsilv01", peer: JARED },
    { id: "demodmsilv02", peer: RICHARD, unread: 2 },
    { id: "demodmsilv03", peer: MONICA_SV, unread: 0 },
  ],
  inbox: [
    { id: "demovinbx001", person: GILFOYLE, kind: "reply", body: "Always blue.", minutesAgo: 7 },
    {
      id: "demovinbx002",
      person: RICHARD,
      kind: "reaction",
      body: "I made a Scrum board so we can pivot with emotional safety.",
      minutesAgo: 5,
      emoji: "❤️",
    },
    {
      id: "demovinbx003",
      person: DINESH,
      kind: "reaction",
      body: "I made a Scrum board so we can pivot with emotional safety.",
      minutesAgo: 3,
      emoji: "😂",
    },
  ],
  seed: [
    {
      channel: 1,
      ref: "anton-rack",
      person: GILFOYLE,
      minutesAgo: 98,
      text: "The server rack in the garage is named Anton. Do not unplug Anton to make toast.",
      reactions: [["💀", [DINESH, JARED]]],
      replies: [{ person: ERLICH, text: "That breaker has been temperamental since 2011." }],
    },
    {
      channel: 1,
      person: JIAN_YANG,
      minutesAgo: 90,
      text: "Erlich Bachman, this is your mom, and you, you are not my baby.",
    },
    {
      channel: 0,
      ref: "weissman",
      person: RICHARD,
      minutesAgo: 42,
      text: "We just hit a 5.2 Weissman score in the benchmark. Middle-out compression actually works.",
      pinnedBy: JARED,
      reactions: [["🔥", [MONICA_SV, JARED]]],
    },
    {
      channel: 0,
      person: ERLICH,
      minutesAgo: 36,
      text: "We’re making the world a better place through Paxos algorithms for consensus protocols.",
    },
    {
      channel: 0,
      ref: "not-hotdog",
      person: JIAN_YANG,
      minutesAgo: 22,
      text: "I built SeeFood. The Shazam for food. Right now it does hotdog, and not hotdog.",
      reactions: [["😂", [DINESH, GILFOYLE]]],
      replies: [
        { person: ERLICH, text: "It’s a masterpiece, Jian-Yang. Tell them about the eight recipes for octopus." },
      ],
    },
    {
      channel: 0,
      ref: "scrum-board",
      person: JARED,
      minutesAgo: 8,
      text: "I made a Scrum board so we can pivot with emotional safety.",
      reactions: [["❤️", [RICHARD]]],
      replies: [{ person: GILFOYLE, text: "Always blue." }],
    },
    {
      channel: 0,
      person: DINESH,
      minutesAgo: 3,
      text: "Wait, why did the linter just reformat every file in the repo?",
    },
  ],
  initialVoice: [ERLICH],
  initialOnline: [JARED, RICHARD, GILFOYLE, DINESH, ERLICH, JIAN_YANG],
  loopSeconds: 56,
  steps: [
    {
      at: 1.5,
      post: {
        person: RICHARD,
        ref: "tabs-spaces",
        text: "Because someone pushed spaces instead of tabs. Tabs are one character, Dinesh. One!",
      },
    },
    { at: 2.75, react: { ref: "tabs-spaces", person: GILFOYLE, emoji: "😂" } },
    {
      at: 4.75,
      post: {
        person: DINESH,
        text: "Nobody cares about eight extra bytes per line except you, Richard.",
      },
    },
    {
      at: 7.75,
      post: {
        person: RICHARD,
        text: "Multiply eight bytes by a million lines and you’re shipping bloatware.",
      },
    },
    {
      at: 10.75,
      post: {
        person: GILFOYLE,
        ref: "code-review",
        text: "Your code is fine, Dinesh. I only rewrote it because I have standards and you have a keyboard.",
      },
    },
    { at: 11.75, react: { ref: "code-review", person: ERLICH, emoji: "💀" } },
    { at: 13.5, presence: { person: MONICA_SV, online: true } },
    {
      at: 15.5,
      post: {
        person: MONICA_SV,
        text: "Quick reminder: the board demo is in twenty minutes. Please tell me the build is green.",
      },
    },
    {
      at: 18.5,
      post: {
        person: JIAN_YANG,
        ref: "pizza-test",
        text: "I tested SeeFood on Monica’s pizza. Result: Not Hotdog. 100% accuracy.",
      },
    },
    { at: 19.5, react: { ref: "pizza-test", person: DINESH, emoji: "🔥" } },
    { at: 20.25, react: { ref: "pizza-test", person: RICHARD, emoji: "😂" } },
    {
      at: 22.75,
      post: {
        person: ERLICH,
        text: "As Chief Evangelism Officer, I am proud to announce our Series B valuation is practically inevitable.",
      },
    },
    {
      at: 26,
      post: {
        person: GILFOYLE,
        text: "If by inevitable you mean the garage circuit just tripped again.",
        forward: "anton-rack",
      },
    },
    {
      at: 29.25,
      post: {
        person: RICHARD,
        ref: "deploy-fix",
        text: "Pushing the hotfix now. Do not touch main.",
      },
    },
    {
      at: 30.5,
      edit: {
        ref: "deploy-fix",
        text: "Pushing the hotfix now. **Seriously, do not touch main.**",
      },
    },
    { at: 31.5, react: { ref: "deploy-fix", person: MONICA_SV, emoji: "💀" } },
    {
      at: 34,
      post: {
        person: DINESH,
        text: "Okay, compression ratio is holding at 5.2x and latency is under 12ms.",
      },
    },
    {
      at: 37.5,
      post: {
        person: GILFOYLE,
        text: "You’re welcome. I migrated it off Dinesh’s laptop.",
      },
    },
    {
      at: 40.75,
      post: {
        person: MONICA_SV,
        text: "Great. Don’t change a single line before we walk into Raviga.",
      },
    },
    {
      at: 44,
      post: {
        person: JIAN_YANG,
        text: "New Pied Piper is ready. I own 100%.",
      },
    },
    {
      at: 47,
      post: {
        person: ERLICH,
        text: "Jian-Yang!!",
      },
    },
    {
      at: 49,
      reply: {
        ref: "scrum-board",
        person: RICHARD,
        text: "Thanks Jared, honestly don’t know what we’d do without you.",
      },
    },
    { at: 51.25, voice: { person: GILFOYLE, joined: true } },
    { at: 52.25, voice: { person: DINESH, joined: true } },
    // Reset voice and presence before the loop restarts.
    { at: 54.75, voice: { person: GILFOYLE, joined: false } },
    { at: 55, voice: { person: DINESH, joined: false } },
    { at: 55.25, presence: { person: MONICA_SV, online: false } },
  ],
};

export const shows: readonly ShowScenario[] = [seinfeld, office, friends, arrested, breakingBad, parks, siliconValley];

export function pickShow(slug?: string): ShowScenario {
  if (slug) {
    const match = shows.find((show) => show.slug === slug);
    if (match) return match;
  }
  return shows[Math.floor(Math.random() * shows.length)]!;
}
