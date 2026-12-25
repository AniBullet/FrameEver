# Settings and FrameEver itself

## Settings

```sh
frameever settings list --json
frameever settings set <name> <value> --json
frameever settings reset <name> --json
```

- `list` gives each name with its value, its default, what it accepts and what it does. Find the setting there; do not guess a name.
- Settings hold for every later recording. For one recording, use the flags of `frameever record start` instead.
- What is not listed is the user's to change, such as content protection, the storage folder and which windows are left out of recordings. Open the page for them: `frameever open --settings <page> --json`.

## Update

```sh
frameever update --check --json
frameever update --json
```

- `update` downloads, installs and restarts FrameEver by itself. The user does not have to click anything.
- After `installing`, wait a minute without running `frameever`, then confirm with `frameever version --json`.
- `error` code `busy` means a recording or export is running. Retry when it ends.

## Automations

`frameever automations list --json` shows the rules that run after recordings and screenshots. The user writes them in FrameEver: `frameever open --settings automations --json`.

## When something fails

`frameever doctor --json` checks what recording needs. `unreachable` means the app did not start or answer: ask the user to open FrameEver, then retry.
