# You-Block

A lightweight, cross-platform YouTube client built on [Tauri v2](https://v2.tauri.app/) with native ad blocking and community-driven enhancements baked right in.

Instead of relying on browser extensions or heavy Electron wrappers, it embeds YouTube in a native OS WebView and intercepts requests, skips sponsors, cleans up clickbait, and restores dislike counts out of the box.

## Features

- **Native Ad Blocking (`adblock-rust`)** — Blocks ads and trackers at the network and WebView level using Brave's [`adblock`](https://crates.io/crates/adblock) engine.
- **SponsorBlock** — Automatically skips sponsored segments, intros, outros, and self-promotions using crowd-sourced timestamps.
- **DeArrow** — Replaces sensationalized clickbait titles and thumbnails with accurate, community-submitted alternatives.
- **Return YouTube Dislike** — Restores dislike counts on videos via the Return YouTube Dislike API.
- **Lightweight Cross-Platform WebView** — Runs on native system WebViews (WebView2 on Windows, WebKit2GTK on Linux) with a minimal custom toolbar and persistent settings.

## Tech Stack

- **Core:** Rust, Tauri v2, `adblock-rust`, `ureq`
- **Frontend:** TypeScript, Vite, Vanilla HTML/CSS
- **Package Manager:** Bun

## Local Setup

### Prerequisites

Make sure you have the following installed on your machine:

1. **[Rust](https://www.rust-lang.org/tools/install)** (stable toolchain supporting Rust Edition 2024)
2. **[Bun](https://bun.sh/)** (used for frontend dependencies and Tauri build hooks)
3. **Platform-specific Tauri v2 dependencies** — Follow the [Tauri Prerequisites Guide](https://v2.tauri.app/start/prerequisites/):
   - **Windows:** Microsoft C++ Build Tools and WebView2 Runtime
   - **Linux:** `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `build-essential`, and standard Tauri system packages

### Installation & Development

1. **Clone the repository**

   ```bash
   git clone https://github.com/jpdoshi/you-block.git
   cd you-block
   ```

2. **Install dependencies**

   ```bash
   bun install
   ```

3. **Run in development mode**

   ```bash
   bun run tauri dev
   ```

   This starts the Vite dev server on `http://localhost:1420` and launches the native Tauri window.

4. **Build for production**

   ```bash
   bun run tauri build
   ```

   The compiled binary and platform installers will be generated under `src-tauri/target/release/bundle/`.

## Sponsor & Support

If `You-Block` improves your YouTube experience and you'd like to support ongoing development and maintenance:

- **GitHub Sponsors:** [Sponsor on GitHub](https://github.com/sponsors/jpdoshi)
- **Buy Me a Coffee:** [Support the project](https://ko-fi.com/jpdoshi)

You can also support the open-source projects that make this app possible:
- [SponsorBlock](https://sponsor.ajay.app/)
- [DeArrow](https://dearrow.ajay.app/)
- [Return YouTube Dislike](https://returnyoutubedislike.com/)
- [adblock-rust](https://github.com/brave/adblock-rust)

## License

This project is licensed under the terms of the repository's license. See `LICENSE` for details.
