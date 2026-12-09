# FrameEver

Local-only screen recorder and editor. User content stays on the machine: no accounts, telemetry, crash upload, or webhooks. Allowed network use is update checks and downloads from this repo's GitHub Releases, caption model downloads, and links the user opens. CLI and agent tools return control metadata only (paths, ids, status, durations, device names), never media, transcripts, screenshots, or file contents (ADR-0002).

Windows ships first. Keep `#[cfg(target_os = "macos")]` and `cfg(unix)` branches; macOS is built in CI and has not run on a real Mac (ADR-0008). The root workspace denies the clippy lints in its `Cargo.toml`. The GPUI workspace does not opt into that set.

Current state and the costs that showed up before: `docs/upstream-sync/HANDOFF.md`. Remaining work is the open issues on `AniBullet/FrameEver`.

## Guardrails

- Do not screenshot or record the owner's screen, and do not open, play, or copy a recording of it. `record start --screen` captures their display; run it only when they ask. `pnpm fe dev` uses the test profile under `apps/desktop-gpui/target/testdata/`. Do not pass `--real` unless they ask.
- Do not open pull requests, comment, or file issues on `CapSoftware/Cap`. Upstream is a read-only reference; port fixes by hand (ADR-0007). `git push` runs `pnpm fe privacy` through `.githooks/pre-push`. Do not pass `--no-verify`.
- No code comments (`//`, `/* */`, `///`, `//!`, `#`, JSDoc). A comment that restates a branch goes stale when the branch changes; put the reason in a doc or a name.
- New environment variables use the `FRAMEEVER_` prefix. Modules are snake_case.
- Commit subjects use `feat:`, `fix:`, `improve:`, `refactor:`, `chore:`, or `docs:`, in Chinese, and name the issue when there is one (`（#12）`).
- One ticket at a time. Ask the owner when a product decision or a missing requirement changes the scope. Prove a fix with a test that failed before the change. Anything visible is checked by the owner in the running app.
- After an edit: `pnpm fe fmt` and `pnpm fe test <filter>` (`--crate <package>` for a root-workspace crate). `pnpm fe test --all` and `pnpm fe lint` run once for a change landing on `main`, after review, and not while those files are still being edited.

Build, test, and package only with `pnpm fe` (`pnpm fe` lists the commands). When asked to build, package, or 打包, run `pnpm fe package`. When asked to release (发布), follow `BUILD.md` "发布新版本": write the CHANGELOG section first, then `pnpm fe release <version>`.

UI copy: `docs/copy-style.md`. Translations: `docs/i18n.md`. Visual rules: `docs/design/README.md`. Terms: `GLOSSARY.md`. Debugging: `docs/agents/debugging.md`.
