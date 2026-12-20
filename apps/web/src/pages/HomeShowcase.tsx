import {
  Fragment,
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
} from "react";
import { ArrowRight, FileText, Film, Loader2, Mic, Pause, Play, Search, X } from "lucide-react";
import { avatarUrl } from "../account/avatar";
import type { DraftAttachment } from "../chat/Attachments";
import Composer, { type ComposerAttachments, type ComposerHandle } from "../chat/Composer";
import "../chat/chat.css";
import { createStrataSeedFromWaveform, drawPreviewWaveform } from "../chat/strata";
import {
  decodeWaveform,
  formatVoiceDuration,
  resampleWaveform,
  voiceFilename,
  type VoiceRecording,
} from "../chat/voice";
import SquishyCaper, { type SquishyCaperHandle } from "../components/SquishyCaper";
import type { SquishyVariant } from "../components/squishy-variants";
import { shows } from "../demo/scenario";
import {
  evaluateCaperQL,
  extractNormalizedWords,
  normalizeStem,
  parseCaperQL,
  tokenizeCaperQLForHighlight,
  type CaperQLNode,
  type EvaluableSearchDoc,
} from "../spaces/caperql";
import "./home-showcase.css";

type DemoHitKind = "video" | "image" | "voice" | "document" | "emoji" | "message";
type HasFilter = "all" | "video" | "image" | "voice" | "document" | "emoji";

interface DemoSearchItem {
  id: string;
  author: string;
  authorHandle: string;
  space: string;
  channel: string;
  time: string;
  createdAtMs: number;
  badge?: string;
  kind: DemoHitKind;
  snippet: string;
  /** Semantic + visual + spoken terms indexed behind the scenes, just like Caper's multimodal index. */
  indexTerms: string;
  thumb?: string;
  timestamp?: string;
  fileName?: string;
  fileSize?: string;
  voiceDuration?: string;
  voicePeaks?: readonly number[];
  audioUrl?: string;
  isUserAdded?: boolean;
  indexState?: "indexing" | "indexed" | "local";
}

const BASE_NOW = Date.UTC(2026, 11, 18, 14, 0, 0);
const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

/**
 * Rich multimodal items anchored strictly inside the 7 `/demo` spaces,
 * using the exact usernames and channel names from `apps/web/src/demo/scenario.ts`.
 */
