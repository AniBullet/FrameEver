---
name: frameever
description: >-
  Use FrameEver to record gameplay, a background window, a screen, a region, camera, microphone or
  app audio, and check the capture for dropped frames or silence. Also use for screenshots and
  annotations, trimming, speed, zoom, captions, blur, text, arrows, music, MP4, GIF, MP3 and subtitle
  exports, finding, renaming, compressing or deleting recordings, and FrameEver settings and updates.
---

# FrameEver

Use the `frameever` command. If it is not found, tell the user to install it in
FrameEver under Settings > Advanced > Command line.

Read the relevant topic first.

| The user wants to | Read |
|---|---|
| Record a game or window, check capture quality, record other sources or take a screenshot | `frameever guide record --json` |
| Cut, zoom, add text, shapes, music, pictures, or hide something | `frameever guide edit --json` |
| Change the background, camera, pointer or sound, or reuse a look | `frameever guide look --json` |
| Get captions or a subtitle file | `frameever guide captions --json` |
| Get a file, or find, rename, compress or delete recordings | `frameever guide export --json` |
| Change a setting, update FrameEver, or fix a problem | `frameever guide settings --json` |

Read each topic as needed for a multi-step task. Use `frameever <command> --help` for installed
options. Reserve `frameever guide --json` without a topic for scripts needing the full contract.

For gameplay, select the game's own window. Check the installed guide for title bar removal and
app-only audio. If a requested option is missing, explain the limitation. Ask before expanding
capture to the desktop or other apps' sounds. Check the stop result for early termination,
frame loss and app audio. Missing diagnostics mean unknown.

- Use `--json` for actions and status. Stdout is the result, stderr is diagnostics.
- Do not record or capture the screen unless the user asked for it.
- Each topic starts with the state of content protection, the user's choice. While it is on, do not open or
  read a recording, screenshot or subtitle file unless the user asks.
- Finish by telling the user where the file is.
