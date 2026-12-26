# yuwo · Fish Nest

A modular AI-companion QQ bot built in Rust with low resource usage (CPU/RAM), connecting to the official QQ Open Platform over WebSocket — built-in and custom personas, multi-provider voice/image-generation/image-recognition, sticker collection and labeling, and a Vue 3 admin panel.

![ci](https://github.com/FanXingYiDianYun/yuwo/actions/workflows/ci.yml/badge.svg)
![license](https://img.shields.io/badge/License-MIT-yellow.svg)
![rustc](https://img.shields.io/badge/rustc-stable-orange.svg)

**[中文](README.md) | English**

> The open-source baseline of this repository is tracked in [CHANGELOG.md](CHANGELOG.md).

## What it is

yuwo is a self-hosted QQ bot: a single-process Rust backend (tokio + axum) with a Vue 3 admin panel (served statically by axum, same-origin deployment). Conversations are persona-driven, with a mood system, long-term memory, sticker collection and labeling, text-to-speech, image generation/recognition, group management (keywords, forbidden words, quiet hours), and a tool bus (a bash allow-list safety shell plus in-conversation tool calls) — all configurable and observable from the panel.

## What it can do

| Feature | One-line summary | Panel page |
| --- | --- | --- |
| Persona chat | External persona cards apply instantly + mood system (half-life decay) | Persona / Mood |
| Long-term memory | Auto-extracted each turn, deduplicated and reorganized by the "dreaming" pass | Memory |
| Stickers | Automatic image collection from chats + vision-model labeling (persistent queue) | Stickers |
| Voice | Edge TTS + multi-provider binding router, style instructions | Voice |
| Image gen / recognition | OpenAI-compatible endpoint bindings, `/draw` and tag calls | Image |
| Provider management | Preset library + four binding slots + connectivity test + import/export | Model |
| Group admin | Keyword replies / forbidden-word handling / quiet hours | Group Admin |
| Proactive messages | Chats you up within a monthly quota | Proactive |
| Tool bus | Verbatim bash allow-list matching + audit log | Tools |
| Debug chat console | Streaming preview on the real pipeline (no send by default) | Debug Chat |
| Observability | Token curves / session star map / logs / access log | Dashboard / Star Map / Logs |

Feature sources: the route table `web/src/router.ts` and the backend modules (`server/src/`).

## Screenshots

> Screenshots to be added by maintainers (4 suggested: Dashboard / Debug Chat / Star Map / Stickers, placed under `docs/screenshots/`).

## Architecture overview

Single process: QQ WebSocket gateway → chat pipeline (persona / permission gate / memory / LLM / outbound cleaning / message splitting) → module kernel (built-in + subprocess plugins) → SQLite; the panel is a Vue 3 SPA hosted by axum, accessing `/api` same-origin.

```mermaid
flowchart LR
  "QQ Platform" --> "gateway"
  "gateway" --> "chat hub"
  "chat hub" --> "modules"
  "chat hub" --> "store"
  "web (Vue 3)" --> "axum /api + static"
  "axum /api + static" --> "store"
```

### How memory works

- **Write**: after each conversation turn, extraction runs asynchronously (the LLM emits ≤2 memories + ≤2 person impressions per the prompt, each ≤50 chars, truncated before insert and passed through outbound cleaning), with initial weight 1.0 and a capacity cap of 3000 entries (over the cap, the lowest-scoring oldest entries are evicted).
- **Read**: when building the next context, the most recent 50 entries of the session are taken, and the top 8 are injected in descending order of `score = weight / (1 + days since last hit)`; hits are bumped asynchronously. A hit is only recorded, never directly rescored.
- **Dreaming**: a daily throttled reorganization — grouped per session, the protected list excluded, and the LLM emits merge/drop/keep actions that only land after a triple anti-loss check (exact id coverage + deletion-ratio floor + full-table backup with rollback).
- **Star map**: `GET /api/memory/graph` is read-only; memories are clustered by stopword/document-frequency into topic clusters (each cluster's signature phrase becomes its label) for the panel's session star map, and never injected into conversation.

## Quick start

### Option 1: Download a prebuilt release (no build)

Download the package for your platform from [Releases](https://github.com/FanXingYiDianYun/yuwo/releases). Each release ships 16 packages: Linux has 4 forms per architecture; Windows / macOS have 2 forms per architecture (Windows .zip, the rest .tar.gz, all with SHA256SUMS).

**When to use each form**:

| Form | When to use | Name suffix |
| --- | --- | --- |
| Disk (default) | Standard deployment: executable with `web/dist/` beside it (the package is laid out this way) | none |
| Embedded | Single-file deployment: frontend baked into the executable, no `web/dist/` needed | `-embedded` |
| Static | Old Linux (older glibc) that cannot run the regular Linux build; musl static link (Linux only) | `-static` |
| Static embedded | Old Linux + single file (Linux only) | `-static-embedded` |

**Launch commands for the three platforms**:

```bash
# Linux (.tar.gz)
tar -xzf yuwo-v0.1.0-linux-x86_64.tar.gz && cd yuwo-v0.1.0-linux-x86_64
./yuwo                                   # panel defaults to http://127.0.0.1:8787

# macOS (.tar.gz; remove the quarantine attribute on first run)
tar -xzf yuwo-v0.1.0-macos-aarch64.tar.gz && cd yuwo-v0.1.0-macos-aarch64
xattr -d com.apple.quarantine ./yuwo
./yuwo

# Windows (.zip): extract and double-click yuwo.exe
```

Data directory defaults to `./data` (override with `YUWO_DATA_DIR`). See [notes-v0.1.0.md](notes-v0.1.0.md) for the full 16-package list and requirements.

### Option 2: Build from source

Requirements: Rust stable (CI toolchain `dtolnay/rust-toolchain@stable`), Node 22, pnpm (see `packageManager` in `web/package.json`), and QQ Open Platform bot credentials (AppID / AppSecret).

```bash
# 1. Clone
git clone https://github.com/FanXingYiDianYun/yuwo && cd yuwo

# 2. Build frontend (backend serves from web/dist by default)
cd web && pnpm install --frozen-lockfile && pnpm build && cd ..

# 3. Configure (template in server/.env.example; .env is git-ignored, never commit it)
cd server && cp .env.example .env   # fill in YUWO_APP_ID / YUWO_APP_SECRET
cd ..

# 4. Build and start the backend (disk mode reads web/dist next to the executable; or add --features embed-web for a single embedded file)
cd server && cargo build
mkdir -p target/debug/web && ln -sfn "$(pwd)/../web/dist" target/debug/web/dist
./target/debug/yuwo-server   # panel defaults to 127.0.0.1:8787
```

The startup log prints the actual listening address. The panel's Connection page can edit AppID/AppSecret (saving writes to the kv store, no `.env` edit or restart needed; config precedence: kv > environment variables > defaults).

First-time setup (panel): fill and save AppID/AppSecret on the Connection page → turn on the master switch (trial mode is on by default; replies are only logged, not actually sent) → configure the LLM provider/direct endpoint and "Test connectivity" on the Model page → fill the owner openid on the Access page → after validating in trial mode, turn off trial mode to reply for real.

Rollout notes (TODO(owner): first-time setup with real QQ credentials, the trial-observation period, and the decision to leave trial mode must be executed by the owner in a real-credential environment; this round's dry run used placeholders and stopped at the "requires real QQ credentials" screen — see execution report §5).

## Configuration

Environment variables (full definitions in `server/src/config.rs`; precedence: SQLite kv > environment variables > defaults):

| Variable | Default | Description |
| --- | --- | --- |
| `YUWO_APP_ID` / `YUWO_APP_SECRET` | empty | QQ Open Platform credentials (missing → gateway not_configured) |
| `YUWO_LISTEN` | `127.0.0.1:8787` | panel listen address |
| `YUWO_BIND` / `YUWO_PORT` | `127.0.0.1` / inherited from listen | host/port decoupling (UI-3c A16); `YUWO_PORT=0` = random port, `YUWO_BIND=0.0.0.0` = remote access |
| `YUWO_DATA_DIR` | `./data` | data directory (`yuwo.db`, `logs/`, sticker files, etc.) |
| `YUWO_LLM_BASE_URL` / `YUWO_LLM_API_KEY` / `YUWO_LLM_MODEL` | `https://api.deepseek.com` / empty / `deepseek-chat` | direct LLM (overridden when a provider is bound) |
| `YUWO_OWNER_OPENID` / `YUWO_ALLOW_GROUPS` / `YUWO_ALLOW_PRIVATE` | empty | permission gate (empty = deny all) |
| `YUWO_TOKIO_WORKERS` | logical cores | tokio worker threads (1..=64) |
| `VITE_API_TARGET` (dev only) | `http://127.0.0.1:8788` | vite dev proxy target (`web/vite.config.ts`) |

Frontend static files: disk builds read `web/dist/` next to the executable only (missing → startup fails with the path; no environment-variable override); embedded builds (`--features embed-web`) serve the frontend baked into the binary.

Panel configuration overview: nearly all runtime switches (sticker collection, memory extraction, voice, image gen, group admin, tool bus, etc.) can be saved from the panel, written to the SQLite kv store, and take effect on the next read. Credentials (AppSecret, LLM key, provider table) are written by the panel to the kv / providers tables and are **stored in plaintext locally in `data/yuwo.db` (SQLite); logs and Debug output are redacted (length only)**.

Remote access and ports: the panel listens on 127.0.0.1 only by default. For remote deployment use `YUWO_BIND=0.0.0.0` (or place it behind a reverse proxy); if the port is in use, `YUWO_PORT=0` picks a random port (the startup log prints the actual address).

### Listen address & port (panel configuration + service restart)

The startup listen address is resolved by a three-level precedence (high → low):

1. **Panel setting** (kv `listen_cfg`): saved from the "Listen address & port" card on the Access page; **takes effect on the next restart**;
2. **Environment variables** `YUWO_BIND` / `YUWO_PORT` (UI-3c A16 semantics unchanged: `YUWO_PORT=0` = random port, `YUWO_BIND=0.0.0.0` = remote access; when unset, the whole address falls back to `listen_addr` from `YUWO_LISTEN`/config.json);
3. **Default** `127.0.0.1:8787`.

The card's "Save" validates bind (valid IPv4 literal / `0.0.0.0` / `localhost`) and port (0..=65535, 0 = random port), persists to kv, and requires "Restart service" to take effect (the confirm dialog shows the post-restart URL and warns to update bookmarks when the port changes). The restart endpoint first spawns the new process (a `setsid` process group, inheriting the original args/env) and only exits the old one after confirming it is alive; **if the spawn fails it returns 500 and the original process keeps serving** (the panel can never "restart itself out of reach"). When changing the remote host/port, update your `VITE_API_TARGET` (dev proxy) or reverse-proxy target accordingly.

## FAQ

- **Port in use**: the startup-failure log says so; set `YUWO_PORT=0` (random) or pick a free port; for the dev proxy, set `VITE_API_TARGET` accordingly.
- **0.0.0.0 remote access**: the default `127.0.0.1` is local-only. Remote needs `YUWO_BIND=0.0.0.0` plus your own auth/reverse proxy for the panel (the panel has no built-in auth — see SECURITY.md).
- **LLM 401 Token is invalid**: first "Test connectivity" on a provider in the Model page; then check the provider-table key and the binding (binding overrides the direct cfg); finally confirm the key is not expired in the provider console (past case: an expired siliconflow key, restored after rotation).
- **Cannot connect to the QQ gateway**: confirm AppID/AppSecret are valid and callbacks/event subscriptions are set on the Open Platform side; in trial mode replies are not actually sent.
- **Sticker labeling stuck on failed**: check the vision-binding provider's connectivity and balance; labeling is a serial queue and backs off exponentially on 429.

## Contributing

Development environment, code style, commit conventions, PR process, and testing requirements are in [CONTRIBUTING.md](CONTRIBUTING.md).

## Security

The vulnerability-reporting channel and scope are in [SECURITY.md](SECURITY.md). Do not file security vulnerabilities as public issues.

## License

Code: MIT (see [LICENSE](LICENSE)).
Preset persona assets (`personas/presets/*.json`): CC BY-NC-SA 4.0 (see [personas/LICENSE-ASSETS](personas/LICENSE-ASSETS)) — the MIT code and CC asset directories are cleanly separated.

## Acknowledgments

- Upstream dependencies: tokio / axum / reqwest / rustls (networking and TLS), rusqlite (storage), edge-tts-rust (built-in TTS), vue 3 + echarts (panel), among others; the license aggregation is in the execution report (26 direct crates, 306 in the full tree, predominantly MIT/Apache).
- Preset persona assets: original author ZipZipPipe (ai-chan-sheets, CC BY-NC-SA 4.0).
