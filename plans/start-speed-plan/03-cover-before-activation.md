# 03 Cover every monitor before the first activation

> **Status: not started.**

Repo: `P:\Source\Rust\OverlayLock`. Prerequisites: 02. Locked: ST1, ST2.

## Why

`reconcile(true)` shows the cursor monitor's overlay with `SW_SHOW`. In that call the message order is
`WM_SHOWWINDOW`, `WM_ACTIVATEAPP`, `WM_NCACTIVATE`, `WM_ACTIVATE`, then `WM_IME_SETCONTEXT` about 6 ms later,
`WM_SETFOCUS`, and only then `WM_ERASEBKGND`. The first activation in a process loads the input-method code, and the
screen stays uncovered meanwhile. With `SW_SHOWNOACTIVATE` the erase follows the show at once.

## Touch points

| File | Change |
|---|---|
| `src/app.rs`, `reconcile` | Create every new overlay first, then show each one with `SW_SHOWNOACTIVATE`, the cursor monitor's first. Drop the `activate` parameter |
| `src/app.rs`, `take_focus` | Unchanged in its rules: it is now the only step that activates at start |
| `src/focus.rs` | Try `SetForegroundWindow` without the attach first. Attach only if no overlay is in the foreground afterwards |
| `plans/_complete/overlay-lock-rewrite-plan/00-overview.md` | OL10: a dated amendment, that the overlays show without activation and the focus step follows |

## Traps

- Today `SW_SHOW` itself often takes the foreground, so `take_focus` returns before it attaches its input to the
  foreground thread. Without the plain attempt first, **every** start would attach, and a foreground
  program that does not respond could freeze the lock (#23) far more often. The plain attempt is not optional.
- This is step 1 of the correction in #23, and it does not close #23. Say so on the issue.
- On the private desktop `SetForegroundWindow` alone did not activate, and the attach path then did. The live desktop must
  be checked by a person (stage 06).
- `reconcile` also runs for display changes. `Create` there must still show without activation, and the
  focus hand-over (OL10's exception) must not change.
- An overlay must be in `OverlaySet` before it is shown, because `ShowWindow` sends messages that read the set.
- Keep the marks: `created` and `shown` for each overlay, `covered` after the last one, `focus` after `take_focus`.

## Done when

- [ ] `covered` is about 8 ms earlier than in the build of stage 02 (audit: -8.5 ms [-10.0, -7.1]), for a plain start and
      for `--block-keys --block-mouse`. Record the figures here.
- [ ] `focus` is not later than before, within the noise.
- [ ] The process tests pass through `cargo xtask start-time --run`, and the four checks in `CLAUDE.md` pass.
