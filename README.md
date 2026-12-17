# Caper — [caper.chat](https://caper.chat)

A place for your people. Chat with anyone, about anything.

## Install

Use it in the browser at [caper.chat](https://caper.chat), or install an app.
[caper.chat/download](https://caper.chat/download) (or `/mobile`) picks the install for whatever device opens it.
All builds are on the [latest release](https://github.com/joswayski/caper/releases/tag/native-latest).

| Platform | How to install |
| --- | --- |
| Mac | Download the [Apple Silicon](https://github.com/joswayski/caper/releases/download/native-latest/Caper-macOS-Apple-Silicon.dmg) or [Intel](https://github.com/joswayski/caper/releases/download/native-latest/Caper-macOS-Intel.dmg) `.dmg`, drag Caper onto Applications, then open it from Applications. |
| Windows | Download and run [Setup](https://github.com/joswayski/caper/releases/download/native-latest/Caper-Windows-x64-Setup.exe). It installs for your user and opens Caper. |
| Linux | Download the [`.deb`](https://github.com/joswayski/caper/releases/download/native-latest/Caper-Linux-x64.deb) (Ubuntu 24.04 or compatible), open it in your software installer, then launch Caper from the app menu. |
| iPhone | Join the [TestFlight beta](https://testflight.apple.com/join/khGQMuYP) and install through TestFlight. |
| Android | Join the [testers group](https://groups.google.com/g/caper-testers), opt in on [Google Play](https://play.google.com/apps/testing/chat.caper.android), then install Caper from Play. No Google Play? Use the [APK](https://github.com/joswayski/caper/releases/download/native-latest/Caper-Android.apk) (it doesn't update itself). |

## Architecture

![Caper architecture: clients reach the Rust API, gateway and web server on AWS through Cloudflare Tunnel; voice, files and link previews run on Cloudflare; data lives in PlanetScale Postgres with Valkey for fanout](docs/architecture.svg)

- **API** owns accounts, spaces, channels, and messages. Messages are written
  to Postgres with an outbox.
- **Gateway** is the same Rust binary run with `--gateway`. It holds one
  WebSocket per tab or app and pushes live messages, typing, presence, and call
  rosters. Valkey fans events out across pods.
- **Voice** audio and screen shares go straight between clients and
  Cloudflare's SFU. They never pass through AWS.
- **Files** upload straight to R2 with presigned URLs. Photos are re-encoded on
  your device before upload to strip metadata; the API checks uploads, and the
  CDN Worker serves them through signed, expiring links.
- **Link previews** are fetched by the Embed Worker on Cloudflare, so links
  people post are never fetched from inside the cluster.

## Features

- Spaces with text and voice channels, private channels, and invite links
- Direct messages, group DMs of up to 10 people, and a Notifications inbox for unread messages, mentions, replies, reactions, and invitations
- Threads, pins, forwarding, editing, and deleting messages
- Scheduled messages, with the recipient's local time in DMs
- File and media attachments, with an editor to crop, draw, and add text
- Link previews for X, TikTok, YouTube, Instagram, and most other sites, with video playing in Caper
- Screen sharing with computer sound in voice calls, up to 1080p60, click to watch
- Voice messages with automatic transcripts, and AI dictation into any composer
- GIFs and stickers from [KLIPY](https://klipy.com) in every composer
- Profile pictures and space icons
- `@feedback` in any conversation to reach the Caper team

## Development

You'll need Node.js 26.15.1+, npm 11+, Docker Compose and Rust 1.99.

```bash
npm ci
npm run dev
```

Open `http://localhost:3000/login`. Compose runs the web app, API, gateway and Valkey.
It loads its settings, listed in [.env.example](.env.example), from AWS, so it needs
AWS credentials.

Checks:

```bash
npm run check   # lint, format check, build, typecheck
npm test        # unit tests
npm run fmt     # format JS/TS/CSS

cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Python tooling uses [uv](https://docs.astral.sh/uv/) and Ruff:

```bash
uv run --locked ruff check .
uv run --locked ruff format --check .
uv run --locked python -m unittest discover -s tests -p 'test_*.py' -v
```

## Repository

- [apps/web](apps/web) — TanStack Start web app
- [apps/api](apps/api) — Rust API and WebSocket gateway
- [apps/native](apps/native/README.md) — Android, Apple and desktop clients
- [shared](shared) — shared design tokens

## Documentation

- [Docs & public API](https://caper.chat/docs) (`GET /api`, `GET /api/openapi.json`, `GET /llms.txt`)
- [Configuration, deployment, and testing](docs/media.md)
- [Notifications](docs/notifications.md)
- [Native builds and installs](apps/native/README.md)
- [Brand and style guide](docs/brand)
- [Caper character catalog](assets/avatars/README.md)
