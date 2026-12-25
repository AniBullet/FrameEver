# Look and sound

Change these with `frameever project config patch <path.ever> --patch-json <json> --json`. They hold for the whole project. When the user likes a look, reuse it as a preset.

```sh
frameever presets list --json
frameever project apply-preset <path.ever> --name <preset> --json
frameever presets save <path.ever> --name <preset> --json
frameever presets default <preset> --json
```

`presets rename` and `presets delete` tidy them up. The default preset is what new recordings start with.

## Shape and background

```json
{"aspectRatio": "vertical", "background": {
  "source": {"type": "gradient", "from": [71, 133, 255], "to": [255, 102, 102], "angle": 90},
  "padding": 10.0, "rounding": 12.0
}}
```

- `aspectRatio`: `wide` (16:9), `vertical` (9:16), `square`, `classic` (4:3), `tall` (3:4), or `null` for the recording's own shape.
- `source` can also be `{"type": "color", "value": [255, 255, 255]}`. For a picture, run `frameever project add <path.ever> --background <file> --json`.
- `background.crop` cuts the recording, in its own pixels:

```json
{"background": {"crop": {"position": {"x": 0, "y": 60}, "size": {"x": 1920, "y": 1020}}}}
```

- A window frame around the recording: `style` is `none`, `macOS`, `windows`, `browser` or `macbook`.

```json
{"background": {"frame": {"style": "browser", "theme": "dark", "url": "example.com"}}}
```

## Camera

```json
{"camera": {"hide": false, "mirror": true, "position": {"x": "right", "y": "bottom"}, "size": 30.0, "rounding": 100.0, "backgroundBlur": {"mode": "light"}}}
```

`x` is `left`, `center` or `right`; `y` is `top` or `bottom`. `backgroundBlur.mode` is `off`, `light` or `heavy`. For a recording without a camera, `frameever project add <path.ever> --camera-picture <file> --json` shows a still picture there.

## Pointer

```json
{"cursor": {"hide": false, "size": 130, "hideWhenIdle": true, "clickSounds": true, "ripple": {"enabled": true}}}
```

`size` is a percentage. `ripple` draws a ring at each click.

## Key presses

```json
{"keyboard": {"settings": {"enabled": true, "position": "bottom-center", "size": 62}}}
```

They show only when the recording kept its input.

## Sound

```json
{"audio": {"mute": false, "improve": true, "isolation": "balanced", "micVolumeDb": 3.0, "systemVolumeDb": -6.0}}
```

`improve` cleans up the voice; `isolation` is `light`, `balanced` or `strong`.
