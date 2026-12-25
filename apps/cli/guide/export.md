# Export, find and tidy up

## Export

```sh
frameever export <path.ever> --output out.mp4 --json
```

| The user wants | Add |
|---|---|
| The best picture | `--quality maximum` |
| A small file to send | `--quality web`, or `--codec hevc`, which some players cannot open |
| A certain size or rate | `--resolution 1920x1080`, `--fps 30` |
| A GIF, or video with transparency | `--format gif`, `--format mov` |
| The sound alone | `--format mp3` or `--format wav` |
| Separate tracks for another editor | `--tracks all` with a folder as `--output` |

For a screenshot project, `--output` with a `.png` file writes the picture with its annotations.

`frameever export-preview <path.ever> --frame-time <seconds> --settings-json <json>` renders one frame.

`frameever compress <path.ever> --json` makes a smaller copy of an Instant recording beside the original.

## Find

```sh
frameever recordings list --json
frameever recordings list --screenshots --json
```

Newest first. A recording saved as a video file has no project to edit until `frameever recordings import <file> --json` makes one.

## Tidy up

```sh
frameever recordings rename <path> <name> --json
frameever recordings delete <path> --json
```

`delete` moves it to the Recycle Bin. Delete only what the user named.

## Show it to the user

```sh
frameever open <path.ever> --json
```

This opens it on their screen, in the editor. Some work is easier there: tell the user, and open it for them.

## Annotate a screenshot

Patch `annotations` of the screenshot project, in pixels of the picture:

```json
{"annotations": [{"id": "a1", "type": "rectangle", "x": 100.0, "y": 80.0, "width": 300.0, "height": 120.0, "strokeColor": "#ff3b30", "strokeWidth": 4.0, "fillColor": "transparent", "opacity": 1.0, "rotation": 0.0, "text": null}]}
```

`type`: `arrow`, `line`, `rectangle`, `circle`, `text` (with `text`), `mask` (with `maskType` `blur` or `pixelate`), `highlighter`, `step` (with `number`), `spotlight`.
