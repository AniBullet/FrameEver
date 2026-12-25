# Edit

An edit is a change to the project's configuration. Read it, patch only what changes, and check.

```sh
frameever project inspect <path.ever> --json
frameever project config patch <path.ever> --patch-json <json> --json
```

- `inspect` gives `clips` (each recorded clip with its length), `chapterMarks`, the edited length `durationSecs`, and the current `config`.
- A patch merges objects. An array replaces the whole array, so send every item that should remain. `null` resets a field.
- To edit a video, audio or image file, run `frameever recordings import <file> --json` and edit the project it returns.
- `error` code `openInEditor`: the user has the project open. Ask them to close it, then retry.

Work in this order: cut, then captions and zooms, then text and pictures. Cutting later leaves the others at their old times.

## Cut, reorder, speed

One entry per kept piece, in playing order. `start` and `end` are seconds of the recorded clip.

```json
{"timeline": {"segments": [
  {"recordingSegment": 0, "start": 2.0, "end": 9.5, "timescale": 1.0},
  {"recordingSegment": 0, "start": 15.0, "end": 40.0, "timescale": 2.0, "speedAudioMode": "maintainPitch"}
]}}
```

`timescale` 2 plays twice as fast. `speedAudioMode` is `mute`, `maintainPitch` or `matchSpeed`.

A transition into the clip at `segmentIndex` (from 1):

```json
{"timeline": {"transitions": [{"segmentIndex": 1, "type": "cross-fade", "duration": 0.5}]}}
```

`type` is `cross-fade` or `fade-through-black`.

Everything below is placed in seconds of the edited video, and positions run from 0 to 1 across the finished frame, from the top left.

## Zoom

```sh
frameever project auto-zoom <path.ever> --json
```

This zooms in on the recorded clicks. A new recording exported without opening the editor has no zooms until you run it. By hand:

```json
{"timeline": {"zoomSegments": [
  {"start": 3.0, "end": 6.0, "amount": 2.0, "mode": "auto"},
  {"start": 10.0, "end": 13.0, "amount": 1.8, "mode": {"manual": {"x": 0.25, "y": 0.4}}}
]}}
```

`auto` follows the pointer.

## Text

```json
{"timeline": {"textSegments": [
  {"start": 0.0, "end": 3.0, "content": "Hello", "center": {"x": 0.5, "y": 0.2}, "fontSize": 64.0, "color": "#ffffff", "animationIn": "slideUp", "animationOut": "fade"}
]}}
```

Animations: `none`, `fade`, `slideUp`, `slideDown`, `slideLeft`, `slideRight`, `pop`, `zoom`, `bounce`, `wipe`, `words`, `letters`, `tracking`, `typewriter`. `"layout": "fullscreen"` makes a title card; `splitLeft` and `splitRight` put the text beside the recording. `backgroundColor` with `backgroundStyle` `box`, `pill` or `highlight` puts a shape behind it.

## Arrows and shapes

```json
{"timeline": {"shapeSegments": [
  {"start": 4.0, "end": 7.0, "kind": "arrow", "from": {"x": 0.3, "y": 0.7}, "to": {"x": 0.5, "y": 0.5}, "strokeColor": "#ff3b30", "strokeWidth": 6.0, "animationIn": "draw"}
]}}
```

`kind`: `arrow`, `line`, `rectangle`, `ellipse`, `highlight`, `badge` (with `number`).

## Hide or point out a place

```json
{"timeline": {"maskSegments": [
  {"start": 0.0, "end": 5.0, "maskType": "sensitive", "center": {"x": 0.8, "y": 0.1}, "size": {"x": 0.3, "y": 0.1}},
  {"start": 6.0, "end": 9.0, "maskType": "highlight", "center": {"x": 0.5, "y": 0.5}, "size": {"x": 0.4, "y": 0.3}, "darkness": 0.6}
]}}
```

`sensitive` hides what is inside. `highlight` darkens what is outside. After hiding something private, ask the user to check the export: only they can see whether it is covered the whole time.

## Music and pictures

```sh
frameever project add <path.ever> --music <file> --json
frameever project add <path.ever> --library-music <name> --json
frameever project add <path.ever> --image <file> --start 4 --end 8 --json
```

The file is copied into the project. An unknown library name lists the names. Adjust afterwards in `timeline.audioSegments` (`volumeDb`, `fadeIn`, `fadeOut`) or `timeline.imageSegments` (`center`, `size`, `opacity`, `rotation`); patch the whole array back. Music under speech sits well near -18 dB.

## Camera and screen layout

```json
{"timeline": {"sceneSegments": [{"start": 0.0, "end": 4.0, "mode": "cameraOnly"}]}}
```

`mode`: `default`, `cameraOnly`, `hideCamera`, `splitScreen`, `floating`.
