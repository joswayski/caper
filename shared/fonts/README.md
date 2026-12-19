# Caper Fonts

Caper bundles three SIL OFL 1.1 open-source typefaces identically across Web, Apple (macOS/iOS), Android, Windows, and Linux:

- **Nunito** (Bold 700, ExtraBold 800, plus web Black 900): friendly rounded display headings, space/channel titles, welcome headers, and dialogs.
- **Figtree** (Regular 400, Medium 500, Bold 700, Black 900, plus web Italic): clean, friendly UI controls, navigation, and chat messages.
- **[Paper Mono](https://paper.design/mono)** (Regular 400, Medium 500, Bold 700, plus the web's variable 100–800): every monospace surface, such as inline code, code blocks, invite links, edit history comparisons, and diagnostics.

Rebuild the web WOFF2 subsets (`apps/web/public/fonts/caper/`, `apps/web/src/fonts.css`) and native static TTFs (`shared/fonts/`) from the SHA-256-pinned upstream `google/fonts` and `paper-design/paper-mono` commits:

```bash
uv run --locked --group fonts python scripts/build_fonts.py
```

The combined SIL Open Font License 1.1 notice for all three families lives in [`OFL.txt`](OFL.txt).