const DEMO_MULTIMODAL_ITEMS: readonly DemoSearchItem[] = [
  // ---- Voice transcripts (7) ----
  {
    id: "mm-parks-bacon-voice",
    author: "Ron",
    authorHandle: "ron",
    space: "Parks & Rec",
    channel: "#jjs-diner",
    time: "18m ago",
    createdAtMs: BASE_NOW - 18 * MIN,
    badge: "Voice transcript",
    kind: "voice",
    snippet: "“Wait, wait. What I said was: give me all the bacon and eggs you have.”",
    indexTerms: "ron swanson bacon eggs breakfast diner waffles jjs parks rec voice note audio transcript",
    voiceDuration: "0:06",
    voicePeaks: [
      0.24, 0.52, 0.78, 0.44, 0.3, 0.68, 0.94, 0.86, 0.62, 0.4, 0.72, 0.88, 0.76, 0.48, 0.34, 0.66, 0.9, 0.82, 0.54,
      0.36, 0.42, 0.28, 0.22, 0.16,
    ],
  },
  {
    id: "mm-office-stayin-alive-voice",
    author: "Michael",
    authorHandle: "michael",
    space: "The Office",
    channel: "#scranton",
    time: "2h ago",
    createdAtMs: BASE_NOW - 2 * HOUR,
    badge: "Voice transcript",
    kind: "voice",
    snippet: "“First I was afraid, I was petrified... Ah, ah, ah, ah, stayin’ alive, stayin’ alive!”",
    indexTerms: "stayin staying alive cpr bee gees singing michael scott office scranton voice note audio transcript",
    voiceDuration: "0:11",
    voicePeaks: [
      0.32, 0.48, 0.7, 0.88, 0.64, 0.42, 0.76, 0.94, 0.84, 0.58, 0.9, 0.96, 0.72, 0.5, 0.8, 0.86, 0.66, 0.44, 0.74,
      0.82, 0.6, 0.38, 0.46, 0.28,
    ],
  },
  {
    id: "mm-seinfeld-whale-voice",
    author: "George",
    authorHandle: "george",
    space: "Seinfeld",
    channel: "#monks-cafe",
    time: "6h ago",
    createdAtMs: BASE_NOW - 6 * HOUR,
    badge: "Voice transcript",
    kind: "voice",
    snippet: "“The sea was angry that day, my friends, like an old man trying to send back soup in a deli.”",
    indexTerms: "whale sea angry soup deli marine biologist titleist golf ball seinfeld george voice note transcript",
    voiceDuration: "0:09",
    voicePeaks: [
      0.18, 0.36, 0.62, 0.84, 0.72, 0.48, 0.9, 0.95, 0.78, 0.56, 0.4, 0.68, 0.86, 0.74, 0.52, 0.38, 0.64, 0.8, 0.66,
      0.44, 0.3, 0.42, 0.26, 0.18,
    ],
  },
  {
    id: "mm-friends-pivot-voice",
    author: "Ross",
    authorHandle: "ross",
    space: "Friends",
    channel: "#central-perk",
    time: "Yesterday",
    createdAtMs: BASE_NOW - DAY - 2 * HOUR,
    badge: "Voice transcript",
    kind: "voice",
    snippet: "“PIVOT! PIVOT! PIVOT! Look, I drew a sketch of the stairwell!”",
    indexTerms: "pivot couch stairs sofa sketch ross chandler rachel friends voice note audio transcript",
    voiceDuration: "0:05",
    voicePeaks: [
      0.42, 0.92, 0.88, 0.34, 0.96, 0.9, 0.3, 0.94, 0.86, 0.48, 0.62, 0.74, 0.56, 0.44, 0.68, 0.78, 0.52, 0.36, 0.4,
      0.28, 0.22, 0.18, 0.16, 0.14,
    ],
  },
  {
    id: "mm-pp-tabs-voice",
    author: "Richard",
    authorHandle: "richard",
    space: "Pied Piper",
    channel: "#war-room",
    time: "Yesterday",
    createdAtMs: BASE_NOW - DAY - 6 * HOUR,
    badge: "Voice transcript",
    kind: "voice",
    snippet:
      "“Tabs are one character, Dinesh. One! Multiply eight bytes by a million lines and you’re shipping bloatware.”",
    indexTerms: "tabs spaces bloatware bytes linter richard dinesh pied piper silicon valley voice note transcript",
    voiceDuration: "0:07",
    voicePeaks: [
      0.28, 0.64, 0.84, 0.7, 0.46, 0.82, 0.92, 0.66, 0.42, 0.76, 0.88, 0.72, 0.54, 0.38, 0.78, 0.9, 0.8, 0.6, 0.44,
      0.52, 0.36, 0.28, 0.2, 0.14,
    ],
  },
  {
    id: "mm-bb-knocks-voice",
    author: "Walter",
    authorHandle: "heisenberg",
    space: "Breaking Bad",
    channel: "#superlab",
    time: "2d ago",
    createdAtMs: BASE_NOW - 2 * DAY - HOUR,
    badge: "Voice transcript",
    kind: "voice",
    snippet: "“You clearly don’t know who you’re talking to, so let me clue you in. I am the one who knocks.”",
    indexTerms: "walter heisenberg knocks danger chemistry breaking bad superlab voice note audio transcript",
    voiceDuration: "0:08",
    voicePeaks: [
      0.2, 0.38, 0.52, 0.76, 0.88, 0.62, 0.44, 0.82, 0.94, 0.78, 0.58, 0.46, 0.72, 0.86, 0.92, 0.68, 0.5, 0.36, 0.48,
      0.34, 0.24, 0.18, 0.16, 0.12,
    ],
  },
  {
    id: "mm-ad-dozens-voice",
    author: "Tobias",
    authorHandle: "tobias",
    space: "Arrested Dev.",
    channel: "#model-home",
    time: "2d ago",
    createdAtMs: BASE_NOW - 2 * DAY - 5 * HOUR,
    badge: "Voice transcript",
    kind: "voice",
    snippet: "“There are dozens of us! Dozens! Also I accidentally blue myself before the audition.”",
    indexTerms: "tobias dozens blue myself audition arrested development model home voice note audio transcript",
    voiceDuration: "0:06",
    voicePeaks: [
      0.34, 0.76, 0.9, 0.54, 0.38, 0.86, 0.92, 0.64, 0.42, 0.72, 0.8, 0.58, 0.46, 0.68, 0.74, 0.52, 0.38, 0.56, 0.42,
      0.3, 0.24, 0.18, 0.14, 0.12,
    ],
  },

  // ---- Unique Photos (6 — zero duplicate images!) ----
  {
    id: "mm-parks-waffles-photo",
    author: "Leslie",
    authorHandle: "leslie",
    space: "Parks & Rec",
    channel: "#jjs-diner",
    time: "32m ago",
    createdAtMs: BASE_NOW - 32 * MIN,
    badge: "Photo match",
    kind: "image",
    snippet: "Whipped cream ratio at JJ’s is undefeated. Ron’s plate is on the right.",
    indexTerms:
      "waffles whipped cream breakfast bacon eggs diner plate food photo picture leslie ron jjs diner parks rec",
    thumb: "/images/demo-search/waffles-diner.webp",
  },
  {
    id: "mm-seinfeld-tiny-hat",
    author: "Elaine",
    authorHandle: "elaine",
    space: "Seinfeld",
    channel: "#monks-cafe",
    time: "45m ago",
    createdAtMs: BASE_NOW - 45 * MIN,
    badge: "Photo match",
    kind: "image",
    snippet: "found this on my camera roll outside Monk’s",
    indexTerms:
      "tiny hat capybara animal photo image picture funny cute costume outfit green seinfeld elaine monks cafe",
    thumb: "/images/demo-tiny-hat.webp",
  },
  {
    id: "mm-office-chili-photo",
    author: "Kevin",
    authorHandle: "kevin",
    space: "The Office",
    channel: "#scranton",
    time: "3h ago",
    createdAtMs: BASE_NOW - 3 * HOUR,
    badge: "Photo match",
    kind: "image",
    snippet: "The trick is to undercook the onions. Everybody is going to get to know each other in the pot.",
    indexTerms: "chili pot onions carpet office lunch food recipe photo image kevin scranton dunder mifflin",
    thumb: "/images/demo-search/chili-pot.webp",
  },
  {
    id: "mm-friends-coffee-photo",
    author: "Rachel",
    authorHandle: "rachel",
    space: "Friends",
    channel: "#central-perk",
    time: "5h ago",
    createdAtMs: BASE_NOW - 5 * HOUR,
    badge: "Photo match",
    kind: "image",
    snippet: "Saved the orange couch before anyone else got here — lattes are up.",
    indexTerms: "coffee latte cappuccino mugs orange couch sofa cafe photo image rachel gunther central perk friends",
    thumb: "/images/demo-search/coffee-couch.webp",
  },
  {
    id: "mm-ad-banana-photo",
    author: "Michael",
    authorHandle: "michael",
    space: "Arrested Dev.",
    channel: "#banana-stand",
    time: "9h ago",
    createdAtMs: BASE_NOW - 9 * HOUR,
    badge: "Photo match",
    kind: "image",
    snippet: "Rebuilt the boardwalk kiosk before lunch. There’s always money in the banana stand.",
    indexTerms:
      "banana stand yellow kiosk pier ocean boardwalk frozen chocolate photo image michael bluth arrested dev",
    thumb: "/images/demo-search/banana-stand.webp",
  },
  {
    id: "mm-pp-whiteboard-photo",
    author: "Gilfoyle",
    authorHandle: "gilfoyle",
    space: "Pied Piper",
    channel: "#war-room",
    time: "11h ago",
    createdAtMs: BASE_NOW - 11 * HOUR,
    badge: "Photo match",
    kind: "image",
    snippet: "Updated the middle-out tree and latency numbers before Dinesh breaks the build again.",
    indexTerms:
      "whiteboard diagram compression algorithm tree latency chart math photo image gilfoyle richard pied piper",
    thumb: "/images/demo-search/whiteboard-algo.webp",
  },

  // ---- Video clips with timestamps (5) ----
  {
    id: "mm-bb-magnets-video",
    author: "Jesse",
    authorHandle: "capncook",
    space: "Breaking Bad",
    channel: "#superlab",
    time: "1h ago",
    createdAtMs: BASE_NOW - HOUR,
    badge: "Video match · 0:38",
    kind: "video",
    snippet: "Yeah, magnets! Oh! Pulls the laptop right off the shelf — desert test clip.",
    indexTerms: "magnets science rv desert sunset truck electromagnet laptop breaking bad jesse walter video clip 0:38",
    thumb: "/images/demo-search/desert-rv.webp",
    timestamp: "0:38",
  },
  {
    id: "mm-parks-mouserat-video",
    author: "Andy",
    authorHandle: "burtmacklin",
    space: "Parks & Rec",
    channel: "#city-hall",
    time: "4h ago",
    createdAtMs: BASE_NOW - 4 * HOUR,
    badge: "Video match · 0:19",
    kind: "video",
    snippet: "Soundcheck clip for Mouse Rat tonight with the new cowboy speaker setup",
    indexTerms: "mouse rat speaker cowboy hat rehearsal video clip 0:19 music burt macklin andy parks rec",
    thumb: "/images/demo-spaces/jbl-cowboy.webp",
    timestamp: "0:19",
  },
  {
    id: "mm-ad-illusion-video",
    author: "G.O.B.",
    authorHandle: "gob",
    space: "Arrested Dev.",
    channel: "#banana-stand",
    time: "14h ago",
    createdAtMs: BASE_NOW - 14 * HOUR,
    badge: "Video match · 0:27",
    kind: "video",
    snippet: "It’s an illusion, Michael. Full pier rehearsal from the boardwalk.",
    indexTerms: "gob illusion magic trick pier boardwalk banana stand video clip 0:27 arrested dev",
    thumb: "/images/demo-search/banana-stand.webp",
    timestamp: "0:27",
  },
  {
    id: "mm-pp-benchmark-video",
    author: "Dinesh",
    authorHandle: "dinesh",
    space: "Pied Piper",
    channel: "#hacker-hostel",
    time: "Yesterday",
    createdAtMs: BASE_NOW - DAY - 4 * HOUR,
    badge: "Video match · 0:44",
    kind: "video",
    snippet: "Screen recording of the live video-chat compression demo running without a single dropped frame",
    indexTerms: "pied piper compression demo video chat screen recording whiteboard dinesh richard video clip 0:44",
    thumb: "/images/demo-search/whiteboard-algo.webp",
    timestamp: "0:44",
  },
  {
    id: "mm-seinfeld-golf-video",
    author: "Kramer",
    authorHandle: "kramer",
    space: "Seinfeld",
    channel: "#monks-cafe",
    time: "3d ago",
    createdAtMs: BASE_NOW - 3 * DAY - 4 * HOUR,
    badge: "Video match · 1:08",
    kind: "video",
    snippet: "Hitting six hundred Titleists out at Rockaway Beach — hole in one!",
    indexTerms: "titleist golf ball rockaway beach ocean kramer seinfeld video clip 1:08 whale",
    thumb: "/images/demo-spaces/dario-bling.webp",
    timestamp: "1:08",
  },

  // ---- PDFs & Documents (7) ----
  {
    id: "mm-parks-harvest-pdf",
    author: "Leslie",
    authorHandle: "leslie",
    space: "Parks & Rec",
    channel: "#city-hall",
    time: "1h ago",
    createdAtMs: BASE_NOW - 95 * MIN,
    badge: "Document match",
    kind: "document",
    snippet: "I color-coded the 400-page Harvest Festival binder. Please read tabs A through Q before 9:00.",
    indexTerms: "harvest festival binder pdf document tabs leslie knope parks rec city hall planning",
    fileName: "harvest-festival-binder.pdf",
    fileSize: "18.6 MB",
  },
  {
    id: "mm-pp-weissman-pdf",
    author: "Richard",
    authorHandle: "richard",
    space: "Pied Piper",
    channel: "#war-room",
    time: "5h ago",
    createdAtMs: BASE_NOW - 5 * HOUR - 15 * MIN,
    badge: "Document match",
    kind: "document",
    snippet: "We just hit a 5.2 Weissman score in the benchmark. Middle-out compression actually works.",
    indexTerms: "weissman score benchmark middle-out compression latency pdf report pied piper silicon valley richard",
    fileName: "weissman-5.2-benchmark.pdf",
    fileSize: "2.1 MB",
  },
  {
    id: "mm-office-cpr-pdf",
    author: "Michael",
    authorHandle: "michael",
    space: "The Office",
    channel: "#party-planning",
    time: "Yesterday",
    createdAtMs: BASE_NOW - DAY,
    badge: "Document match",
    kind: "document",
    snippet: "Mandatory CPR training in the conference room at 10. Do not be late.",
    indexTerms: "cpr training memo pdf document office michael dwight party planning cake",
    fileName: "cpr-training-memo.pdf",
    fileSize: "412 KB",
  },
  {
    id: "mm-seinfeld-vandelay-pdf",
    author: "George",
    authorHandle: "george",
    space: "Seinfeld",
    channel: "#monks-cafe",
    time: "Yesterday",
    createdAtMs: BASE_NOW - DAY - 8 * HOUR,
    badge: "Document match",
    kind: "document",
    snippet: "Vandelay Industries latex salesman resume and references — remember to say you work here.",
    indexTerms: "vandelay industries latex resume salesman pdf document george seinfeld monks cafe",
    fileName: "vandelay-latex-proposal.pdf",
    fileSize: "1.3 MB",
  },
  {
    id: "mm-ad-banana-pdf",
    author: "Michael",
    authorHandle: "michael",
    space: "Arrested Dev.",
    channel: "#banana-stand",
    time: "2d ago",
    createdAtMs: BASE_NOW - 2 * DAY,
    badge: "Document match",
    kind: "document",
    snippet: "There’s always money in the banana stand — Q4 ledger attached.",
    indexTerms: "banana stand money ledger q4 accounting pdf document arrested dev bluth michael george",
    fileName: "banana-stand-ledger.pdf",
    fileSize: "940 KB",
  },
  {
    id: "mm-friends-thanksgiving-pdf",
    author: "Monica",
    authorHandle: "monica",
    space: "Friends",
    channel: "#apartment-20",
    time: "2d ago",
    createdAtMs: BASE_NOW - 2 * DAY - 7 * HOUR,
    badge: "Document match",
    kind: "document",
    snippet: "Minute-by-minute oven schedule and seating chart for Thanksgiving dinner. Zero substitutions.",
    indexTerms: "thanksgiving menu oven schedule dinner turkey pdf document monica friends apartment 20",
    fileName: "thanksgiving-menu-timeline.pdf",
    fileSize: "580 KB",
  },
  {
    id: "mm-bb-carwash-pdf",
    author: "Saul",
    authorHandle: "saul",
    space: "Breaking Bad",
    channel: "#car-wash",
    time: "3d ago",
    createdAtMs: BASE_NOW - 3 * DAY,
    badge: "Document match",
    kind: "document",
    snippet: "You don’t want a criminal lawyer. You want a criminal lawyer. Lease paperwork attached.",
    indexTerms: "saul goodman criminal lawyer lease car wash llc pdf document breaking bad",
    fileName: "car-wash-lease.pdf",
    fileSize: "1.2 MB",
  },

  // ---- Custom Emojis & GIFs (6) ----
  {
    id: "mm-seinfeld-cowboy-emoji",
    author: "Kramer",
    authorHandle: "kramer",
    space: "Seinfeld",
    channel: "#monks-cafe",
    time: "3h ago",
    createdAtMs: BASE_NOW - 3 * HOUR - 20 * MIN,
    badge: "Emoji match",
    kind: "emoji",
    snippet: ":yeehaw:",
    indexTerms: "cowboy hat western yeehaw speaker jbl custom emoji meme reaction gif seinfeld kramer",
    thumb: "/images/demo-spaces/jbl-cowboy.webp",
  },
  {
    id: "mm-seinfeld-bling-gif",
    author: "George",
    authorHandle: "george",
    space: "Seinfeld",
    channel: "#apartment-5a",
    time: "Yesterday",
    createdAtMs: BASE_NOW - DAY - 3 * HOUR,
    badge: "GIF match",
    kind: "emoji",
    snippet: ":bling:",
    indexTerms: "bling chain jewelry flexing rich gif meme custom emoji reaction george seinfeld",
    thumb: "/images/demo-spaces/dario-bling.webp",
  },
  {
    id: "mm-office-nerd-emoji",
    author: "Dwight",
    authorHandle: "dwight",
    space: "The Office",
    channel: "#scranton",
    time: "2d ago",
    createdAtMs: BASE_NOW - 2 * DAY - 3 * HOUR,
    badge: "Emoji match",
    kind: "emoji",
    snippet: ":actually: Question — which bear is best?",
    indexTerms: "nerd glasses actually bear beets battlestar emoji reaction dwight office custom emoji",
    thumb: "/images/demo-emoji/1f913.svg",
  },
  {
    id: "mm-parks-waffle-emoji",
    author: "Leslie",
    authorHandle: "leslie",
    space: "Parks & Rec",
    channel: "#jjs-diner",
    time: "2d ago",
    createdAtMs: BASE_NOW - 2 * DAY - 9 * HOUR,
    badge: "Emoji match",
    kind: "emoji",
    snippet: ":waffle-time: Friends, waffles, work.",
    indexTerms: "waffle waffles breakfast emoji reaction leslie parks rec jjs diner custom emoji",
    thumb: "/emoji/twemoji-15/1f9c7.svg",
  },
  {
    id: "mm-pp-hotdog-emoji",
    author: "Jian-Yang",
    authorHandle: "jianyang",
    space: "Pied Piper",
    channel: "#hacker-hostel",
    time: "3d ago",
    createdAtMs: BASE_NOW - 3 * DAY - HOUR,
    badge: "Emoji match",
    kind: "emoji",
    snippet: ":hotdog: SeeFood v2 — Hotdog. 100% accuracy.",
    indexTerms: "hotdog not hotdog seefood food emoji reaction jian yang pied piper silicon valley custom emoji",
    thumb: "/emoji/twemoji-15/1f32d.svg",
  },
  {
    id: "mm-friends-pizza-emoji",
    author: "Joey",
    authorHandle: "joey",
    space: "Friends",
    channel: "#apartment-20",
    time: "3d ago",
    createdAtMs: BASE_NOW - 3 * DAY - 7 * HOUR,
    badge: "Emoji match",
    kind: "emoji",
    snippet: ":pizza: The Joey Special — two pizzas!",
    indexTerms: "pizza joey special food slice emoji reaction friends apartment 20 custom emoji",
    thumb: "/emoji/twemoji-15/1f355.svg",
  },
];

function formatDemoAge(minutesAgo: number): string {
  if (minutesAgo < 60) return `${Math.max(1, Math.round(minutesAgo))}m ago`;
  const hours = Math.round(minutesAgo / 60);
  if (hours < 24) return `${hours}h ago`;
  const days = Math.round(hours / 24);
  return days === 1 ? "Yesterday" : `${days}d ago`;
}

