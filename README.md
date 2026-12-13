<p align="center">
  <img src="assets/logo.png" alt="Stream Tube logo" width="96">
</p>

<h1 align="center">Stream Tube</h1>

<p align="center">
  A native Linux YouTube desktop client built with Rust, Rune, and libmpv.
</p>

Stream Tube plays YouTube video streams directly through libmpv in a Vulkan-rendered Rune interface. It stores subscriptions, history, playlists, and settings in a local SQLite database and requires no Google account.

> [!NOTE]
> Stream Tube targets Linux on x86_64 under Wayland or X11.

## Features

### Playback

- Plays streams directly through libmpv with optional VA-API and Vulkan hardware decoding.
- Lets you choose video resolutions up to 4K, prefer AV1, VP9, or H.264, and switch to audio-only mode.
- Includes global and per-channel playback speeds, A-B looping, frame stepping while paused, and seven aspect and crop modes.
- Renders styled captions, video chapters, seek-bar storyboard previews, Most Replayed heatmaps, and archived YouTube annotations.
- Provides five audio equalizer presets, loudness normalization, GPU ambient glow, and a live Stats for nerds overlay.
- Supports an always-on-top picture-in-picture window, an in-app miniplayer, and background playback.
- Opens the current video at its current timestamp in mpv, VLC, or the system default player.
- Solves YouTube JavaScript stream challenges using embedded QuickJS, Deno, or Node.js with `yt-dlp/ejs` scripts, and lets you choose between Auto, TV, visionOS, Android VR, and yt-dlp stream resolvers.

### Browsing and feeds

- Includes Home, Explore, Shorts, Subscriptions, Channels, Playlists, History, Search with suggestions and filters, and live chat on livestreams.
- Builds a local Home feed from your watch history, search history, and subscriptions when signed out.
- Supports multi-tab browsing with background tabs, navigation history, an incognito mode that pauses local recording and hides account sessions, and 15 interface languages.
- Integrates SponsorBlock with per-category actions, custom servers, private user IDs, and contributor stats.
- Integrates DeArrow titles and thumbnails and Return YouTube Dislike counts.
- Filters feeds by hiding Shorts, Explore, livestreams, upcoming premieres, members-only videos, watched videos, comments, related videos, descriptions, chapters, view counts, subscriber counts, channel avatars, keywords, or channels.

### Accounts, data, and downloads

- Signs in optionally with Google TV device codes for multiple accounts, subscription sync, Watch later, Liked videos, and watch-history sync.
- Connects optionally to a browser session or an imported `cookies.txt` file for a personalized YouTube Home feed and comment posting.
- Imports data from YouTube Takeout, NewPipe JSON, FreeTube databases, OPML, and Stream Tube backups, and exports backups or subscription CSV files.
- Downloads video, audio, and `.txt` or `.srt` transcripts via `yt-dlp` and `ffmpeg` with SponsorBlock chapters and filename templates, or falls back to built-in downloading for single-stream and audio formats.
- Exposes MPRIS media controls over D-Bus, optional minimize-to-tray support, `streamtube://` deep links, and a LAN Cast server for sending video links from other devices on your network.

## Installation

### Prebuilt packages

