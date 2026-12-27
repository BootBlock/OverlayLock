# 02 Release everything when the start fails

> **Status: not started.**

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

- [ ] A test injects a failure after the overlays show, and finds no overlay and no hook when the error is reported. It
      fails on the old code.
- [ ] `cargo xtask start-time --against before.exe` shows no loss.
- [ ] The four checks in `CLAUDE.md` pass.
