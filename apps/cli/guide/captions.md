# Captions

```sh
frameever captions create <path.ever> --language zh --json
frameever captions export <path.ever> --output out.srt --json
```

- Speech is recognized on this computer. Cut the recording first, so the captions match the edit.
- The first run may download a caption model, which takes a few minutes. Leave out `--language` to follow the user's choice in FrameEver.
- `create` replaces the captions it made before and shows them in the video. `export` writes `.srt` or `.vtt`.
- `error` code `noSpeech`: nothing was said, or the recording has no sound.

Style, with `frameever project config patch <path.ever> --patch-json <json> --json`:

```json
{"captions": {"settings": {"enabled": true, "size": 46, "position": "bottom-center", "color": "#FFFFFF", "backgroundColor": "#1C1C1F", "backgroundOpacity": 86, "activeWordHighlight": true, "animation": "pop"}}}
```

`position` is `top` or `bottom` with `-left`, `-center` or `-right`. `animation` is `none`, `pop` or `bounce`. Set `enabled` to `false` to export without them.

To correct the wording, patch `timeline.captionSegments`. The text is there only while content protection is off. Otherwise open the project for the user with `frameever open <path.ever> --json`.
