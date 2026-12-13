// Commit the same Lucide vectors used by the web client. No JS or SVG network
// dependency is needed at native runtime. Run after changing web icon versions.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import * as lucide from "lucide-react";
import { Gif, Reply, Strikethrough, Thread } from "../shared/message-icons.ts";

const icons = { ...lucide, Gif, Reply, Strikethrough, Thread };
const names = {
  archive: "Archive",
  "archive-restore": "ArchiveRestore",
  "arrow-down": "ArrowDown",
  "arrow-left": "ArrowLeft",
  "arrow-right": "ArrowRight",
  "audio-lines": "AudioLines",
  ban: "Ban",
  bell: "Bell",
  "bell-minus": "BellMinus",
  "bell-off": "BellOff",
  "bell-ring": "BellRing",
  bluetooth: "Bluetooth",
  bold: "Bold",
  brush: "Brush",
  camera: "Camera",
  check: "Check",
  "chevron-down": "ChevronDown",
  "chevron-left": "ChevronLeft",
  "chevron-right": "ChevronRight",
  "chevron-up": "ChevronUp",
  "chevrons-down-up": "ChevronsDownUp",
  "chevrons-up-down": "ChevronsUpDown",
  code: "Code",
  copy: "Copy",
  "corner-up-right": "CornerUpRight",
  crop: "Crop",
  download: "Download",
  ellipsis: "Ellipsis",
  eraser: "Eraser",
  "external-link": "ExternalLink",
  "file-text": "FileText",
  "file-up": "FileUp",
  "file-warning": "FileWarning",
  flag: "Flag",
  forward: "Forward",
  gif: "Gif",
  hash: "Hash",
  "headphone-off": "HeadphoneOff",
  headphones: "Headphones",
  headset: "Headset",
  history: "History",
  images: "Images",
  inbox: "Inbox",
  italic: "Italic",
  lightbulb: "Lightbulb",
  link: "Link",
  // Private channels use the keyhole lock on every client; the file keeps its name.
  lock: "LockKeyhole",
  "log-out": "LogOut",
  menu: "Menu",
  "message-circle": "MessageCircle",
  mic: "Mic",
  "mic-off": "MicOff",
  monitor: "Monitor",
  paperclip: "Paperclip",
  pause: "Pause",
  "paw-print": "PawPrint",
  pencil: "Pencil",
  "phone-off": "PhoneOff",
  pin: "Pin",
  "pin-off": "PinOff",
  plane: "Plane",
  play: "Play",
  plus: "Plus",
  "redo-2": "Redo2",
  reply: "Reply",
  "rotate-ccw": "RotateCcw",
  "screen-share": "ScreenShare",
  "screen-share-off": "ScreenShareOff",
  search: "Search",
  send: "Send",
  settings: "Settings",
  smartphone: "Smartphone",
  smile: "Smile",
  "smile-plus": "SmilePlus",
  speech: "Speech",
  "square-code": "SquareCode",
  strikethrough: "Strikethrough",
  "text-quote": "TextQuote",
  thread: "Thread",
  "trash-2": "Trash2",
  trophy: "Trophy",
  type: "Type",
  underline: "Underline",
  "undo-2": "Undo2",
  users: "Users",
  utensils: "Utensils",
  "volume-2": "Volume2",
  "volume-x": "VolumeX",
  x: "X",
};
const output = resolve("apps/native/desktop/resources/icons");
const apple = resolve("apps/native/apple/Resources/CaperIcons.xcassets");
const info = { author: "xcode", version: 1 };
const json = (value) => `${JSON.stringify(value, null, 2)}\n`;
const files = [[`${apple}/Contents.json`, json({ info })]];
for (const [file, name] of Object.entries(names)) {
  // Filled glyphs (GIF) paint with the stroke's white too, which clients recolour.
  const svg = `${renderToStaticMarkup(createElement(icons[name], { color: "#ffffff", size: 24 })).replaceAll('fill="currentColor"', 'fill="#ffffff"')}\n`;
  const image = `${apple}/caper-${file}.imageset`;
  files.push(
    [`${output}/${file}.svg`, svg],
    [`${image}/${file}.svg`, svg],
    [
      `${image}/Contents.json`,
      json({
        images: [{ filename: `${file}.svg`, idiom: "universal" }],
        info,
        properties: { "preserves-vector-representation": true, "template-rendering-intent": "template" },
      }),
    ],
  );
}
// Original brand artwork: Rust includes the canonical SVGs directly; Apple
// needs asset-catalog exports. Keep legacy layers reproducible for old views.
for (const [name, source, file] of [
  ["caper-face", "apps/web/public/caper-face.svg", "face.svg"],
  ...["body", "wave", "feet"].map((part) => [`caper-update-${part}`, `assets/update-caper/${part}.svg`, `${part}.svg`]),
]) {
  const svg = readFileSync(source, "utf8");
  const image = resolve(`apps/native/apple/Sources/CaperCore/CaperAvatars.xcassets/${name}.imageset`);
  files.push(
    [`${image}/${file}`, svg],
    [
      `${image}/Contents.json`,
      json({
        images: [{ filename: file, idiom: "universal" }],
        info,
        properties: { "preserves-vector-representation": true, "template-rendering-intent": "original" },
      }),
    ],
  );
}
const license = readFileSync("node_modules/lucide-react/LICENSE", "utf8");
files.push([`${output}/LICENSE`, license], [resolve("apps/native/apple/Resources/Lucide-LICENSE.txt"), license]);
for (const [file, content] of files) {
  if (process.argv.includes("--check")) {
    if (readFileSync(file, "utf8") !== content) throw Error(`Native icon drift: ${file}`);
  } else {
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, content);
  }
}
console.log(
  `${process.argv.includes("--check") ? "Verified" : "Exported"} ${Object.keys(names).length} web Lucide icons for Rust and Apple native clients.`,
);
