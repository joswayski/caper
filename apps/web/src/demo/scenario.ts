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

export const shows: readonly ShowScenario[] = [seinfeld, office, friends, arrested];

export function pickShow(slug?: string): ShowScenario {
  if (slug) {
    const match = shows.find((show) => show.slug === slug);
    if (match) return match;
  }
  return shows[Math.floor(Math.random() * shows.length)]!;
}