Download packages for Linux x86_64 from the [Releases](https://github.com/Avaneesh-Inamdar/Stream-Tube-Desktop/releases) page.

| Package | Notes |
| --- | --- |
| `.deb` | For Debian and Ubuntu. Depends on `libmpv2` or `libmpv1`, Vulkan, EGL, GBM, and Wayland or X11 libraries. |
| `.rpm` | For Fedora and RPM distributions. Requires `libmpv.so.2` or `libmpv.so.1`. |
| `.AppImage` | Bundles `libmpv.so.2` and runs directly after `chmod +x`. |
| `.tar.gz` | Portable archive with `install.sh` to install under `~/.local/bin` and register `streamtube://`. |

> [!TIP]
> For downloads above 360p and muxed MP4 exports, install `yt-dlp` and `ffmpeg` with your package manager, or fetch them from Settings under Downloads.

### Nix flake

Run or build directly from the repository with Nix flakes enabled.

```sh
nix run
```

The flake package bundles runtime libraries, `mpv-unwrapped`, `yt-dlp`, `ffmpeg-headless`, and `noto-fonts`.

## Building

Stream Tube requires Rust edition 2024 support, CMake, Clang, pkg-config, and Linux graphics and windowing development libraries.

On Ubuntu or Debian, install the build dependencies.

```sh
sudo apt-get install -y \
  build-essential pkg-config cmake clang \
  libfontconfig1-dev libfreetype-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libx11-dev libx11-xcb-dev libxcb1-dev libxcb-xkb-dev libvulkan-dev libegl-dev libgbm-dev \
  libssl-dev libzstd-dev
```

Build and run the test suite with Cargo.

```sh
cargo build --release --locked
cargo test --release --locked
```

If you use Nix, enter the development shell instead.

```sh
nix develop
cargo build --release --locked
```

## Browser integration

Install [`userscript/stream-tube.user.js`](userscript/stream-tube.user.js) in a userscript manager such as Violentmonkey or Tampermonkey. On YouTube, Mobile YouTube, and YouTube Music pages, the script adds an Open in Stream Tube button and binds `Alt+S` to send the current video, Short, channel, or playlist URL and playback timestamp to the app over `streamtube://`.

## Keyboard shortcuts

### Navigation and interface

| Shortcut | Action |
| --- | --- |
| `Ctrl+T` | Open a new tab |
| `Ctrl+W` | Close the current tab |
| `Ctrl+1` to `Ctrl+8`, `Ctrl+9` | Switch to tab 1 to 8, or the last tab |
| `Ctrl+Tab`, `Ctrl+Shift+Tab`, `Ctrl+PageUp`, `Ctrl+PageDown` | Cycle tabs |
| `Alt+Left`, `Alt+Right` | Go back or forward |
| `F5`, `Ctrl+R` | Reload the current page |
| `/`, `Ctrl+L`, `Ctrl+K` | Focus the search bar |
| `Ctrl++`, `Ctrl+-`, `Ctrl+0` | Increase, decrease, or reset UI scale |
| `Escape` | Close overlays, drawers, or fullscreen |

### Video playback

Letter shortcuts also work on the Russian keyboard layout.

| Shortcut | Action |
| --- | --- |
| `Space` | Tap to play or pause, hold for 2x speed |
| `K` | Play or pause |
| `J`, `L` | Seek back or forward 10 seconds |
| `Left`, `Right` | Seek by the configured arrow step |
| `Up`, `Down` | Change volume by 5%, or switch Shorts |
| `0` to `9` | Jump to 0% to 90% of the video |
| `Home`, `End` | Jump to the start or end |
| `Ctrl+Left`, `Ctrl+Right` | Previous or next chapter |
| `Shift+N`, `Shift+P` | Next or previous video in queue |
| `,`, `.` | Step one frame backward or forward while paused |
| `<`, `>` | Decrease or increase playback speed |
| `M` | Mute or unmute |
| `C` | Toggle captions |
| `A` | Toggle audio-only mode |
| `F`, `'` | Toggle fullscreen or windowed fullscreen |
| `T` | Toggle theater mode |
| `I`, `Shift+I` | Toggle picture-in-picture or Stats for nerds |
| `Z` | Cycle aspect ratio and crop mode |
| `Shift+A`, `Shift+B`, `Shift+X` | Set loop point A, set loop point B, or clear A-B loop |

## Configuration and storage

Stream Tube writes `settings.json` and `streamtube.db` to `~/.local/share/StreamTube` by default.

- Set `STREAMTUBE_DATA_DIR` to store settings and the SQLite database in another directory.
- Place an empty `portable.txt` file next to the executable to store data in a `Data` directory beside the binary.
- Set `STREAMTUBE_BACKEND` to `wayland` or `x11` to override display server selection. Under Auto mode, Stream Tube falls back to X11 if Wayland fails to draw a frame after 12 seconds.