function buildFullDemoCorpus(): readonly DemoSearchItem[] {
  const items: DemoSearchItem[] = [...DEMO_MULTIMODAL_ITEMS];
  const seenText = new Set(items.map((item) => item.snippet.toLowerCase()));

  let offsetDays = 3;
  for (const show of shows) {
    const spaceName = show.space.name;
    const mainChannel = show.channels[0]?.name ?? "general";

    for (let i = 0; i < show.seed.length; i++) {
      const post = show.seed[i];
      const person = show.people[post.person];
      if (!person) continue;
      const channelName = show.channels[post.channel]?.name ?? mainChannel;
      const clean = post.text.replace(/\*\*/g, "").replace(/\*/g, "");
      if (!seenText.has(clean.toLowerCase())) {
        seenText.add(clean.toLowerCase());
        const ageMin = post.minutesAgo + offsetDays * 1440;
        items.push({
          id: `demo-seed-${show.slug}-${i}`,
          author: person.displayName,
          authorHandle: person.username,
          space: spaceName,
          channel: `#${channelName}`,
          time: formatDemoAge(ageMin),
          createdAtMs: BASE_NOW - ageMin * MIN,
          kind: "message",
          snippet: clean,
          indexTerms: `${clean} ${person.displayName} ${person.username} ${spaceName} ${channelName}`.toLowerCase(),
        });
      }

      if (post.replies) {
        for (let r = 0; r < post.replies.length; r++) {
          const rep = post.replies[r];
          const repPerson = show.people[rep.person];
          if (!repPerson) continue;
          const repClean = rep.text.replace(/\*\*/g, "").replace(/\*/g, "");
          if (seenText.has(repClean.toLowerCase())) continue;
          seenText.add(repClean.toLowerCase());
          const ageMin = Math.max(1, post.minutesAgo - 2) + offsetDays * 1440;
          items.push({
            id: `demo-reply-${show.slug}-${i}-${r}`,
            author: repPerson.displayName,
            authorHandle: repPerson.username,
            space: spaceName,
            channel: `#${channelName}`,
            time: formatDemoAge(ageMin),
            createdAtMs: BASE_NOW - ageMin * MIN,
            kind: "message",
            snippet: repClean,
            indexTerms:
              `${repClean} ${repPerson.displayName} ${repPerson.username} ${spaceName} ${channelName}`.toLowerCase(),
          });
        }
      }
    }

    for (let s = 0; s < show.steps.length; s++) {
      const step = show.steps[s];
      if (!("post" in step)) continue;
      const person = show.people[step.post.person];
      if (!person) continue;
      const clean = step.post.text.replace(/\*\*/g, "").replace(/\*/g, "");
      if (clean.length < 10 || seenText.has(clean.toLowerCase())) continue;
      seenText.add(clean.toLowerCase());
      const ageMin = Math.round(step.at) + offsetDays * 1440;
      items.push({
        id: `demo-step-${show.slug}-${s}`,
        author: person.displayName,
        authorHandle: person.username,
        space: spaceName,
        channel: `#${mainChannel}`,
        time: formatDemoAge(ageMin),
        createdAtMs: BASE_NOW - ageMin * MIN,
        kind: "message",
        snippet: clean,
        indexTerms: `${clean} ${person.displayName} ${person.username} ${spaceName} ${mainChannel}`.toLowerCase(),
      });
    }

    offsetDays += 1;
  }

  return items;
}

const INITIAL_DEMO_CORPUS = buildFullDemoCorpus();

/** Deduplicated directory of all `/demo` people & channels for live CaperQL typeahead! */
interface DemoUserHint {
  username: string;
  displayName: string;
  space: string;
  channel?: string;
  avatarId?: number;
  online?: boolean;
}

interface DemoChannelHint {
  name: string;
  space: string;
}

const DEMO_USERS: readonly DemoUserHint[] = (() => {
  const seen = new Set<string>();
  const list: DemoUserHint[] = [];
  for (const show of shows) {
    const onlineSet = new Set(show.initialOnline);
    const mainChannel = show.channels[0]?.name;
    show.people.forEach((p, idx) => {
      const key = p.username.toLowerCase();
      if (seen.has(key)) return;
      seen.add(key);
      list.push({
        username: p.username,
        displayName: p.displayName,
        space: show.space.name,
        channel: mainChannel ? `#${mainChannel}` : undefined,
        avatarId: p.avatarId,
        online: onlineSet.has(idx),
      });
    });
  }
  return list;
})();

function resolveDemoUser(rawToken: string): DemoUserHint | null {
  const clean = rawToken.replace(/^@/, "").replace(/^"|"$/g, "").trim().toLowerCase();
  if (!clean) return null;
  if (clean === "me" || clean === "you") {
    return { username: "me", displayName: "You", space: "Your session", online: true };
  }
  return (
    DEMO_USERS.find((u) => u.username.toLowerCase() === clean || u.displayName.toLowerCase() === clean) ??
    DEMO_USERS.find((u) => u.username.toLowerCase().startsWith(clean) && clean.length >= 2) ??
    null
  );
}

const DEMO_CHANNELS: readonly DemoChannelHint[] = (() => {
  const seen = new Set<string>();
  const list: DemoChannelHint[] = [];
  for (const show of shows) {
    for (const ch of show.channels) {
      const key = ch.name.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      list.push({ name: ch.name, space: show.space.name });
    }
  }
  return list;
})();

const HAS_FILTERS: ReadonlyArray<{ id: HasFilter; value: string | null; label: string; detail: string }> = [
  { id: "all", value: null, label: "All", detail: "Everything" },
  { id: "video", value: "video", label: "has:video", detail: "Videos & timestamps" },
  { id: "image", value: "image", label: "has:image", detail: "Photos & screenshots" },
  { id: "voice", value: "voice", label: "has:voice", detail: "Voice notes & transcripts" },
  { id: "document", value: "file", label: "has:file", detail: "PDFs & documents" },
  { id: "emoji", value: "emoji", label: "has:emoji", detail: "Custom emoji & GIFs" },
];

const QUICK_QUERIES = [
  "from:(ron OR leslie)",
  "staying alive",
  '"marine biologist"',
  "has:image",
  "magnets",
  "pivot",
  "-from:jerry whale",
] as const;

const ORBIT_PLATFORMS: ReadonlyArray<{
  id: Extract<SquishyVariant, "mac" | "windows" | "linux" | "iphone" | "android">;
  label: string;
  slot: string;
  phase: number;
}> = [
  { id: "mac", label: "Mac", slot: "slot-mac", phase: 0.4 },
  { id: "windows", label: "Windows", slot: "slot-windows", phase: 1.9 },
  { id: "linux", label: "Linux", slot: "slot-linux", phase: 3.1 },
  { id: "iphone", label: "iPhone", slot: "slot-iphone", phase: 0.8 },
  { id: "android", label: "Android", slot: "slot-android", phase: 4.5 },
];

interface TypeaheadItem {
  key: string;
  label: string;
  detail: string;
  insertText: string;
}

interface TypeaheadGroup {
  heading: string;
  replaceStart: number;
  replaceEnd: number;
  items: TypeaheadItem[];
}

function rankUserMatches(needle: string, users: readonly DemoUserHint[]): DemoUserHint[] {
  if (!needle) return users.slice(0, 7);
  const starts: DemoUserHint[] = [];
  const contains: DemoUserHint[] = [];
  for (const u of users) {
    const userLow = u.username.toLowerCase();
    const nameLow = u.displayName.toLowerCase();
    if (userLow.startsWith(needle) || nameLow.startsWith(needle)) {
      starts.push(u);
    } else if (userLow.includes(needle) || nameLow.includes(needle)) {
      contains.push(u);
    }
  }
  return [...starts, ...contains].slice(0, 7);
}

function rankChannelMatches(needle: string): DemoChannelHint[] {
  if (!needle) return DEMO_CHANNELS.slice(0, 7);
  const starts: DemoChannelHint[] = [];
  const contains: DemoChannelHint[] = [];
  for (const c of DEMO_CHANNELS) {
    const chLow = c.name.toLowerCase();
    const spLow = c.space.toLowerCase();
    if (chLow.startsWith(needle) || spLow.startsWith(needle)) {
      starts.push(c);
    } else if (chLow.includes(needle) || spLow.includes(needle)) {
      contains.push(c);
    }
  }
  return [...starts, ...contains].slice(0, 7);
}

/**
 * Live CaperQL typeahead supporting BOTH flat filters (`from:r`, `in:#m`, `has:v`)
 * AND grouped expressions (`from:(ron OR le` -> suggests Leslie right inside the parens!).
 * Always extends `replaceEnd` to the end of the current token so mid-word edits never double text.
 */
