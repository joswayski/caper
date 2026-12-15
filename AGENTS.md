# Repository guidance

Adapted from the conventions in `joswayski/captures`.

## Product and repository map

- Caper is an early-stage space for conversations. Distinguish working features from roadmap ideas; do not describe mockups as shipped functionality.
- `apps/web`: TanStack Start browser app and same-origin development API adapter.
- `apps/api`: Rust media control, accounts, spaces and unified text/voice channels. Cloudflare Realtime SFU/TURN carries audio and screen shares; AWS carries control traffic. The public General demo is retired; the homepage shows a labelled local simulation linking to email sign-in. Account spaces require membership, and private channels have explicit member grants. Owners manage spaces/channels, add existing accounts by username, and create Discord-style invite links (`/invite/<code>`, expiry/max uses/landing channel; owner-removed or blocked accounts cannot rejoin by link), plus one never-expiring vanity link per space (`/invite/<name>`; names a space used stay reserved to it). Text uses Postgres/outbox and the independently deployed `--gateway` WebSocket role with Valkey fanout. Screen sharing (with computer sound, click to watch, `SCREEN_SHARE_MAX` per call, "Still sharing?" every 30 minutes) works inside voice calls only. Space custom roles, channel permission overwrites, and audit logs are shipped; there are no camera video calls (the attach drawer's camera only captures photos and videos to attach).
- `shared/design.css`: shared visual tokens. `docs/brand` contains the owner's reference images and style guidance.
- `shared/limits/limits.json` and `shared/permissions/permissions.json`: single sources of truth for user-facing limits and permission bits. `apps/api/src/limits.rs` verifies every limit against its enforcing Rust constant and serves live values at `GET /api/limits`; `apps/web` renders `/docs`, `/docs/limits`, and `/docs/permissions` directly from these specs. Update `shared/limits/limits.json` whenever changing a documented limit.
- `docs/media.md`: configuration, deployment, privacy, contracts, and call runbook.

## Every change ships on every platform

**This is the most important rule in this repository.** Caper has seven clients: web desktop, web mobile, Android, iOS, macOS, Windows and Linux. Every product change (a feature, a UI tweak, a bug fix, new copy) is made on all seven in the same piece of work, before you report it done.

- A change is not finished while any client lacks it. Never ship a change to one client and leave the others for later, and never fix only the platform in the report or screenshot.
- Before finishing, check each client by name and list in your final message what changed on each, or why the change does not apply there (for example, the code is shared, or the platform has no such surface).
- A server change that clients render (a new field, a badge, a status) is not done until every client renders it. Check that each client draws the result, not only that it parses the field.
- Windows (`apps/native/windows`) and Linux (`apps/native/linux`) are separate Rust desktop apps, and macOS (`CaperAppKit`) and iOS (`CaperUIKit`/`CaperCore`) are separate from each other. A change to one does not reach the other.
- Missing toolchains, devices or CI are validation gaps, not reasons to skip a client: make the best possible change everywhere and report what you could not build or see.
- Native presentation may differ; capabilities must not. Make a platform-specific change only when the owner explicitly asks for one.
- Confirm which platform a report or screenshot comes from, and ask when it is unclear, but still fix every client the problem applies to.

## Working conventions

- Keep changes focused; reuse existing patterns before adding dependencies or abstractions.
- Other agents may work concurrently. Use an isolated worktree for new concurrent work; never stash, overwrite, or publish another agent's changes.
- Treat native clients as independent implementations. Browser WebRTC success does not prove native capture or playback support.
- Never expose provider secrets or log SDP, credentials, or raw media. No unrestricted Cloudflare API proxy.
- A Cloudflare Worker that calls the Caper API, Postgres or Valkey (all in AWS us-east-1) must set `[placement] region = "aws:us-east-1"` in its `wrangler.toml`, so each round trip stays in-region. Leave edge-cache and user-facing Workers that don't call them (`apps/cdn`, `apps/embed`) unplaced, so they run near the user.
- Keep data that is or might be useful (users, spaces, channels, messages, memberships, channel joins, reactions, invitations, DMs, sign-in sessions): removals set `deleted_at` (or a status/`revoked_at`) and reads filter on it, instead of `DELETE` or `ON DELETE CASCADE`. Short-lived operational records (expired sign-in codes, rate-limit logs, push delivery state) may be pruned.
- Keep one desired API replica until every API pod uses the same `VALKEY_URL` and compatible state schema. Never mix in-memory and shared-mode pods. Follow the staged cutover in `docs/media.md`; shared-mode shutdown must not close healthy Cloudflare tracks. Web replicas are independent.
- Use the AWS CLI for AWS work, never the AWS MCP server: it doesn't work in Amp. Orbs have no AWS credentials, so run the CLI from an Amp thread on one of the owner's runners, which have it configured: the Mac (`Joses-MacBook-Pro-2.local`) or the Windows PC (`desktop`). Start that thread with `create_thread` and `executor: runner`.

## Visual design

- Shared themes live in `shared/themes/` (`obsidian.json` default dark, `paper.json` light preset, synced across Web, Apple, Android, Windows, and Linux via `node scripts/generate-themes.mjs`). Default Obsidian tokens: deep obsidian frame `#090A0C`, sidebar `#0D0E11`, conversation `#121317`, raised `#191B22`, translucent hairline borders (`white @ 8%` / solid `#24262F`), crisp chalk text & primary action `#F4F4F6` (`#090A0C` ink labels), restrained botanical Caper green `#638E46` (mascot) / `#4E7835` & `#77A659` (focus, mentions, send), and calm emerald `#4CC970` (live voice/presence). Corners use one concentric scale (`radii` in `shared/themes/*.json`, generated into each client's tokens): `4px` small (checkboxes, badges), `8px` item (menu rows, tooltips, message media), `10px` controls, `13px` popovers/menus, `16px` cards, `18px` canvas/dialogs, `20px` composer, `999px` pills. A nested element takes its container's radius minus the padding between them; square edges only where flush with a clipping container or the screen edge.
- Primary actions are chalk white fills with obsidian ink labels; disabled ones step back to neutral chrome. Botanical Caper green is for the character, selection, focus, mentions and unread accents; emerald is for live voice and online presence. Keep general chrome neutral so custom themes compose cleanly.
- Motion: things arrive rather than teleport. Use the shared `--motion-*`/`--ease-out` tokens: short, decelerating, opacity/translate-only entrances; closing stays instant; animate only messages that arrive while the reader watches the live end; honor reduced-motion settings on every client.
- Build hierarchy with typography, spacing, and clear layouts rather than large color fields. Fictional participants/messages belong only in the explicitly labelled homepage simulation; never use them in real account spaces or add working-looking controls for unimplemented features.
- For any UI or copy work, follow [LLM UI Smells](https://gist.github.com/birep/bb865b2799d3f86d55fde62d7911afbb): every flourish must communicate state or hierarchy. No small uppercase eyebrow labels above headings; no pulsing dots, glows or badges on normal, lasting states (animate only in-flight work such as connecting, recording or typing); no emoji standing in for icons on controls or headings (deliberate personality, like the feedback note's 🫡, stays); no marketing voice or hints that restate their button. Write copy about the person's task, not the implementation or the server's state: "Couldn’t load messages. Try again.", not "The chat service returned invalid history."; "May not have sent.", not "Not confirmed yet."; no stack, vendor or model names outside privacy text and diagnostics panels.
- Inspect rendered desktop/mobile and affected non-default browser states before claiming visual completion. Use real browser interactions or explicitly labeled test mocks.

## Documentation and validation

- Leave README accurate and concise. Put operational detail in `docs/media.md`. Docs describe the current system only (how it works, how to configure, run and recreate it): never record test runs, validation results, dated history or completed rollout steps in the repository; report those in the thread instead.
- Run `npm run check` (Oxlint, Oxfmt, Vite build and native TypeScript 7 typecheck) and `npm test` (Vitest web and shared native-support tests); use `npm run fmt` to format first-party JS/TS/CSS. For Rust, run `cargo fmt --all -- --check`, `cargo test --workspace`, and `cargo clippy --workspace --all-targets -- -D warnings`.
- For Python tooling, use pinned uv and `uv.lock`: `uv run --locked ruff check .`, `uv run --locked ruff format --check .`, `uv run --locked python -m unittest discover -s tests -p 'test_*.py' -v`. Use `uv run --locked ruff format .` to format Python; keep release/authoring dependencies in their separate groups, not the global interpreter.
- Build changed Docker images when a daemon is available; otherwise validate build stages directly and report the limitation.
- Never equate mocks with live SFU validation. Report multi-network/TURN, sustained voice, and physical device checks separately.

## Shipping

`main` is production. A push to `main` reaches users within minutes, with no
pull request, review or deploy button in between. Speed beats ceremony: there
are no real users yet, so ship small, watch it land, and fix forward.

Before you push:

- Run the local checks for what you changed (above) and build what you
  touched. CI on `main` is a signal, not a gate. Nothing waits for it, so it
  cannot stop a mistake from reaching users.
- Push only what you would be happy for users to have right now, and keep
  every commit deployable.
- Write database migrations to be additive and backward compatible. The API
  applies them on startup, while the previous gateway and web still run
  against it. Leave dropping or rewriting data to a later, owner-approved
  change.
- Push a branch and open a draft pull request instead of pushing to `main`
  when:
  - the work is unfinished and you have to stop (session ending, disk full,
    missing toolchain). The draft PR is the handoff: say what is done and what
    is left.
  - it needs a product decision the owner hasn't made.
  - it is irreversible: destructive or data-rewriting migrations, deleting
    data or infrastructure, rotating secrets. Ask the owner first.

Push and deploy:

- Push with `git pull --rebase origin main` (rerun checks if that pulled in
  changes to code you touched), then `git push origin HEAD:main`, and retry
  the same way if the push is rejected. Never force-push `main` or rewrite
  other agents' commits.
- Never put literal CI-skip directives in commit messages, even to explain
  them: the path-filtered image builds would silently not run.
- Pushes to `main` run `CI` (a few minutes) and, when their paths changed,
  `API image` (API and gateway) and `AWS image` (web), about 2-3 minutes each.
  Each image run then dispatches `Ship` in `joswayski/infrastructure`. Ship
  rolls production forward to the newest published images on `main`:
  - in order: API, then gateway, then web;
  - never backwards;
  - holding the web while a newer API build is still running or failed.

  You don't coordinate deploys with other agents or the owner. Ship serializes
  them. If the image run's "Ship to production" step says Ship is not
  configured, dispatch it yourself once your image runs succeed. Dispatching
  again is harmless:
  `gh workflow run ship.yml --repo joswayski/infrastructure --ref main -f repository=caper`.
  Don't run the per-app `deploy-caper-*.yml` workflows for routine changes.
- Native clients release by themselves: a push that changes the native apps
  starts `Native release` (`release.yml`, 20-40 minutes). It hands builds to
  testers and publishes the desktop update only after the API image and Ship
  for caper have rolled out the servers it needs. Don't dispatch it yourself
  for routine changes. The Intel Mac build finishes on its own and never blocks
  the release. `Native development builds` runs nightly and on demand; don't
  start it for routine changes.
- Infrastructure or secrets the change needs go to `joswayski/infrastructure`
  first, following that repository's guidance.
- Watch it land. `SHA` is your pushed commit:
  - its runs (CI, images, `Native release`): `gh run list --repo joswayski/caper --commit "$SHA"`, then
    `gh run watch <id> --repo joswayski/caper --exit-status`;
  - Ship runs: `gh run list --repo joswayski/infrastructure --workflow ship.yml --limit 3`.
    Each run's summary says what shipped and what waits.

  Report what reached production (your `SHA` or a newer one). Without `gh`,
  use the GitHub MCP Actions tools; Claude sessions need
  `joswayski/infrastructure` added to dispatch Ship.

When something breaks:

- If `CI`, an image build, Ship or a release fails, fix it forward with
  another commit. If the fix will take more than a few minutes, `git revert`
  the bad commit and push; Ship deploys the revert like any other commit.
- A deploy workflow's `rollback_from_sha` gives immediate relief, but only
  until the next Ship rolls forward again. Always follow it with a revert or
  fix.
