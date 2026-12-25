---
name: frameever
description: >-
  Record, edit and export screen recordings on this computer with FrameEver. Use when the user wants to
  record the screen, one window (also in the background while they work), an area, a camera or sound; take
  or annotate a screenshot; cut, speed up, zoom, caption, blur, add text, arrows or music to a recording;
  turn one into an MP4, GIF, MP3 or subtitles; find, rename, compress or delete recordings; or change
  FrameEver's settings or update it. Works without opening the app.
---

# FrameEver

Use the `frameever` command, not the app's window. If it is not found, tell the user to install it in
FrameEver under Settings > Advanced > Command line.

Find what the user wants, then read that one topic before you run anything else:

| The user wants to | Read |
|---|---|
| Record something, or take a screenshot | `frameever guide record` |
| Cut, zoom, add text, shapes, music, pictures, or hide something | `frameever guide edit` |
| Change the background, camera, pointer or sound, or reuse a look | `frameever guide look` |
| Get captions or a subtitle file | `frameever guide captions` |
| Get a file, or find, rename, compress or delete recordings | `frameever guide export` |
| Change a setting, update FrameEver, or fix a problem | `frameever guide settings` |

A request that spans several, such as "record this and send me a captioned GIF", takes them one at a time.
`frameever <command> --help` lists every flag. `frameever guide --json` is the full contract, only for writing a script.

Always:

- Add `--json`. Stdout is the result, stderr is diagnostics.
- Do not record or capture the screen unless the user asked for it.
- Each topic starts with the state of content protection, the user's choice. While it is on, do not open or
  read a recording, screenshot or subtitle file unless the user asks.
- Finish by telling the user where the file is.
