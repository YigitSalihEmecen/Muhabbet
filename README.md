# Muhabbet

A small, native chat + voice/video app for a group of friends. macOS client in Rust on
[rune](https://github.com/anomalyco/rune) (GPU UI), media over a self-hosted [LiveKit](https://livekit.io) SFU.

- Text channels with files, links and images
- Voice rooms, camera, screenshare with chosen resolution/fps (ScreenCaptureKit → VideoToolbox H.264, zero-copy)
- Music share: one app's audio only, joined as a separate `music-bot` participant
- Light / dark mode, mic and speaker selection

## Layout

- `client/` — macOS app (`client/bundle.sh` builds, signs ad-hoc, installs to /Applications and zips to `dist/`)
- `server/` — API + WebSocket server (axum, SQLite, argon2), mints LiveKit tokens
- `server/deploy/` — example LiveKit config, env file and systemd user units

## Build the client

```bash
echo "http://<server>:7700" > .muhabbet-server   # baked in as the default server
client/bundle.sh
```

## Run the server

1. Put `livekit-server` and the built `muhabbet-server` in `~/muhabbet/bin/`.
2. Copy `server/deploy/env.example` → `~/muhabbet/env` and `livekit.example.yaml` → `~/muhabbet/livekit.yaml`, fill in a key/secret pair and an invite code.
3. Install the two units from `server/deploy/` into `~/.config/systemd/user/`, then `systemctl --user enable --now muhabbet-livekit muhabbet-server`.

`server/deploy.sh` rebuilds and restarts the server on the host over ssh (`HOST=<ssh host>`).
