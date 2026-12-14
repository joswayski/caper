// Sync Caper's shared theme tokens (shared/themes/obsidian.json) into every
// client's native token block so Web, Apple, Android, Windows and Linux stay
// in lockstep. Use --check to fail on drift without writing.
import assert from "node:assert/strict";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const themesDir = `${root}shared/themes/`;
const checkOnly = process.argv.includes("--check");

function parseHex(hex, label) {
  assert.match(hex, /^#[0-9a-f]{6}$/i, `Invalid hex color for ${label}: ${hex}`);
  return {
    r: Number.parseInt(hex.slice(1, 3), 16),
    g: Number.parseInt(hex.slice(3, 5), 16),
    b: Number.parseInt(hex.slice(5, 7), 16),
    upper: hex.slice(1).toUpperCase(),
    lower: hex.toLowerCase(),
  };
}

function relativeLuminance({ r, g, b }) {
  const chan = (c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * chan(r) + 0.7152 * chan(g) + 0.0722 * chan(b);
}

function contrastRatio(hexA, hexB) {
  const l1 = relativeLuminance(parseHex(hexA, "contrastA"));
  const l2 = relativeLuminance(parseHex(hexB, "contrastB"));
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

function validateTheme(theme, filename) {
  assert.equal(theme.schema, "caper.theme.v1", `${filename}: schema must be caper.theme.v1`);
  assert.match(theme.id, /^[a-z0-9-]+$/, `${filename}: invalid id`);
  assert.ok(theme.appearance === "dark" || theme.appearance === "light", `${filename}: invalid appearance`);

  const hexChecks = [
    ["surfaces.frame", theme.surfaces.frame],
    ["surfaces.base", theme.surfaces.base],
    ["surfaces.sidebar", theme.surfaces.sidebar],
    ["surfaces.sidebarRaised", theme.surfaces.sidebarRaised],
    ["surfaces.conversation", theme.surfaces.conversation],
    ["surfaces.raised", theme.surfaces.raised],
    ["surfaces.composer", theme.surfaces.composer],
    ["surfaces.replyDraft", theme.surfaces.replyDraft],
    ["borders.default", theme.borders.default],
    ["text.primary", theme.text.primary],
    ["text.message", theme.text.message],
    ["text.muted", theme.text.muted],
    ["text.link", theme.text.link],
    ["text.linkHover", theme.text.linkHover],
    ["action.primary", theme.action.primary],
    ["action.primaryHover", theme.action.primaryHover],
    ["action.primaryPress", theme.action.primaryPress],
    ["action.onPrimary", theme.action.onPrimary],
    ["accent.primary", theme.accent.primary],
    ["accent.bright", theme.accent.bright],
    ["accent.softText", theme.accent.softText],
    ["accent.surface", theme.accent.surface],
    ["accent.border", theme.accent.border],
    ["brand.caper", theme.brand.caper],
    ["brand.caperBright", theme.brand.caperBright],
    ["brand.resizeHighlight", theme.brand.resizeHighlight],
    ["status.voice", theme.status.voice],
    ["status.pin", theme.status.pin],
    ["status.idle", theme.status.idle],
    ["status.errorText", theme.status.errorText],
    ["status.danger", theme.status.danger],
    ["status.dangerHover", theme.status.dangerHover],
    ["status.onDanger", theme.status.onDanger],
    ["status.voiceOff", theme.status.voiceOff],
    ["status.voiceOffIcon", theme.status.voiceOffIcon],
  ];
  for (const [label, value] of hexChecks) {
    parseHex(value, `${filename}:${label}`);
  }

  // Enforce readable contrast on primary text, muted text, primary action, and mention badge.
  assert.ok(
    contrastRatio(theme.text.primary, theme.surfaces.conversation) >= 10,
    `${filename}: text.primary contrast too low on surfaces.conversation`,
  );
  assert.ok(
    contrastRatio(theme.text.muted, theme.surfaces.conversation) >= 4.5,
    `${filename}: text.muted contrast too low on surfaces.conversation`,
  );
  assert.ok(
    contrastRatio(theme.action.onPrimary, theme.action.primary) >= 10,
    `${filename}: action.onPrimary contrast too low on action.primary`,
  );
  assert.ok(
    contrastRatio("#ffffff", theme.accent.primary) >= 4.5,
    `${filename}: white label contrast too low on accent.primary`,
  );
}

// Validate every preset in shared/themes/*.json.
const presets = new Map();
for (const entry of readdirSync(themesDir).sort()) {
  if (!entry.endsWith(".json") || entry === "schema.json") continue;
  const theme = JSON.parse(readFileSync(`${themesDir}${entry}`, "utf8"));
  validateTheme(theme, entry);
  presets.set(theme.id, theme);
}

const t = presets.get("obsidian");
assert.ok(t, "Missing default theme shared/themes/obsidian.json");

const rgbTriplet = (hex) => {
  const { r, g, b } = parseHex(hex, hex);
  return `${r} ${g} ${b}`;
};
const rustHex = (hex) => `0x${parseHex(hex, hex).upper}`;
const kotlinColor = (hex) => `Color(0xFF${parseHex(hex, hex).upper})`;
const kotlinAlphaColor = (hex, alphaHex) => `Color(0x${alphaHex}${parseHex(hex, hex).upper})`;
const swiftColor = (hex) => {
  const { r, g, b } = parseHex(hex, hex);
  return `Color(red: ${r}/255, green: ${g}/255, blue: ${b}/255)`;
};
const gtkRgba = (cssRgb) => {
  const m = cssRgb.match(/^rgb\((\d+)\s+(\d+)\s+(\d+)\s*\/\s*(\d+)%\)$/);
  assert.ok(m, `Expected rgb(r g b / p%) format, got: ${cssRgb}`);
  return `rgba(${m[1]}, ${m[2]}, ${m[3]}, ${Number(m[4]) / 100})`;
};

function replaceGeneratedBlock(relPath, startMarker, endMarker, replacement) {
  const fullPath = `${root}${relPath}`;
  const current = readFileSync(fullPath, "utf8");
  const startIdx = current.indexOf(startMarker);
  const endIdx = current.indexOf(endMarker);
  assert.ok(startIdx !== -1 && endIdx !== -1 && endIdx > startIdx, `Missing generated markers in ${relPath}`);
  const next = `${current.slice(0, startIdx + startMarker.length)}\n${replacement}\n${current.slice(endIdx)}`;
  if (checkOnly) {
    assert.equal(current, next, `Theme token drift in ${relPath}. Run: node scripts/generate-themes.mjs`);
  } else if (current !== next) {
    writeFileSync(fullPath, next);
  }
}

// 1. shared/design.css
replaceGeneratedBlock(
  "shared/design.css",
  "  /* BEGIN GENERATED THEME TOKENS */",
  "  /* END GENERATED THEME TOKENS */",
  [
    `  --blackout: ${t.surfaces.frame};`,
    `  --surface: ${t.surfaces.base};`,
    `  --surface-raised: ${t.surfaces.raised};`,
    `  --surface-sidebar: ${t.surfaces.sidebar};`,
    `  --surface-conversation: ${t.surfaces.conversation};`,
    `  --surface-composer: ${t.surfaces.composer};`,
    `  --surface-hover: ${t.surfaces.hover};`,
    `  --border: ${t.borders.translucent};`,
    `  --border-solid: ${t.borders.default};`,
    `  --border-subtle: ${t.borders.subtle};`,
    `  --surface-rim: ${t.borders.rim};`,
    `  --text: ${t.text.primary};`,
    `  --text-message: ${t.text.message};`,
    `  --text-muted: ${t.text.muted};`,
    `  --link: ${t.text.link};`,
    `  --link-hover: ${t.text.linkHover};`,
    `  --accent: ${t.accent.primary};`,
    `  --accent-bright: ${t.accent.bright};`,
    `  --accent-soft-text: ${t.accent.softText};`,
    `  --accent-surface: ${t.accent.surface};`,
    `  --accent-border: ${t.accent.border};`,
    `  --accent-rgb: ${rgbTriplet(t.accent.primary)};`,
    `  --accent-bright-rgb: ${rgbTriplet(t.accent.bright)};`,
    `  /* Legacy aliases kept so existing rules resolve through the active theme. */`,
    `  --terracotta: var(--accent);`,
    `  --terracotta-bright: var(--accent-bright);`,
    `  --action: ${t.action.primary};`,
    `  --action-hover: ${t.action.primaryHover};`,
    `  --action-press: ${t.action.primaryPress};`,
    `  --on-action: ${t.action.onPrimary};`,
    `  --caper: ${t.brand.caper};`,
    `  --caper-bright: ${t.brand.caperBright};`,
    `  --resize-highlight: ${t.brand.resizeHighlight};`,
    `  --voice-session-green: ${t.status.voice};`,
    `  --pin-gold: ${t.status.pin};`,
    `  --pin-wash: ${t.status.pinWash};`,
    `  --error-text: ${t.status.errorText};`,
    `  --danger: ${t.status.danger};`,
    `  --danger-hover: ${t.status.dangerHover};`,
    `  --danger-wash: ${t.status.dangerWash};`,
    `  --on-danger: ${t.status.onDanger};`,
    `  --voice-off: ${t.status.voiceOff};`,
    `  --voice-off-wash: ${t.status.voiceOffWash};`,
    `  /* One concentric corner scale (shared/themes/schema.json radii). */`,
    `  --radius-small: ${t.radii.small}px;`,
    `  --radius-item: ${t.radii.item}px;`,
    `  --radius: ${t.radii.control}px;`,
    `  --radius-popover: ${t.radii.popover}px;`,
    `  --radius-card: ${t.radii.card}px;`,
    `  --radius-canvas: ${t.radii.canvas}px;`,
    `  --radius-dialog: ${t.radii.dialog}px;`,
    `  --radius-composer: ${t.radii.composer}px;`,
    `  --radius-pill: ${t.radii.pill}px;`,
    `  --radius-avatar: ${t.radii.avatar};`,
  ].join("\n"),
);

// 2. apps/native/linux/src/style.css
replaceGeneratedBlock(
  "apps/native/linux/src/style.css",
  "/* BEGIN GENERATED THEME TOKENS */",
  "/* END GENERATED THEME TOKENS */",
  [
    `@define-color caper_blackout ${t.surfaces.frame};`,
    `@define-color caper_surface ${t.surfaces.base};`,
    `@define-color caper_surface_raised ${t.surfaces.raised};`,
    `@define-color caper_surface_sidebar ${t.surfaces.sidebar};`,
    `@define-color caper_surface_conversation ${t.surfaces.conversation};`,
    `@define-color caper_surface_composer ${t.surfaces.composer};`,
    `@define-color caper_surface_hover ${gtkRgba(t.surfaces.hover)};`,
    `@define-color caper_border ${gtkRgba(t.borders.translucent)};`,
    `@define-color caper_border_solid ${t.borders.default};`,
    `@define-color caper_border_subtle ${gtkRgba(t.borders.subtle)};`,
    `@define-color caper_surface_rim ${gtkRgba(t.borders.rim)};`,
    `@define-color caper_text ${t.text.primary};`,
    `@define-color caper_text_muted ${t.text.muted};`,
    `@define-color caper_link ${t.text.link};`,
    `@define-color caper_link_hover ${t.text.linkHover};`,
    `@define-color caper_terracotta ${t.accent.primary};`,
    `@define-color caper_terracotta_bright ${t.accent.bright};`,
    `@define-color caper_accent_soft_text ${t.accent.softText};`,
    `@define-color caper_accent_surface ${t.accent.surface};`,
    `@define-color caper_accent_border ${t.accent.border};`,
    `@define-color caper_action ${t.action.primary};`,
    `@define-color caper_action_hover ${t.action.primaryHover};`,
    `@define-color caper_action_press ${t.action.primaryPress};`,
    `@define-color caper_on_action ${t.action.onPrimary};`,
    `@define-color caper_green ${t.brand.caper};`,
    `@define-color caper_resize_highlight ${t.brand.resizeHighlight};`,
    `@define-color caper_voice_green ${t.status.voice};`,
    `@define-color caper_pin_gold ${t.status.pin};`,
    `@define-color caper_error_text ${t.status.errorText};`,
    `@define-color caper_danger ${t.status.danger};`,
    `@define-color caper_danger_hover ${t.status.dangerHover};`,
    `/* Corner radii (GTK CSS has no length variables; style.css uses these`,
    `   values): small ${t.radii.small}px, item ${t.radii.item}px, control ${t.radii.control}px, popover ${t.radii.popover}px,`,
    `   card ${t.radii.card}px, canvas ${t.radii.canvas}px, dialog ${t.radii.dialog}px, composer ${t.radii.composer}px, pill ${t.radii.pill}px. */`,
  ].join("\n"),
);

// 3. apps/native/windows/src/theme.rs
replaceGeneratedBlock(
  "apps/native/windows/src/theme.rs",
  "// BEGIN GENERATED THEME TOKENS",
  "// END GENERATED THEME TOKENS",
  [
    `pub const BLACKOUT: u32 = ${rustHex(t.surfaces.frame)};`,
    `pub const SURFACE: u32 = ${rustHex(t.surfaces.base)};`,
    `pub const SURFACE_RAISED: u32 = ${rustHex(t.surfaces.raised)};`,
    `pub const SURFACE_SIDEBAR: u32 = ${rustHex(t.surfaces.sidebar)};`,
    `pub const SURFACE_CONVERSATION: u32 = ${rustHex(t.surfaces.conversation)};`,
    `pub const SURFACE_COMPOSER: u32 = ${rustHex(t.surfaces.composer)};`,
    `pub const BORDER: u32 = ${rustHex(t.borders.default)};`,
    `pub const TEXT: u32 = ${rustHex(t.text.primary)};`,
    `pub const TEXT_MUTED: u32 = ${rustHex(t.text.muted)};`,
    `pub const LINK: u32 = ${rustHex(t.text.link)};`,
    `pub const TERRACOTTA: u32 = ${rustHex(t.accent.primary)};`,
    `/// Hovered fields and controls.`,
    `pub const TERRACOTTA_BRIGHT: u32 = ${rustHex(t.accent.bright)};`,
    `pub const ACCENT_SURFACE: u32 = ${rustHex(t.accent.surface)};`,
    `pub const ACCENT_SOFT_TEXT: u32 = ${rustHex(t.accent.softText)};`,
    `/// Error text, readable on blackout.`,
    `pub const ERROR: u32 = ${rustHex(t.status.errorText)};`,
    `/// Primary actions (\`.primary\`): warm chalk white at rest, brighter on hover, darker pressed.`,
    `pub const ACTION: u32 = ${rustHex(t.action.primary)};`,
    `pub const ACTION_HOVER: u32 = ${rustHex(t.action.primaryHover)};`,
    `pub const ACTION_PRESS: u32 = ${rustHex(t.action.primaryPress)};`,
    `pub const CAPER: u32 = ${rustHex(t.brand.caper)};`,
    `/// Voice under way: live session emerald.`,
    `pub const VOICE_GREEN: u32 = ${rustHex(t.status.voice)};`,
    `/// Pinned message highlight gold.`,
    `pub const PIN_GOLD: u32 = ${rustHex(t.status.pin)};`,
    `/// \`--surface-hover\`: white at 6%.`,
    `pub const HOVER: (u32, f32) = (0xFFFFFF, ${t.surfaces.hoverAlpha});`,
    `/// One concentric corner scale (shared/themes/schema.json radii).`,
    ...["small", "item", "control", "popover", "card", "canvas", "dialog", "composer", "pill"].flatMap((name) => [
      `#[allow(dead_code)]`,
      `pub const RADIUS${name === "control" ? "" : `_${name.toUpperCase()}`}: f32 = ${t.radii[name]}.0;`,
    ]),
  ].join("\n"),
);

// 4. apps/native/android/app/src/main/java/chat/caper/android/ui/Theme.kt
replaceGeneratedBlock(
  "apps/native/android/app/src/main/java/chat/caper/android/ui/Theme.kt",
  "// BEGIN GENERATED THEME TOKENS",
  "// END GENERATED THEME TOKENS",
  [
    `val Blackout = ${kotlinColor(t.surfaces.frame)}`,
    `val Surface = ${kotlinColor(t.surfaces.base)}`,
    `val Border = ${kotlinColor(t.borders.default)}`,
    `val BorderSubtle = Color(0x17FFFFFF)`,
    `val SurfaceRim = Color(0x14FFFFFF)`,
    `val Text = ${kotlinColor(t.text.primary)}`,
    `val Terracotta = ${kotlinColor(t.accent.primary)}`,
    `/** Primary actions are warm chalk white with obsidian labels (shared/themes/obsidian.json). */`,
    `val Action = ${kotlinColor(t.action.primary)}`,
    `val OnAction = ${kotlinColor(t.action.onPrimary)}`,
    `val CaperGreen = ${kotlinColor(t.brand.caper)}`,
    `// Caper green mixed into Border: replaces a panel divider while its resize handle is in use.`,
    `val ResizeHighlight = ${kotlinColor(t.brand.resizeHighlight)}`,
    `val VoiceSessionGreen = ${kotlinColor(t.status.voice)}`,
    `val SurfaceSidebar = ${kotlinColor(t.surfaces.sidebar)}`,
    `/** Web's --surface-hover (6% white) over the sidebar, opaque: a private channel's own members in the member list. */`,
    `val SurfaceSidebarRaised = ${kotlinColor(t.surfaces.sidebarRaised)}`,
    `val SurfaceConversation = ${kotlinColor(t.surfaces.conversation)}`,
    `val SurfaceComposer = ${kotlinColor(t.surfaces.composer)}`,
    `val SurfaceRaised = ${kotlinColor(t.surfaces.raised)}`,
    `val TextMuted = ${kotlinColor(t.text.muted)}`,
    `val MessageText = ${kotlinColor(t.text.message)}`,
    `val LinkBlue = ${kotlinColor(t.text.link)}`,
    `val LinkBlueActive = ${kotlinColor(t.text.linkHover)}`,
    `val TerracottaBright = ${kotlinColor(t.accent.bright)}`,
    `val TerracottaDark = ${kotlinColor(t.accent.surface)}`,
    `val TerracottaBorder = ${kotlinColor(t.accent.border)}`,
    `val TerracottaWash = ${kotlinAlphaColor(t.accent.primary, "29")}`,
    `/** Text on an accent wash, such as your own reaction's count. */`,
    `val TerracottaLight = ${kotlinColor(t.accent.softText)}`,
    `val PinGold = ${kotlinColor(t.status.pin)}`,
    `val PinGoldWash = ${kotlinAlphaColor(t.status.pin, "1C")}`,
    `val Idle = ${kotlinColor(t.status.idle)}`,
    `val Danger = ${kotlinColor(t.status.danger)}`,
    `val ErrorText = ${kotlinColor(t.status.errorText)}`,
    `/** One concentric corner scale (shared/themes/schema.json radii). */`,
    ...["small", "item", "control", "popover", "card", "canvas", "dialog", "composer", "pill"].map(
      (name) => `val Radius${name[0].toUpperCase()}${name.slice(1)} = ${t.radii[name]}.dp`,
    ),
  ].join("\n"),
);

// 5. apps/native/android/app/src/main/res/values/colors.xml
replaceGeneratedBlock(
  "apps/native/android/app/src/main/res/values/colors.xml",
  "    <!-- BEGIN GENERATED THEME TOKENS -->",
  "    <!-- END GENERATED THEME TOKENS -->",
  `    <color name="blackout">#${parseHex(t.surfaces.frame, "frame").upper}</color>`,
);

// 6. apps/native/apple/Sources/CaperCore/CaperView.swift
// iOS resolves each token against the active preset (Obsidian or Paper) when it
// draws; macOS keeps Obsidian here and themes its AppKit chrome through
// CaperThemeStore's dynamic NSColors.
const paper = presets.get("paper");
assert.ok(paper, "Missing light theme shared/themes/paper.json");
const swiftHexLiteral = (hex) => `0x${parseHex(hex, hex).upper}`;
const appleTokens = [
  ["blackout", (theme) => theme.surfaces.frame],
  ["surface", (theme) => theme.surfaces.base],
  ["raised", (theme) => theme.surfaces.raised],
  ["sidebar", (theme) => theme.surfaces.sidebar],
  [
    "sidebarRaised",
    (theme) => theme.surfaces.sidebarRaised,
    "Web's --surface-hover (6% white) over the sidebar, opaque: a private\n    /// channel's own members in the member list.",
  ],
  ["conversation", (theme) => theme.surfaces.conversation],
  ["composer", (theme) => theme.surfaces.composer],
  [
    "replyDraft",
    (theme) => theme.surfaces.replyDraft,
    "3% white over the conversation: the reply draft card above the composer.",
  ],
  ["border", (theme) => theme.borders.default],
  [
    "borderSubtle",
    null,
    null,
    [
      "Color.white.opacity(0.08)",
      "UIColor.white.withAlphaComponent(0.08)",
      "UIColor(red: 15 / 255, green: 23 / 255, blue: 42 / 255, alpha: 0.08)",
    ],
  ],
  [
    "surfaceRim",
    null,
    null,
    ["Color.white.opacity(0.08)", "UIColor.white.withAlphaComponent(0.08)", "UIColor.white.withAlphaComponent(0.9)"],
  ],
  ["text", (theme) => theme.text.primary],
  ["muted", (theme) => theme.text.muted],
  ["link", (theme) => theme.text.link],
  ["terracotta", (theme) => theme.accent.primary],
  ["terracottaBright", (theme) => theme.accent.bright],
  [
    "action",
    (theme) => theme.action.primary,
    "Primary actions are warm chalk white with obsidian labels (shared/themes/obsidian.json).",
  ],
  ["actionHover", (theme) => theme.action.primaryHover],
  ["actionPress", (theme) => theme.action.primaryPress],
  ["onAction", (theme) => theme.action.onPrimary],
  ["green", (theme) => theme.brand.caper],
  ["voiceSessionGreen", (theme) => theme.status.voice],
  ["pinGold", (theme) => theme.status.pin],
  ["error", (theme) => theme.status.errorText, "Web's error text, in place of the system red."],
  [
    "voiceOff",
    (theme) => theme.status.voiceOffIcon,
    "Web's muted/deafened account controls: the icon and its options chevron.",
  ],
];
const appleLines = (render) =>
  appleTokens.flatMap(([name, read, doc, literal]) => [
    ...(doc ? [`    /// ${doc}`] : []),
    `    public static let ${name} = ${render(name, read, literal)}`,
  ]);
replaceGeneratedBlock(
  "apps/native/apple/Sources/CaperCore/CaperView.swift",
  "    // BEGIN GENERATED THEME TOKENS",
  "    // END GENERATED THEME TOKENS",
  [
    "    #if os(iOS)",
    ...appleLines((name) => `Color(uiColor: UI.${name})`),
    "    /// The same tokens for UIKit, resolved against the active theme whenever",
    "    /// they draw, or are read as a CGColor.",
    "    public enum UI {",
    ...appleTokens.map(([name, read, , literal]) =>
      literal
        ? `        public static let ${name} = CaperTheme.themed(${literal[1]}, ${literal[2]})`
        : `        public static let ${name} = CaperTheme.themed(${swiftHexLiteral(read(t))}, ${swiftHexLiteral(read(paper))})`,
    ),
    "    }",
    "    #else",
    ...appleLines((name, read, literal) => (literal ? literal[0] : swiftColor(read(t)))),
    "    #endif",
    "    /// One concentric corner scale (shared/themes/schema.json radii).",
    "    public enum Radius {",
    ...["small", "item", "control", "popover", "card", "canvas", "dialog", "composer", "pill"].map(
      (name) => `        public static let ${name}: CGFloat = ${t.radii[name]}`,
    ),
    "    }",
  ].join("\n"),
);

console.log(
  checkOnly
    ? `Verified ${presets.size} theme presets and all 6 client token blocks.`
    : `Synced ${presets.size} theme presets into all 6 client token blocks.`,
);
