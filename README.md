# Muhabbet

A small, native chat, voice and video app for a group of friends. It runs on Apple Silicon Macs,
talks to a server you host yourself, and is built to stay out of the way of everything else on
your machine.

**[Download the latest build](https://github.com/YigitSalihEmecen/Muhabbet/releases/latest)** (macOS 14+, M2 or newer)

![Chat in dark mode](docs/chat-dark.png)

| Light | Settings |
|---|---|
| ![Chat in light mode](docs/chat-light.png) | ![Settings](docs/settings-dark.png) |

## What it does

- **Chat** with files, links and images, typing indicators, message history paging, and deleting your own messages.
- **Voice rooms** with RNNoise noise suppression on your Mac, Opus with DTX and RED, and automatic rejoin when a call drops.
- **Camera and screen share** in hardware HEVC (H.264 fallback), with the resolution and frame rate you pick. Cameras stay visible while you watch a stream, also in fullscreen, where the streamer's camera floats as a picture-in-picture you can drag to any corner.
- **Draw on a shared screen**: viewers sketch over a stream and the streamer sees the strokes live on their own display.
- **Music share**: one app's audio only, joined as a separate `music-bot` with a per-listener volume.
- **Low data mode** for weak connections: camera, screen and voice at a fraction of the usual bitrate.
- **Performance tab** showing the app's memory, CPU, GPU and network use live.
- Light and dark appearance, a colour of your own, mic and speaker selection.

## Light on resources

- A resting window draws no frames at all.
- Video from people you cannot see is not received: nothing arrives while the window is hidden or covered, and in fullscreen only the tiles on screen are requested.
- All video tiles share one redraw pacer, so two cameras do not redraw the window twice as often.
- Chat images are decoded at the size they are shown.
- The server keeps a bounded queue per connection, so one stalled client cannot grow its memory.

## Reliable by default

- The client notices a dead connection within seconds, reconnects with backoff and fetches what it missed.
- Messages are retried through short outages and never posted twice.
- The server checks its database on start, restores the newest good daily backup if it is corrupt, writes uploads atomically and shuts down cleanly.

## Install

1. Download `Muhabbet-mac.zip` from [Releases](https://github.com/YigitSalihEmecen/Muhabbet/releases/latest) and move `Muhabbet.app` to Applications.
2. The app is signed with a self-signed certificate, not notarized: the first time, right-click it and choose **Open**.
3. On the sign-in screen open **Server settings** and enter your server's address, then register with your group's invite code.

You need a server of your own; see below.

## Layout

- `client/` is the macOS app, in Rust on [rune](https://github.com/anomalyco/rune) (GPU UI) with the [LiveKit](https://livekit.io) Rust SDK.
- `server/` is the API and WebSocket server (axum, SQLite, argon2). It mints LiveKit tokens.
- `server/deploy/` has an example LiveKit config, env file and systemd user units.
- `vendor/webrtc-sys/` is a lightly patched copy that lets the app filter microphone audio before WebRTC sees it.

## Build the client

```bash
echo "http://<server>:7700" > .muhabbet-server   # optional: baked in as the default server
client/bundle.sh
```

`client/bundle.sh` builds, signs, installs to /Applications and zips to `dist/`. `PUBLIC=1 client/bundle.sh --no-install`
makes a build with no default server. Builds target Apple M2 and newer.

## Run the server

1. Put `livekit-server` and the built `muhabbet-server` in `~/muhabbet/bin/`.
2. Copy `server/deploy/env.example` to `~/muhabbet/env` and `livekit.example.yaml` to `~/muhabbet/livekit.yaml`, then fill in a key and secret pair and an invite code.
3. Install the two units from `server/deploy/` into `~/.config/systemd/user/`, then run `systemctl --user enable --now muhabbet-livekit muhabbet-server`.

`server/deploy.sh` rebuilds and restarts the server on the host over ssh (`HOST=<ssh host>`). Data lives in
`DATA_DIR`: the database, uploaded files, and `backups/` with one snapshot a day for the last week.