function getDemoTypeahead(query: string, cursorPos: number, includeYou: boolean): TypeaheadGroup | null {
  const before = query.slice(0, cursorPos);
  const after = query.slice(cursorPos);
  const trailingWordLen = /^[^\s(),|]*/.exec(after)?.[0].length ?? 0;
  const replaceEnd = cursorPos + trailingWordLen;
  const users = includeYou
    ? [{ username: "me", displayName: "You", space: "Your uploads" }, ...DEMO_USERS]
    : [{ username: "me", displayName: "You", space: "Your session" }, ...DEMO_USERS];

  // 1. Inside a parenthesized field group like `from:(ron OR le` or `in:(#monks OR #jj`
  const groupMatch = /(?:^|[\s(])-?(from|in|has):\(([^()]*)$/i.exec(before);
  if (groupMatch) {
    const field = groupMatch[1].toLowerCase();
    const inside = groupMatch[2];
    const partMatch = /([^\s,|]*)$/.exec(inside);
    const needleRaw = partMatch ? partMatch[1] : "";
    if (needleRaw === "OR" || needleRaw === "AND" || needleRaw === "NOT") return null;
    const replaceStart = cursorPos - needleRaw.length;
    const needle = needleRaw.replace(/^[@#]/, "").toLowerCase();

    if (field === "from") {
      const items = rankUserMatches(needle, users).map((u) => ({
        key: `g-from-${u.username}`,
        label: u.displayName,
        detail: `@${u.username} · ${u.space}`,
        insertText: u.username,
      }));
      return items.length ? { heading: "From person", replaceStart, replaceEnd, items } : null;
    }

    if (field === "in") {
      const items = rankChannelMatches(needle).map((c) => ({
        key: `g-in-${c.name}`,
        label: `#${c.name}`,
        detail: c.space,
        insertText: `#${c.name}`,
      }));
      return items.length ? { heading: "In channel", replaceStart, replaceEnd, items } : null;
    }

    if (field === "has") {
      const items = HAS_FILTERS.filter((f) => f.value && (!needle || f.value.includes(needle))).map((f) => ({
        key: `g-has-${f.value}`,
        label: f.value!,
        detail: f.detail,
        insertText: f.value!,
      }));
      return items.length ? { heading: "Has media", replaceStart, replaceEnd, items } : null;
    }
  }

  // 2. Standard flat token at cursor: `from:r`, `-from:`, `in:#m`, `has:v`
  const tokenMatch = /(?:^|[\s(])(-?(?:from|in|has):[^\s()]*)$/i.exec(before);
  if (!tokenMatch) return null;
  const fullTok = tokenMatch[1];
  const replaceStart = cursorPos - fullTok.length;
  const negated = fullTok.startsWith("-");
  const body = negated ? fullTok.slice(1) : fullTok;
  const colonIdx = body.indexOf(":");
  const field = body.slice(0, colonIdx).toLowerCase();
  const needle = body
    .slice(colonIdx + 1)
    .replace(/^[@#]/, "")
    .toLowerCase();
  const prefix = negated ? "-" : "";
  const trailingSpace = after.slice(trailingWordLen).startsWith(" ") ? "" : " ";

  if (field === "from") {
    const items = rankUserMatches(needle, users).map((u) => ({
      key: `from-${u.username}`,
      label: u.displayName,
      detail: `@${u.username} · ${u.space}`,
      insertText: `${prefix}from:${u.username}${trailingSpace}`,
    }));
    return items.length ? { heading: "From person", replaceStart, replaceEnd, items } : null;
  }

  if (field === "in") {
    const items = rankChannelMatches(needle).map((c) => ({
      key: `in-${c.name}`,
      label: `#${c.name}`,
      detail: c.space,
      insertText: `${prefix}in:#${c.name}${trailingSpace}`,
    }));
    return items.length ? { heading: "In channel", replaceStart, replaceEnd, items } : null;
  }

  if (field === "has") {
    const items = HAS_FILTERS.filter((f) => f.value && (!needle || f.value.includes(needle))).map((f) => ({
      key: `has-${f.value}`,
      label: `${prefix}has:${f.value}`,
      detail: f.detail,
      insertText: `${prefix}has:${f.value}${trailingSpace}`,
    }));
    return items.length ? { heading: "Has media", replaceStart, replaceEnd, items } : null;
  }

  return null;
}

export default function HomeShowcase() {
  return (
    <section className="showcase shell" aria-labelledby="native-heading">
      <NativeCircleSection />
      <LiveSearchShowcase />
    </section>
  );
}

const ORBIT_CX = 230;
const ORBIT_CY = 230;
const ORBIT_R = 186;
/** Calm clockwise orbit speed (~74s per full revolution). */
const ORBIT_RAD_PER_SEC = 0.085;

function orbitNodePoint(idx: number, orbitAngle: number): { x: number; y: number } {
  const angle = -Math.PI / 2 + (idx * 2 * Math.PI) / ORBIT_PLATFORMS.length + orbitAngle;
  return {
    x: ORBIT_CX + Math.cos(angle) * ORBIT_R,
    y: ORBIT_CY + Math.sin(angle) * ORBIT_R,
  };
}

const ORBIT_NODES_XY = ORBIT_PLATFORMS.map((_, idx) => orbitNodePoint(idx, 0));

interface NetworkPacket {
  from: number;
  to: number;
  /** `inbound`: client -> center Caper server; `outbound`: center Caper server -> client. */
  leg: "inbound" | "outbound";
  /** Target clients to fan out to once an inbound message hits the center server. */
  fanout?: readonly number[];
  /** Physical bounce strength when landing on the server or client Caper. */
  strength?: number;
  t: number;
  duration: number;
}

interface ArrivalRipple {
  nodeIdx: number;
  t: number;
}

function pickRandomMessage(lastSender: number): { from: number; targets: number[] } {
  const count = ORBIT_PLATFORMS.length;
  // ~18% chance of a natural double-text from the same device, otherwise pick another device
  let from = Math.floor(Math.random() * count);
  if (lastSender >= 0 && from === lastSender && Math.random() > 0.18) {
    from = (from + 1 + Math.floor(Math.random() * (count - 1))) % count;
  }
  const pool = ORBIT_PLATFORMS.map((_, i) => i).filter((i) => i !== from);
  // Fisher-Yates shuffle
  for (let i = pool.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [pool[i], pool[j]] = [pool[j], pool[i]];
  }
  // Weighted fanout: 35% DM (1 target), 40% small group (2), 18% channel (3), 7% all 4
  const roll = Math.random();
  const fanCount = roll < 0.35 ? 1 : roll < 0.75 ? 2 : roll < 0.93 ? 3 : 4;
  return { from, targets: pool.slice(0, fanCount) };
}

function nextOrganicDelay(): number {
  const roll = Math.random();
  if (roll < 0.22) {
    // Quick conversational burst
    return 0.16 + Math.random() * 0.2;
  }
  if (roll > 0.86) {
    // Brief quiet breather
    return 1.35 + Math.random() * 0.75;
  }
  return 0.38 + Math.random() * 0.88;
}

function easeInOutQuad(t: number): number {
  return t < 0.5 ? 2 * t * t : 1 - (-2 * t + 2) ** 2 / 2;
}

function samplePacketPoint(p: NetworkPacket, progress: number, orbitAngle: number): { x: number; y: number } {
  const u = easeInOutQuad(Math.max(0, Math.min(1, progress)));
  const node = orbitNodePoint(p.leg === "inbound" ? p.from : p.to, orbitAngle);
  if (p.leg === "inbound") {
    return {
      x: node.x + (ORBIT_CX - node.x) * u,
      y: node.y + (ORBIT_CY - node.y) * u,
    };
  }
  return {
    x: ORBIT_CX + (node.x - ORBIT_CX) * u,
    y: ORBIT_CY + (node.y - ORBIT_CY) * u,
  };
}

function buildPacketTrailPath(p: NetworkPacket, orbitAngle: number): string {
  const tailSpan = 0.28;
  const start = Math.max(0, p.t - tailSpan);
  const steps = 6;
  let d = "";
  for (let s = 0; s <= steps; s++) {
    const u = start + ((p.t - start) * s) / steps;
    const pt = samplePacketPoint(p, u, orbitAngle);
    d += `${s === 0 ? "M" : " L"} ${pt.x.toFixed(1)} ${pt.y.toFixed(1)}`;
  }
  return d;
}

const MAX_PACKETS = 14;
const MAX_RIPPLES = 10;

/**
 * 1. Native everywhere — 5 native platform Capers communicating through a reactive
 * Center Caper Server hub (pure hub-and-spoke — zero pentagram chords!).
 */
function NativeCircleSection() {
  const stageRef = useRef<HTMLDivElement>(null);
  const spokeRefs = useRef<(SVGLineElement | null)[]>([]);
  const slotRefs = useRef<(HTMLDivElement | null)[]>([]);
  const trailRefs = useRef<(SVGPathElement | null)[]>([]);
  const dotRefs = useRef<(SVGCircleElement | null)[]>([]);
  const coreRefs = useRef<(SVGCircleElement | null)[]>([]);
  const rippleRefs = useRef<(SVGCircleElement | null)[]>([]);
  const hubRingRef = useRef<SVGCircleElement>(null);
  const serverHandleRef = useRef<SquishyCaperHandle | null>(null);
  const clientHandleRefs = useRef<(SquishyCaperHandle | null)[]>([]);
  const draggingClientRef = useRef(false);
  const sendFromRef = useRef<(nodeIdx: number, strength?: number) => void>(() => {});
  const broadcastAllRef = useRef<(strength?: number) => void>(() => {});

  useEffect(() => {
    if (typeof window === "undefined") return;
    const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
    if (reduced) return;

    let rafId = 0;
    let visible = true;
    let lastTime = performance.now();
    let spawnTimer = 0.18 + Math.random() * 0.35;
    let lastSender = -1;
    let hubPulse = 0;
    let orbitAngle = 0;
    let stageWidth = stageRef.current?.clientWidth || 460;
    let stageHeight = stageRef.current?.clientHeight || 460;

    const updateStageMetrics = () => {
      const el = stageRef.current;
      if (!el) return;
      stageWidth = el.clientWidth || 460;
      stageHeight = el.clientHeight || 460;
    };
    const resizeObserver =
      typeof ResizeObserver !== "undefined" && stageRef.current ? new ResizeObserver(updateStageMetrics) : undefined;
    if (stageRef.current) resizeObserver?.observe(stageRef.current);

    const packets: NetworkPacket[] = [
      { from: 0, to: 0, leg: "inbound", fanout: [1, 3], strength: 0.9, t: 0.28, duration: 0.68 },
      { from: 3, to: 2, leg: "outbound", strength: 0.9, t: 0.45, duration: 0.68 },
      { from: 3, to: 0, leg: "outbound", strength: 0.9, t: 0.52, duration: 0.68 },
      { from: 4, to: 4, leg: "inbound", fanout: [1, 2], strength: 0.9, t: 0.65, duration: 0.68 },
      { from: 1, to: 4, leg: "outbound", strength: 0.9, t: 0.18, duration: 0.68 },
    ];
    const ripples: ArrivalRipple[] = [];

    const pushPacket = (pkt: NetworkPacket) => {
      if (packets.length >= MAX_PACKETS) packets.shift();
      packets.push(pkt);
    };

    const unitDirFromCenter = (nodeIdx: number) => {
      const node = orbitNodePoint(nodeIdx, orbitAngle);
      const dx = node.x - ORBIT_CX;
      const dy = node.y - ORBIT_CY;
      const len = Math.hypot(dx, dy) || 1;
      return { dx: dx / len, dy: dy / len };
    };

    const reactServer = (fromNodeIdx: number, strength = 1) => {
      hubPulse = 1;
      const { dx, dy } = unitDirFromCenter(fromNodeIdx);
      // Inbound packet hits the server from `fromNodeIdx`, pushing it gently away along (-dx, -dy)
      serverHandleRef.current?.nudge(-dx * 0.75, -dy * 0.75, strength);
    };

    const reactClient = (nodeIdx: number, strength = 1) => {
      const { dx, dy } = unitDirFromCenter(nodeIdx);
      // Outbound packet hits the client from center, nudging it outward along (dx, dy)
      clientHandleRefs.current[nodeIdx]?.nudge(dx * 0.8, dy * 0.8, strength);
    };

    sendFromRef.current = (nodeIdx: number, strength = 1.35) => {
      const others = ORBIT_PLATFORMS.map((_, i) => i).filter((i) => i !== nodeIdx);
      pushPacket({
        from: nodeIdx,
        to: nodeIdx,
        leg: "inbound",
        fanout: others,
        strength,
        t: 0,
        duration: 0.54,
      });
    };

    broadcastAllRef.current = (strength = 1.35) => {
      hubPulse = 1;
      for (let i = 0; i < ORBIT_PLATFORMS.length; i++) {
        pushPacket({ from: i, to: i, leg: "outbound", strength, t: 0, duration: 0.58 });
      }
    };

    const render = () => {
      const useOrbitTransform = window.innerWidth > 600 && stageWidth > 0 && stageHeight > 0;
      for (let i = 0; i < ORBIT_PLATFORMS.length; i++) {
        const pt = orbitNodePoint(i, orbitAngle);
        const spoke = spokeRefs.current[i];
        if (spoke) {
          spoke.setAttribute("x2", pt.x.toFixed(2));
          spoke.setAttribute("y2", pt.y.toFixed(2));
        }
        const slot = slotRefs.current[i];
        if (slot) {
          if (useOrbitTransform) {
            const px = (pt.x / 460) * stageWidth;
            const py = (pt.y / 460) * stageHeight;
            if (slot.style.left !== "0px") slot.style.left = "0px";
            if (slot.style.top !== "0px") slot.style.top = "0px";
            slot.style.transform = `translate3d(${px.toFixed(2)}px, ${py.toFixed(2)}px, 0) translate(-50%, -50%)`;
          } else {
            slot.style.left = "";
            slot.style.top = "";
            slot.style.transform = "";
          }
        }
      }

      for (let i = 0; i < MAX_PACKETS; i++) {
        const p = packets[i];
        const trail = trailRefs.current[i];
        const dot = dotRefs.current[i];
        const core = coreRefs.current[i];
        if (!p || !trail || !dot || !core) {
          if (trail) trail.setAttribute("opacity", "0");
          if (dot) dot.setAttribute("opacity", "0");
          if (core) core.setAttribute("opacity", "0");
          continue;
        }
        const pt = samplePacketPoint(p, p.t, orbitAngle);
        const edgeFade = p.t < 0.1 ? p.t / 0.1 : p.t > 0.88 ? (1 - p.t) / 0.12 : 1;
        trail.setAttribute("d", buildPacketTrailPath(p, orbitAngle));
        trail.setAttribute("opacity", (edgeFade * 0.62).toFixed(3));
        dot.setAttribute("cx", pt.x.toFixed(1));
        dot.setAttribute("cy", pt.y.toFixed(1));
        dot.setAttribute("opacity", (edgeFade * 0.96).toFixed(3));
        core.setAttribute("cx", pt.x.toFixed(1));
        core.setAttribute("cy", pt.y.toFixed(1));
        core.setAttribute("opacity", (edgeFade * 0.92).toFixed(3));
      }

      for (let i = 0; i < MAX_RIPPLES; i++) {
        const r = ripples[i];
        const el = rippleRefs.current[i];
        if (!r || !el) {
          if (el) el.setAttribute("opacity", "0");
          continue;
        }
        const node = orbitNodePoint(r.nodeIdx, orbitAngle);
        const eased = 1 - (1 - r.t) ** 2;
        el.setAttribute("cx", node.x.toFixed(1));
        el.setAttribute("cy", node.y.toFixed(1));
        el.setAttribute("r", (18 + eased * 32).toFixed(1));
        el.setAttribute("opacity", ((1 - r.t) * 0.44).toFixed(3));
      }

      if (hubRingRef.current) {
        hubRingRef.current.setAttribute("r", (36 + (1 - hubPulse) * 24).toFixed(1));
        hubRingRef.current.setAttribute("opacity", (hubPulse * 0.56).toFixed(3));
      }
    };

    const tick = (now: number) => {
      rafId = 0;
      if (document.hidden || !visible) return;
      const dt = Math.min(0.05, Math.max(0, (now - lastTime) / 1000));
      lastTime = now;

      if (!draggingClientRef.current) {
        orbitAngle = (orbitAngle + dt * ORBIT_RAD_PER_SEC) % (Math.PI * 2);
      }

      spawnTimer -= dt;
      if (spawnTimer <= 0) {
        const next = pickRandomMessage(lastSender);
        lastSender = next.from;
        pushPacket({
          from: next.from,
          to: next.from,
          leg: "inbound",
          fanout: next.targets,
          strength: 0.78 + Math.random() * 0.3,
          t: 0,
          duration: 0.48 + Math.random() * 0.34,
        });
        spawnTimer = nextOrganicDelay();
      }

      for (let i = packets.length - 1; i >= 0; i--) {
        const p = packets[i];
        p.t += dt / p.duration;
        if (p.t >= 1) {
          packets.splice(i, 1);
          const impact = p.strength ?? 0.9;
          if (p.leg === "inbound") {
            const targets = p.fanout ?? [];
            reactServer(p.from, impact);
            for (const target of targets) {
              pushPacket({
                from: p.from,
                to: target,
                leg: "outbound",
                strength: impact,
                t: 0,
                duration: 0.46 + Math.random() * 0.36,
              });
            }
          } else {
            if (ripples.length >= MAX_RIPPLES) ripples.shift();
            ripples.push({ nodeIdx: p.to, t: 0 });
            reactClient(p.to, impact);
          }
        }
      }

      for (let i = ripples.length - 1; i >= 0; i--) {
        ripples[i].t += dt / 0.68;
        if (ripples[i].t >= 1) ripples.splice(i, 1);
      }

      if (hubPulse > 0) hubPulse = Math.max(0, hubPulse - dt * 2.4);

      render();
      rafId = requestAnimationFrame(tick);
    };

    const start = () => {
      if (document.hidden || !visible || rafId) return;
      lastTime = performance.now();
      rafId = requestAnimationFrame(tick);
    };

    const stop = () => {
      if (rafId) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
    };

    const onVisibility = () => {
      if (document.hidden) stop();
      else start();
    };

    const stage = stageRef.current;
    const observer =
      stage && typeof IntersectionObserver !== "undefined"
        ? new IntersectionObserver(([entry]) => {
            visible = entry?.isIntersecting ?? true;
            if (visible) start();
            else stop();
          })
        : undefined;
    if (stage) observer?.observe(stage);

    render();
    start();
    document.addEventListener("visibilitychange", onVisibility);

    return () => {
      sendFromRef.current = () => {};
      broadcastAllRef.current = () => {};
      resizeObserver?.disconnect();
      observer?.disconnect();
      document.removeEventListener("visibilitychange", onVisibility);
      stop();
    };
  }, []);

  return (
    <div className="orbit-section">
      <div className="orbit-copy">
        <h2 id="native-heading">Native everywhere.</h2>
        <p>Built natively for every device. Tiny memory footprint, instant startup, and easy on your battery.</p>
      </div>

      <div ref={stageRef} className="orbit-stage" aria-label="Caper on Mac, Windows, Linux, iPhone, and Android">
        <svg className="orbit-rings" viewBox="0 0 460 460" shapeRendering="geometricPrecision" aria-hidden="true">
          {/* Outer device frame ring + hub-and-spoke relay spokes (zero crossing pentagram chords!) */}
          <circle cx={ORBIT_CX} cy={ORBIT_CY} r={ORBIT_R} className="orbit-ring-outer" />
          <circle cx={ORBIT_CX} cy={ORBIT_CY} r={92} className="orbit-ring-inner" />
          {ORBIT_NODES_XY.map((node, idx) => (
            <line
              key={idx}
              ref={(el) => {
                spokeRefs.current[idx] = el;
              }}
              x1={ORBIT_CX}
              y1={ORBIT_CY}
              x2={node.x.toFixed(1)}
              y2={node.y.toFixed(1)}
              className="orbit-spoke"
            />
          ))}

          {/* Arrival ripples behind receiving devices */}
          {Array.from({ length: MAX_RIPPLES }, (_, idx) => (
            <circle
              key={`ripple-${idx}`}
              ref={(el) => {
                rippleRefs.current[idx] = el;
              }}
              cx={ORBIT_CX}
              cy={ORBIT_CY}
              r={18}
              opacity={0}
              className="orbit-arrival-ripple"
            />
          ))}

          {/* Live message trails + glowing packets */}
          {Array.from({ length: MAX_PACKETS }, (_, idx) => (
            <g key={`pkt-${idx}`}>
              <path
                ref={(el) => {
                  trailRefs.current[idx] = el;
                }}
                d=""
                opacity={0}
                className="orbit-packet-trail"
              />
              <circle
                ref={(el) => {
                  dotRefs.current[idx] = el;
                }}
                cx={ORBIT_CX}
                cy={ORBIT_CY}
                r={4.2}
                opacity={0}
                className="orbit-packet-dot"
              />
              <circle
                ref={(el) => {
                  coreRefs.current[idx] = el;
                }}
                cx={ORBIT_CX}
                cy={ORBIT_CY}
                r={1.7}
                opacity={0}
                className="orbit-packet-core"
              />
            </g>
          ))}

          {/* Center Caper Server sync pulse */}
          <circle ref={hubRingRef} cx={ORBIT_CX} cy={ORBIT_CY} r={36} opacity={0} className="orbit-hub-ring" />
        </svg>

        <div className="orbit-nodes">
          <div className="orbit-slot slot-server">
            <div className="orbit-card">
              <SquishyCaper
                variant="server"
                size={112}
                handleRef={serverHandleRef}
                showCaption={false}
                trackWindowPointer={false}
                reportClient="web"
                onInteraction={(event) => {
                  if (event.type === "press" || event.type === "poke" || (event.type === "release" && event.flung)) {
                    broadcastAllRef.current(event.flung ? 1.55 : 1.35);
                  }
                }}
                ariaLabel="Caper Server — squish, drag, or click to broadcast to every device"
              />
            </div>
          </div>

          {ORBIT_PLATFORMS.map((platform, idx) => (
            <div
              key={platform.id}
              ref={(el) => {
                slotRefs.current[idx] = el;
              }}
              className={`orbit-slot ${platform.slot}`}
            >
              <div className="orbit-card">
                <SquishyCaper
                  variant={platform.id}
                  size={108}
                  phaseOffset={platform.phase}
                  handleRef={(handle) => {
                    clientHandleRefs.current[idx] = handle;
                  }}
                  showCaption={false}
                  trackWindowPointer={false}
                  reportClient="web"
                  onInteraction={(event) => {
                    if (event.type === "press") {
                      draggingClientRef.current = true;
                      sendFromRef.current(idx, 1.35);
                    } else if (event.type === "release") {
                      draggingClientRef.current = false;
                      if (event.flung) sendFromRef.current(idx, 1.55);
                    } else if (event.type === "poke") {
                      sendFromRef.current(idx, 1.35);
                    }
                  }}
                  ariaLabel={`Caper for ${platform.label} — drag, pull, or press Space to squish`}
                />
                <span className="orbit-card-label">{platform.label}</span>
              </div>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

function highlightQuery(text: string, terms: readonly string[]) {
  const cleanTerms = terms.filter((t) => t.length >= 2);
  if (!cleanTerms.length) return text;
  const stems = cleanTerms.map((t) => normalizeStem(t)).filter((s) => s.length >= 3);
  const parts = text.split(/([A-Za-z0-9'’]+)/);
  return parts.map((part, index) => {
    if (index % 2 === 0) return <Fragment key={index}>{part}</Fragment>;
    const norm = part.toLowerCase().replace(/['’`]/g, "");
    const stem = normalizeStem(part);
    const hit =
      cleanTerms.some((t) => norm.includes(t.toLowerCase().replace(/['’`]/g, ""))) ||
      (stem.length >= 3 && stems.includes(stem));
    return hit ? <mark key={index}>{part}</mark> : <Fragment key={index}>{part}</Fragment>;
  });
}

function itemHasTags(item: DemoSearchItem): string[] {
  const tags: string[] = [];
  if (item.kind === "video") tags.push("video");
  if (item.kind === "image") tags.push("image");
  if (item.kind === "voice") tags.push("voice", "audio");
  if (item.kind === "document") tags.push("file");
  if (item.kind === "emoji") tags.push("emoji", "gif");
  return tags;
}

function toEvaluableDoc(item: DemoSearchItem): EvaluableSearchDoc {
  const fullText =
    `${item.snippet} ${item.indexTerms} ${item.author} ${item.authorHandle} ${item.space} ${item.channel} ${item.badge ?? ""} ${item.fileName ?? ""}`.toLowerCase();
  return {
    author: item.author,
    authorHandle: item.authorHandle,
    isSelf: Boolean(item.isUserAdded),
    space: item.space,
    channel: item.channel,
    hasTags: itemHasTags(item),
    createdAtMs: item.createdAtMs,
    snippet: item.snippet,
    fullText,
    words: extractNormalizedWords(fullText),
  };
}

/** Compact real Caper Strata waveform inside voice-transcript search hits. */
const VoiceHitWave = memo(function VoiceHitWave({ peaks, seedKey }: { peaks: readonly number[]; seedKey: string }) {
  const canvasRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const width = 92;
    const height = 20;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(height * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    drawPreviewWaveform(ctx, width, height, peaks, 1, createStrataSeedFromWaveform(seedKey), false);
  }, [peaks, seedKey]);

  return <canvas ref={canvasRef} className="home-hit-voice-wave" width={92} height={20} aria-hidden="true" />;
});

const DEMO_SESSION_STORAGE_KEY = "caper_demo_search_session_v1";
const DEMO_MAX_CLIENT_MEDIA_BYTES = 1_450_000;
const FALLBACK_VOICE_PEAKS = [
  0.22, 0.46, 0.78, 0.62, 0.88, 0.54, 0.36, 0.72, 0.9, 0.68, 0.44, 0.8, 0.74, 0.48, 0.3, 0.58, 0.42, 0.24,
] as const;

const noopTyping = () => {};
const noopDraftPresence = () => {};
const handleComposerResize = (resize: () => boolean) => {
  resize();
};

function getOrCreateDemoSessionId(): string {
  if (typeof window === "undefined") return "demo-ssr-session";
  try {
    const existing = window.sessionStorage.getItem(DEMO_SESSION_STORAGE_KEY);
    if (existing && /^[a-zA-Z0-9_-]{8,64}$/.test(existing)) return existing;
    const fresh =
      typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
        ? crypto.randomUUID()
        : `demo-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
    window.sessionStorage.setItem(DEMO_SESSION_STORAGE_KEY, fresh);
    return fresh;
  } catch {
    return `demo-${Date.now().toString(36)}`;
  }
}

function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

/** Downscales uploaded photos (including WebP/GIF first frame) client-side to <= 768px JPEG for Gemini Embedding 2. */
async function prepareFileForDemoEmbed(file: File): Promise<{ mediaBase64: string; contentType: string } | null> {
  if (file.type.startsWith("image/")) {
    try {
      const bitmap = await createImageBitmap(file);
      const maxEdge = 768;
      const scale = Math.min(1, maxEdge / Math.max(bitmap.width, bitmap.height));
      const w = Math.max(1, Math.round(bitmap.width * scale));
      const h = Math.max(1, Math.round(bitmap.height * scale));
      const canvas = document.createElement("canvas");
      canvas.width = w;
      canvas.height = h;
      const ctx = canvas.getContext("2d");
      if (ctx) {
        ctx.drawImage(bitmap, 0, 0, w, h);
        bitmap.close();
        const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/jpeg", 0.82));
        if (blob && blob.size <= DEMO_MAX_CLIENT_MEDIA_BYTES) {
          const buf = new Uint8Array(await blob.arrayBuffer());
          return { mediaBase64: bytesToBase64(buf), contentType: "image/jpeg" };
        }
      } else {
        bitmap.close();
      }
    } catch {
      // Fall through to raw bytes if ImageBitmap fails (e.g. unsupported format).
    }
  }
  if (file.size > DEMO_MAX_CLIENT_MEDIA_BYTES) return null;
  const buf = new Uint8Array(await file.arrayBuffer());
  return { mediaBase64: bytesToBase64(buf), contentType: file.type || "application/octet-stream" };
}

/** Strips positive text predicates so server-returned semantic hits still respect structured CaperQL filters. */
function stripPositiveTextPredicates(node: CaperQLNode | null): CaperQLNode | null {
  if (!node) return null;
  if (node.type === "pred") {
    return node.pred.kind === "text" ? null : node;
  }
  if (node.type === "not") {
    return node;
  }
  const kids = node.items
    .map((child) => stripPositiveTextPredicates(child))
    .filter((child): child is CaperQLNode => child !== null);
  if (kids.length === 0) return null;
  if (kids.length === 1) return kids[0];
  return { type: node.type, items: kids };
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/**
 * 2. Search everything — powered by CaperQL (`caperql.ts`):
 * 220+ real items from `/demo`, semantic syntax coloring for users/channels/media/operators,
 * live autocomplete dropdown (works inside `from:(ron OR ...)` too!), `"Did you mean?"` typo fixes,
 * fuzzy stem matching, and a real Caper-style local chat composer.
 */
function LiveSearchShowcase() {
  const [corpus, setCorpus] = useState<readonly DemoSearchItem[]>(INITIAL_DEMO_CORPUS);
  const [query, setQuery] = useState("");
  const [cursorPos, setCursorPos] = useState(0);
  const [typeaheadOpen, setTypeaheadOpen] = useState(false);
  const [typeaheadIdx, setTypeaheadIdx] = useState(0);
  const [sort, setSort] = useState<"relevant" | "newest">("relevant");
  const [showAll, setShowAll] = useState(false);
  const [drafts, setDrafts] = useState<DraftAttachment[]>([]);
  const [playingAudioId, setPlayingAudioId] = useState<string | null>(null);
  const [lastAddedId, setLastAddedId] = useState<string | null>(null);
  const [demoNotice, setDemoNotice] = useState<string | null>(null);
  const [semanticHits, setSemanticHits] = useState<Record<string, { score: number; matchSource: string }>>({});
  const [semanticSearching, setSemanticSearching] = useState(false);
  const [settledSemanticKey, setSettledSemanticKey] = useState("");
  const [hoveredUser, setHoveredUser] = useState<{ user: DemoUserHint; left: number; tokenText: string } | null>(null);
  const hoverCloseTimerRef = useRef<number | null>(null);
  const anchorRef = useRef<HTMLDivElement>(null);
  const sessionIdRef = useRef<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const composerRef = useRef<ComposerHandle>(null);
  const mirrorRef = useRef<HTMLDivElement>(null);
  const resultsBodyRef = useRef<HTMLDivElement>(null);
  const audioPlayerRef = useRef<HTMLAudioElement | null>(null);
  const stagedFilesRef = useRef<Map<string, File>>(new Map());
  const draftsRef = useRef<DraftAttachment[]>(drafts);
  draftsRef.current = drafts;

  const getSessionId = useCallback(() => {
    if (!sessionIdRef.current) sessionIdRef.current = getOrCreateDemoSessionId();
    return sessionIdRef.current;
  }, []);

  useEffect(
    () => () => {
      if (audioPlayerRef.current) {
        audioPlayerRef.current.pause();
        audioPlayerRef.current = null;
      }
    },
    [],
  );

  const indexItemOnDemoServer = useCallback(
    (item: DemoSearchItem, text: string, file?: File) => {
      void (async () => {
        try {
          let mediaPayload: { mediaBase64: string; contentType: string } | null = null;
          if (file) {
            mediaPayload = await prepareFileForDemoEmbed(file);
            if (!mediaPayload && file.size > DEMO_MAX_CLIENT_MEDIA_BYTES) {
              setDemoNotice("Files over 1.5 MB are searched by filename/caption only in the homepage demo.");
            }
          }
          const res = await fetch("/api/demo/search/index", {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({
              sessionId: getSessionId(),
              id: item.id,
              kind: item.kind,
              text,
              fileName: file?.name ?? item.fileName,
              contentType: mediaPayload?.contentType,
              mediaBase64: mediaPayload?.mediaBase64,
            }),
          });
          if (res.ok) {
            const payload = (await res.json().catch(() => null)) as {
              indexed?: boolean;
              hasVector?: boolean;
              transcript?: string | null;
            } | null;
            const transcript = payload?.transcript?.trim();
            const isIndexed = payload?.hasVector !== false && payload?.indexed !== false;
            setCorpus((prev) =>
              prev.map((it) =>
                it.id === item.id
                  ? {
                      ...it,
                      indexState: isIndexed ? "indexed" : "local",
                      ...(transcript
                        ? {
                            badge: "Voice transcript",
                            snippet: `“${transcript}”`,
                            indexTerms: `${it.indexTerms} ${transcript.toLowerCase()}`,
                          }
                        : {}),
                    }
                  : it,
              ),
            );
          } else {
            const payload = (await res.json().catch(() => null)) as { error?: string } | null;
            if (res.status === 429) {
              setDemoNotice(payload?.error ?? "Demo upload limit reached (12/hour).");
            } else if (res.status === 413) {
              setDemoNotice("That file was too large for the homepage demo — try a smaller file.");
            } else if (file && (res.status === 404 || res.status === 503)) {
              setDemoNotice("Live visual & voice transcription needs the Caper API server — showing local search.");
            } else if (payload?.error) {
              setDemoNotice(payload.error);
            }
            setCorpus((prev) => prev.map((it) => (it.id === item.id ? { ...it, indexState: "local" } : it)));
          }
        } catch {
          setCorpus((prev) => prev.map((it) => (it.id === item.id ? { ...it, indexState: "local" } : it)));
        }
      })();
    },
    [getSessionId],
  );

  const togglePlayRecordedAudio = (hit: DemoSearchItem) => {
    if (!hit.audioUrl) return;
    if (playingAudioId === hit.id && audioPlayerRef.current) {
      audioPlayerRef.current.pause();
      audioPlayerRef.current = null;
      setPlayingAudioId(null);
      return;
    }
    if (audioPlayerRef.current) {
      audioPlayerRef.current.pause();
      audioPlayerRef.current = null;
    }
    const audio = new Audio(hit.audioUrl);
    audioPlayerRef.current = audio;
    setPlayingAudioId(hit.id);
    audio.onended = () => {
      audioPlayerRef.current = null;
      setPlayingAudioId(null);
    };
    void audio.play().catch(() => {
      audioPlayerRef.current = null;
      setPlayingAudioId(null);
    });
  };

  const hasUserItems = useMemo(() => corpus.some((item) => item.isUserAdded), [corpus]);
  const serverIndexedCount = useMemo(() => corpus.filter((item) => item.indexState === "indexed").length, [corpus]);
  const parsed = useMemo(() => parseCaperQL(query), [query]);
  const nonTextAst = useMemo(() => stripPositiveTextPredicates(parsed.ast), [parsed.ast]);
  const semanticQueryText = useMemo(() => parsed.highlightTerms.join(" ").trim(), [parsed.highlightTerms]);
  const highlightSpans = useMemo(() => tokenizeCaperQLForHighlight(query), [query]);
  const typeahead = useMemo(
    () => (typeaheadOpen ? getDemoTypeahead(query, cursorPos, hasUserItems) : null),
    [typeaheadOpen, query, cursorPos, hasUserItems],
  );
  const activeTypeaheadIdx = typeahead ? Math.min(typeaheadIdx, typeahead.items.length - 1) : 0;

  const currentSemanticKey =
    serverIndexedCount > 0 && semanticQueryText ? `${serverIndexedCount}:${semanticQueryText}` : "";
  const isSemanticPending =
    currentSemanticKey !== "" && (semanticSearching || settledSemanticKey !== currentSemanticKey);

  // Live real multimodal vector query against `/api/demo/search/query` whenever the user has indexed uploads
  useEffect(() => {
    if (!currentSemanticKey) {
      setSemanticHits({});
      setSemanticSearching(false);
      setSettledSemanticKey("");
      return;
    }
    const controller = new AbortController();
    setSemanticSearching(true);
    const timer = window.setTimeout(async () => {
      try {
        const res = await fetch("/api/demo/search/query", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ sessionId: getSessionId(), query: semanticQueryText }),
          signal: controller.signal,
        });
        if (!res.ok) {
          if (res.status === 429) {
            const payload = (await res.json().catch(() => null)) as { error?: string } | null;
            if (payload?.error) setDemoNotice(payload.error);
          }
          setSemanticHits({});
          setSettledSemanticKey(currentSemanticKey);
          setSemanticSearching(false);
          return;
        }
        const data = (await res.json()) as { hits?: Array<{ id: string; score: number; matchSource: string }> };
        const nextMap: Record<string, { score: number; matchSource: string }> = {};
        for (const hit of data.hits ?? []) {
          nextMap[hit.id] = { score: hit.score, matchSource: hit.matchSource };
        }
        setSemanticHits(nextMap);
        setSettledSemanticKey(currentSemanticKey);
      } catch (err) {
        if (err instanceof DOMException && err.name === "AbortError") return;
        setSemanticHits({});
        setSettledSemanticKey(currentSemanticKey);
      } finally {
        if (!controller.signal.aborted) setSemanticSearching(false);
      }
    }, 260);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [currentSemanticKey, semanticQueryText, getSessionId]);

  const indexedCorpus = useMemo(() => corpus.map((item) => ({ item, doc: toEvaluableDoc(item) })), [corpus]);

  const activeHas: HasFilter = useMemo(() => {
    const first = parsed.positiveHas[0];
    if (first === "video" || first === "image" || first === "voice" || first === "emoji") return first;
    if (first === "file") return "document";
    return "all";
  }, [parsed.positiveHas]);

  const acceptTypeahead = (item: TypeaheadItem) => {
    if (!typeahead) return;
    const next = query.slice(0, typeahead.replaceStart) + item.insertText + query.slice(typeahead.replaceEnd);
    const nextCursor = typeahead.replaceStart + item.insertText.length;
    setQuery(next);
    setCursorPos(nextCursor);
    setTypeaheadIdx(0);
    setShowAll(false);
    requestAnimationFrame(() => {
      inputRef.current?.focus();
      inputRef.current?.setSelectionRange(nextCursor, nextCursor);
    });
  };

  const handleInputKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (!typeahead || typeahead.items.length === 0) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setTypeaheadIdx((i) => (i + 1) % typeahead.items.length);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setTypeaheadIdx((i) => (i - 1 + typeahead.items.length) % typeahead.items.length);
    } else if (event.key === "Tab" || event.key === "Enter") {
      event.preventDefault();
      const picked = typeahead.items[activeTypeaheadIdx];
      if (picked) acceptTypeahead(picked);
    } else if (event.key === "Escape") {
      event.preventDefault();
      setTypeaheadOpen(false);
    }
  };

  const toggleHasButton = (filter: (typeof HAS_FILTERS)[number]) => {
    setShowAll(false);
    const cleaned = query
      .replace(/\bhas:(?:video|image|voice|file|pdf|doc|emoji)\b/gi, "")
      .replace(/\s+/g, " ")
      .trim();
    const next =
      filter.id === "all" || activeHas === filter.id || !filter.value
        ? cleaned
        : cleaned
          ? `has:${filter.value} ${cleaned}`
          : `has:${filter.value} `;
    setQuery(next);
    setCursorPos(next.length);
    inputRef.current?.focus();
  };

  const allMatches = useMemo(() => {
    const matched = indexedCorpus
      .map(({ item, doc }) => {
        const res = evaluateCaperQL(parsed.ast, doc);
        const sem = semanticHits[item.id];
        if (res.matched) {
          return {
            item:
              sem && sem.matchSource === "semantic" && item.kind === "image"
                ? { ...item, badge: "Visual match" }
                : item,
            score: res.score + (sem ? sem.score * 4 : 0),
          };
        }
        if (sem && evaluateCaperQL(nonTextAst, doc).matched) {
          return {
            item: {
              ...item,
              badge: item.kind === "image" ? "Visual match" : "Semantic match",
            },
            score: 3 + sem.score * 4,
          };
        }
        return null;
      })
      .filter((entry): entry is { item: DemoSearchItem; score: number } => entry !== null);

    matched.sort((a, b) =>
      sort === "newest"
        ? b.item.createdAtMs - a.item.createdAtMs
        : b.score - a.score || b.item.createdAtMs - a.item.createdAtMs,
    );
    return matched.map((entry) => entry.item);
  }, [indexedCorpus, parsed.ast, nonTextAst, semanticHits, sort]);

  const visibleLimit = showAll ? allMatches.length : 12;
  const results = allMatches.slice(0, visibleLimit);

  const revealAddedItems = useCallback(
    (addedItems: DemoSearchItem[]) => {
      if (addedItems.length === 0) return;
      const primary = addedItems[0];
      setDemoNotice(null);
      setCorpus((prev) => [...addedItems, ...prev]);
      setShowAll(false);
      setLastAddedId(primary.id);

      const addedDoc = toEvaluableDoc(primary);
      const currentMatchesNew = query.trim().length > 0 && evaluateCaperQL(parsed.ast, addedDoc).matched;
      if (currentMatchesNew) {
        setSort("newest");
      } else {
        const nextQ = "from:me";
        setQuery(nextQ);
        setCursorPos(nextQ.length);
        setSort("newest");
      }

      requestAnimationFrame(() => {
        if (resultsBodyRef.current) resultsBodyRef.current.scrollTop = 0;
      });
    },
    [parsed.ast, query],
  );

  const handleAddFiles = useCallback((files: File[]) => {
    setDemoNotice(null);
    const nextDrafts: DraftAttachment[] = [];
    for (let i = 0; i < files.length; i++) {
      const file = files[i];
      const key = `demo-draft-${Date.now()}-${i}-${Math.random().toString(36).slice(2, 6)}`;
      stagedFilesRef.current.set(key, file);
      const isImage = file.type.startsWith("image/");
      const isVideo = file.type.startsWith("video/");
      nextDrafts.push({
        key,
        name: file.name,
        sourceSize: file.size,
        progress: 1,
        staged: true,
        localUrl: isImage || isVideo ? URL.createObjectURL(file) : undefined,
        localKind: isImage ? "image" : isVideo ? "video" : undefined,
      });
    }
    setDrafts((prev) => [...prev, ...nextDrafts].slice(0, 4));
  }, []);

  const handleRemoveDraft = useCallback((key: string) => {
    stagedFilesRef.current.delete(key);
    setDrafts((prev) => {
      const target = prev.find((d) => d.key === key);
      if (target?.localUrl) URL.revokeObjectURL(target.localUrl);
      return prev.filter((d) => d.key !== key);
    });
  }, []);

  const handleSendVoice = useCallback(
    (recording: VoiceRecording) => {
      const decoded = decodeWaveform(recording.waveform);
      const peaks = decoded?.length ? resampleWaveform(decoded, 24) : [...FALLBACK_VOICE_PEAKS];
      const audioUrl = URL.createObjectURL(recording.blob);
      const file = new File([recording.blob], voiceFilename(recording.contentType), { type: recording.contentType });
      const id = `user-${Date.now()}`;
      const added: DemoSearchItem = {
        id,
        author: "You",
        authorHandle: "you",
        space: "Parks & Rec",
        channel: "#jjs-diner",
        time: "Just now",
        createdAtMs: Date.now(),
        badge: "Voice note",
        kind: "voice",
        snippet: "Recorded voice note",
        indexTerms: "voice note audio recording",
        voiceDuration: formatVoiceDuration(recording.durationMs),
        voicePeaks: peaks,
        audioUrl,
        isUserAdded: true,
        indexState: "indexing",
      };
      revealAddedItems([added]);
      indexItemOnDemoServer(added, "", file);
    },
    [indexItemOnDemoServer, revealAddedItems],
  );

  const handleComposerSend = useCallback(
    (rawText: string) => {
      const text = rawText.trim();
      const currentDrafts = draftsRef.current;
      if (!text && currentDrafts.length === 0) return undefined;

      setDrafts([]);
      composerRef.current?.restore("");

      const now = Date.now();
      if (currentDrafts.length > 0) {
        const created: DemoSearchItem[] = [];
        const toIndex: Array<{ item: DemoSearchItem; text: string; file?: File }> = [];
        currentDrafts.forEach((draftItem, idx) => {
          const file = stagedFilesRef.current.get(draftItem.key);
          stagedFilesRef.current.delete(draftItem.key);
          const id = `user-${now}-${idx}`;
          const caption = idx === 0 ? text : "";
          const mime = file?.type ?? "";

          let added: DemoSearchItem;
          if (mime.startsWith("image/") || draftItem.localKind === "image") {
            added = {
              id,
              author: "You",
              authorHandle: "you",
              space: "Seinfeld",
              channel: "#monks-cafe",
              time: "Just now",
              createdAtMs: now - idx,
              badge: "Photo match",
              kind: "image",
              snippet: caption || `Shared ${draftItem.name}`,
              indexTerms: `${caption.toLowerCase()} ${draftItem.name.toLowerCase()} photo image picture`,
              thumb: draftItem.localUrl ?? "/images/demo-search/waffles-diner.webp",
              isUserAdded: true,
              indexState: "indexing",
            };
          } else if (mime.startsWith("audio/")) {
            const audioUrl = file ? URL.createObjectURL(file) : undefined;
            added = {
              id,
              author: "You",
              authorHandle: "you",
              space: "Parks & Rec",
              channel: "#jjs-diner",
              time: "Just now",
              createdAtMs: now - idx,
              badge: "Voice note",
              kind: "voice",
              snippet: caption || `Shared ${draftItem.name}`,
              indexTerms: `${caption.toLowerCase()} ${draftItem.name.toLowerCase()} voice note audio`,
              voiceDuration: "0:05",
              voicePeaks: [...FALLBACK_VOICE_PEAKS],
              audioUrl,
              isUserAdded: true,
              indexState: "indexing",
            };
          } else if (mime.startsWith("video/") || draftItem.localKind === "video") {
            added = {
              id,
              author: "You",
              authorHandle: "you",
              space: "Breaking Bad",
              channel: "#superlab",
              time: "Just now",
              createdAtMs: now - idx,
              badge: "Video match",
              kind: "video",
              snippet: caption || `Shared ${draftItem.name}`,
              indexTerms: `${caption.toLowerCase()} ${draftItem.name.toLowerCase()} video clip`,
              fileName: draftItem.name,
              fileSize: formatBytes(draftItem.sourceSize),
              isUserAdded: true,
              indexState: "indexing",
            };
          } else {
            added = {
              id,
              author: "You",
              authorHandle: "you",
              space: "Pied Piper",
              channel: "#war-room",
              time: "Just now",
              createdAtMs: now - idx,
              badge: "Document match",
              kind: "document",
              snippet: caption || `Attached ${draftItem.name}`,
              indexTerms: `${caption.toLowerCase()} ${draftItem.name.toLowerCase()} pdf file document notes`,
              fileName: draftItem.name,
              fileSize: formatBytes(draftItem.sourceSize),
              isUserAdded: true,
              indexState: "indexing",
            };
          }
          created.push(added);
          toIndex.push({ item: added, text: caption, file });
        });

        revealAddedItems(created);
        for (const entry of toIndex) {
          indexItemOnDemoServer(entry.item, entry.text, entry.file);
        }
        return undefined;
      }

      const id = `user-${now}`;
      const added: DemoSearchItem = {
        id,
        author: "You",
        authorHandle: "you",
        space: "Seinfeld",
        channel: "#monks-cafe",
        time: "Just now",
        createdAtMs: now,
        kind: "message",
        snippet: text,
        indexTerms: text.toLowerCase(),
        isUserAdded: true,
        indexState: "indexing",
      };
      revealAddedItems([added]);
      indexItemOnDemoServer(added, text);
      return undefined;
    },
    [indexItemOnDemoServer, revealAddedItems],
  );

  const composerAttachments = useMemo<ComposerAttachments>(
    () => ({
      enabled: true,
      drafts,
      onAdd: handleAddFiles,
      onRemove: handleRemoveDraft,
      onRetry: () => {},
      voice: {
        onRecorded: handleSendVoice,
        onSendVoice: handleSendVoice,
      },
    }),
    [drafts, handleAddFiles, handleRemoveDraft, handleSendVoice],
  );

  const clearHoverCloseTimer = useCallback(() => {
    if (hoverCloseTimerRef.current !== null) {
      window.clearTimeout(hoverCloseTimerRef.current);
      hoverCloseTimerRef.current = null;
    }
  }, []);

  const scheduleHoverClose = useCallback(() => {
    clearHoverCloseTimer();
    hoverCloseTimerRef.current = window.setTimeout(() => {
      setHoveredUser(null);
    }, 180);
  }, [clearHoverCloseTimer]);

  const handleSearchInputMouseMove = useCallback(
    (event: MouseEvent<HTMLInputElement>) => {
      const mirror = mirrorRef.current;
      const anchor = anchorRef.current;
      if (!mirror || !anchor) return;
      const userEls = mirror.querySelectorAll<HTMLElement>("[data-user]");
      for (const el of userEls) {
        const rect = el.getBoundingClientRect();
        if (
          event.clientX >= rect.left - 2 &&
          event.clientX <= rect.right + 2 &&
          event.clientY >= rect.top - 4 &&
          event.clientY <= rect.bottom + 4
        ) {
          const tokenText = el.dataset.user ?? "";
          const resolved = resolveDemoUser(tokenText);
          if (resolved) {
            clearHoverCloseTimer();
            const anchorRect = anchor.getBoundingClientRect();
            const maxLeft = Math.max(0, anchorRect.width - 276);
            const left = Math.max(0, Math.min(maxLeft, rect.left - anchorRect.left));
            setHoveredUser((prev) =>
              prev && prev.user.username === resolved.username && Math.abs(prev.left - left) < 4
                ? prev
                : { user: resolved, left, tokenText },
            );
            return;
          }
        }
      }
      if (hoveredUser) scheduleHoverClose();
    },
    [clearHoverCloseTimer, hoveredUser, scheduleHoverClose],
  );

  const hoveredUserMessageCount = useMemo(() => {
    if (!hoveredUser) return 0;
    const target = hoveredUser.user.username.toLowerCase();
    return corpus.filter((item) =>
      target === "me" ? Boolean(item.isUserAdded) : item.authorHandle.toLowerCase() === target,
    ).length;
  }, [corpus, hoveredUser]);

  const clearUserUploads = () => {
    setCorpus((prev) => prev.filter((item) => !item.isUserAdded));
    setSemanticHits({});
    setDemoNotice(null);
    setLastAddedId(null);
    void fetch("/api/demo/search/session", {
      method: "DELETE",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ sessionId: getSessionId() }),
    }).catch(() => {});
  };

  return (
    <div className="search-section">
      <div className="section-head">
        <h2>Search everything.</h2>
        <p>
          Photos, videos, GIFs, voice notes, files, and text with{" "}
          <a href="/docs/search" className="section-inline-link">
            CaperQL
          </a>
          .
        </p>
      </div>

      <div className="home-search-dialog">
        <div className="home-search-header">
          <div ref={anchorRef} className="home-search-anchor">
            <div className="home-search-input-wrap">
              {isSemanticPending ? (
                <Loader2 size={16} className="home-search-spinner" aria-hidden="true" />
              ) : (
                <Search size={16} aria-hidden="true" />
              )}
              <div className="home-search-input-stack">
                <div ref={mirrorRef} className="home-search-input-mirror" aria-hidden="true">
                  {highlightSpans.map((span, idx) => (
                    <span
                      key={idx}
                      data-user={span.kind === "user" ? span.text : undefined}
                      className={`cql-${span.kind}${
                        span.kind === "user" && hoveredUser?.tokenText === span.text ? " is-hovered" : ""
                      }`}
                    >
                      {span.text}
                    </span>
                  ))}
                </div>
                <input
                  ref={inputRef}
                  type="text"
                  autoComplete="off"
                  spellCheck={false}
                  value={query}
                  data-hover-user={hoveredUser ? "true" : undefined}
                  onMouseMove={handleSearchInputMouseMove}
                  onMouseLeave={scheduleHoverClose}
                  onFocus={(event) => {
                    setCursorPos(event.currentTarget.selectionStart ?? event.currentTarget.value.length);
                    setTypeaheadOpen(true);
                  }}
                  onBlur={() => {
                    window.setTimeout(() => setTypeaheadOpen(false), 120);
                  }}
                  onChange={(event) => {
                    const nextVal = event.target.value;
                    setQuery(nextVal);
                    setCursorPos(event.target.selectionStart ?? nextVal.length);
                    setTypeaheadOpen(true);
                    setTypeaheadIdx(0);
                    setShowAll(false);
                    setHoveredUser(null);
                  }}
                  onClick={(event) => {
                    setCursorPos(event.currentTarget.selectionStart ?? event.currentTarget.value.length);
                    setTypeaheadOpen(true);
                  }}
                  onKeyUp={(event) => {
                    if (
                      event.key === "ArrowLeft" ||
                      event.key === "ArrowRight" ||
                      event.key === "Home" ||
                      event.key === "End"
                    ) {
                      setCursorPos(event.currentTarget.selectionStart ?? event.currentTarget.value.length);
                    }
                  }}
                  onKeyDown={handleInputKeyDown}
                  onScroll={(event) => {
                    if (mirrorRef.current) mirrorRef.current.scrollLeft = event.currentTarget.scrollLeft;
                  }}
                  placeholder="Search messages, photos, videos, voice notes, and files…"
                  aria-label="Try Caper search"
                />
              </div>
              {query && (
                <button
                  type="button"
                  className="home-search-clear"
                  aria-label="Clear search"
                  onClick={() => {
                    setQuery("");
                    setCursorPos(0);
                    setShowAll(false);
                    setHoveredUser(null);
                    inputRef.current?.focus();
                  }}
                >
                  <X size={15} aria-hidden="true" />
                </button>
              )}
            </div>

            {hoveredUser && !(typeahead && typeahead.items.length > 0) && (
              <div
                className="home-user-card"
                style={{ left: `${hoveredUser.left}px` }}
                role="dialog"
                aria-label={`${hoveredUser.user.displayName} profile`}
                onMouseEnter={clearHoverCloseTimer}
                onMouseLeave={scheduleHoverClose}
              >
                <div className="home-user-card-head">
                  <div className="home-user-card-avatar">
                    {avatarUrl(hoveredUser.user.avatarId) ? (
                      <img src={avatarUrl(hoveredUser.user.avatarId)} alt="" />
                    ) : (
                      <span>{hoveredUser.user.displayName.slice(0, 1).toUpperCase()}</span>
                    )}
                    {hoveredUser.user.online && <span className="home-user-card-online" aria-hidden="true" />}
                  </div>
                  <div className="home-user-card-meta">
                    <strong>{hoveredUser.user.displayName}</strong>
                    <span>@{hoveredUser.user.username}</span>
                  </div>
                </div>
                <div className="home-user-card-sub">
                  <span>
                    {hoveredUser.user.space}
                    {hoveredUser.user.channel ? ` · ${hoveredUser.user.channel}` : ""}
                  </span>
                  <span>
                    {hoveredUserMessageCount} {hoveredUserMessageCount === 1 ? "message" : "messages"}
                  </span>
                </div>
                <div className="home-user-card-actions">
                  <a href="/demo" className="home-user-card-primary">
                    View profile
                  </a>
                  <button
                    type="button"
                    className="home-user-card-secondary"
                    onClick={() => {
                      const next = `from:${hoveredUser.user.username}`;
                      setQuery(next);
                      setCursorPos(next.length);
                      setShowAll(false);
                      setHoveredUser(null);
                      inputRef.current?.focus();
                    }}
                  >
                    Filter messages
                  </button>
                </div>
              </div>
            )}

            {typeahead && typeahead.items.length > 0 && (
              <div className="home-search-typeahead" role="listbox" aria-label={typeahead.heading}>
                <div className="home-search-typeahead-head">{typeahead.heading}</div>
                {typeahead.items.map((item, idx) => (
                  <button
                    key={item.key}
                    type="button"
                    role="option"
                    aria-selected={idx === activeTypeaheadIdx}
                    className="home-search-typeahead-item"
                    onMouseMove={() => idx !== activeTypeaheadIdx && setTypeaheadIdx(idx)}
                    onMouseDown={(event) => {
                      event.preventDefault();
                      acceptTypeahead(item);
                    }}
                  >
                    <span className="home-search-typeahead-label">{item.label}</span>
                    <span className="home-search-typeahead-detail">{item.detail}</span>
                  </button>
                ))}
              </div>
            )}
          </div>
        </div>

        {parsed.didYouMean && (
          <div className="home-did-you-mean" role="status">
            <span>Did you mean</span>
            <button
              type="button"
              className="home-did-you-mean-btn"
              onClick={() => {
                const fixed = parsed.didYouMean!.query;
                setQuery(fixed);
                setCursorPos(fixed.length);
                setShowAll(false);
                inputRef.current?.focus();
              }}
            >
              {parsed.didYouMean.corrections.length === 1
                ? parsed.didYouMean.corrections[0].to
                : parsed.didYouMean.query}
            </button>
            <span>?</span>
          </div>
        )}

        <div className="home-search-controls">
          <div className="home-search-has-row" role="group" aria-label="Filter by media type">
            {HAS_FILTERS.map((f) => (
              <button
                key={f.id}
                type="button"
                className="home-search-has-pill"
                aria-pressed={activeHas === f.id}
                onClick={() => toggleHasButton(f)}
              >
                {f.label}
              </button>
            ))}
          </div>

          <div className="home-search-controls-right">
            <span className="home-search-count">
              {isSemanticPending && allMatches.length === 0
                ? "Searching…"
                : `${allMatches.length} ${allMatches.length === 1 ? "match" : "matches"}`}
            </span>
            <div className="home-search-segmented" role="group" aria-label="Sort results">
              <button type="button" aria-pressed={sort === "relevant"} onClick={() => setSort("relevant")}>
                Relevant
              </button>
              <button type="button" aria-pressed={sort === "newest"} onClick={() => setSort("newest")}>
                Newest
              </button>
            </div>
          </div>
        </div>

        <div className="home-search-try" aria-label="Quick examples">
          <span>Examples:</span>
          {QUICK_QUERIES.map((chip) => {
            const active = query.trim().toLowerCase() === chip.toLowerCase();
            return (
              <button
                key={chip}
                type="button"
                className={active ? "is-active" : undefined}
                onClick={() => {
                  const next = active ? "" : chip;
                  setShowAll(false);
                  setQuery(next);
                  setCursorPos(next.length);
                  inputRef.current?.focus();
                }}
              >
                {chip}
              </button>
            );
          })}
        </div>

        <div ref={resultsBodyRef} className="home-search-body">
          {results.length === 0 && isSemanticPending ? (
            <div className="home-search-empty home-search-empty--loading" role="status">
              <Loader2 size={18} className="home-search-spinner" aria-hidden="true" />
              <span>Searching…</span>
            </div>
          ) : results.length === 0 ? (
            <div className="home-search-empty">
              <strong>No matches</strong>
              <span>Try “from:(ron OR leslie)”, “staying alive”, or post a message below.</span>
            </div>
          ) : (
            <>
              <ul className="home-search-results" aria-live="polite">
                {results.map((hit) => (
                  <li
                    key={hit.id}
                    className={`home-search-hit${hit.id === lastAddedId ? " home-search-hit--added" : ""}`}
                  >
                    <div className="home-hit-meta">
                      <span className="home-hit-where">
                        <span className="home-hit-author">{hit.author}</span>
                        <span>in</span>
                        <span className="home-hit-channel">
                          {hit.space} / {hit.channel}
                        </span>
                        {hit.badge && <span className="home-hit-badge">{hit.badge}</span>}
                        {hit.indexState === "indexing" && <span className="home-hit-status">Indexing…</span>}
                      </span>
                      <span className="home-hit-meta-right">
                        <time>{hit.time}</time>
                        <ArrowRight className="home-hit-open" size={14} aria-hidden="true" />
                      </span>
                    </div>

                    {hit.snippet && (
                      <p className="home-hit-snippet">{highlightQuery(hit.snippet, parsed.highlightTerms)}</p>
                    )}

                    {(hit.thumb || hit.kind === "voice" || hit.fileName) && (
                      <div className="home-hit-media">
                        {hit.thumb && (
                          <div
                            className={`home-hit-thumb${hit.kind === "emoji" ? " home-hit-thumb--emoji" : ""}`}
                            data-matched="true"
                          >
                            <img src={hit.thumb} alt="" loading="lazy" />
                            {hit.timestamp && (
                              <span className="home-hit-ts">
                                <Film size={10} aria-hidden="true" />
                                {hit.timestamp}
                              </span>
                            )}
                          </div>
                        )}

                        {hit.kind === "voice" && hit.voicePeaks && (
                          <span className="home-hit-file home-hit-file--voice" data-matched="true">
                            {hit.audioUrl ? (
                              <button
                                type="button"
                                className="home-hit-voice-play"
                                aria-label={playingAudioId === hit.id ? "Pause voice note" : "Play voice note"}
                                onClick={() => togglePlayRecordedAudio(hit)}
                              >
                                {playingAudioId === hit.id ? (
                                  <Pause size={12} aria-hidden="true" />
                                ) : (
                                  <Play size={12} aria-hidden="true" />
                                )}
                              </button>
                            ) : (
                              <Mic size={13} aria-hidden="true" />
                            )}
                            <span>Voice message</span>
                            <VoiceHitWave peaks={hit.voicePeaks} seedKey={hit.id} />
                            <span className="home-hit-dur">{hit.voiceDuration}</span>
                          </span>
                        )}

                        {hit.fileName && (
                          <span className="home-hit-file" data-matched="true">
                            <FileText size={13} aria-hidden="true" />
                            <span>{hit.fileName}</span>
                            {hit.fileSize && <span className="home-hit-size">{hit.fileSize}</span>}
                          </span>
                        )}
                      </div>
                    )}
                  </li>
                ))}
              </ul>

              {allMatches.length > 12 && (
                <div className="home-search-more">
                  <button type="button" onClick={() => setShowAll((v) => !v)}>
                    {showAll ? "Show fewer" : `Show all ${allMatches.length} matches`}
                  </button>
                </div>
              )}
            </>
          )}
        </div>

        {/* Caper's actual app <Composer> inside `.chat-composer` (same MentionTextarea, + menu, emoji picker, and StrataWave voice recorder) */}
        <div className="home-search-composer">
          <div className="chat-composer">
            <Composer
              ref={composerRef}
              channelName="monks-cafe"
              direct={false}
              disabled={false}
              identityReady={true}
              sending={false}
              sendRejected={false}
              onSend={handleComposerSend}
              onTyping={noopTyping}
              onResize={handleComposerResize}
              onDraftPresence={noopDraftPresence}
              attachments={composerAttachments}
            />
          </div>
          <div className="home-composer-footer">
            <p className="home-composer-privacy">{demoNotice ?? "Only visible to you. Auto-deleted after 1 hour."}</p>
            {hasUserItems && (
              <button type="button" className="home-composer-clear-uploads" onClick={clearUserUploads}>
                Clear uploads
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
