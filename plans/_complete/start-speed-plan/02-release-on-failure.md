# 02 Release everything when the start fails

> **Status: done 2026-12-27.**

Repo: `P:\Source\Rust\OverlayLock`. Prerequisites: 01. Locked: ST4. Closes #24. Read the whole issue first.

`main::lock` calls `failure()` when `App::start` fails, with the hooks installed and the overlays up. The message
box then opens behind the overlays. Stage 04 adds one more late step that can fail, so fix this first.

## Touch points

| File | Change |
|---|---|
| `src/app.rs` | `release_guards()` (session watch, z-order guard, hooks) and `release()` (those, the match thread, the overlays). `yield_lock` uses the first. `teardown` becomes `release()` and `PostQuitMessage` |
| `src/app.rs` | `start` calls `release()` when a step fails, then returns the error |
| `src/main.rs` | The error path of `message_loop` releases before it reports, and the controller is destroyed |

## Rules

- `release()` must not post a quit message: a queued `WM_QUIT` closes the message box at once (measured in #24).
- Keep the present order of release, and hold no `RefCell` borrow across a Win32 call.
- `release()` runs at most once (`torn_down`), and `keep_in_front` and `reconcile` do nothing after it.
- Add a test seam for a failure after the cover. Make it a `#[cfg(test)]` or feature-gated injection, never a
  hidden option of the shipped program.

## Done when

- [x] A test injects a failure after the overlays show, and finds no overlay and no hook when the error is reported. It
      fails on the old code.
- [x] `cargo xtask start-time --against before.exe` shows no loss.
- [x] The four checks in `CLAUDE.md` pass.

## Result (2026-12-27)

- `start` releases on a failure, and `finish` does the same for the message loop, before `main` reports. The test adds a
  failing last step through `App::test_step` (at `TestPoint::End`), which exists only in a test build. Without the release it fails:
  `no overlay is left`.
- Against `before.exe`, 100 starts: `covered` -1.15 ms [-2.39, +0.51], `focus` -1.18 ms [-2.30, +0.46]. Both intervals
  include zero: no loss and no gain.
