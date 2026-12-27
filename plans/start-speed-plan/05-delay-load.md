# 05 Load at first use what the cover does not need

> **Status: not started.**

Repo: `P:\Source\Rust\OverlayLock`. Prerequisites: 04.

## Touch points

| File | Change |
|---|---|
| `build.rs` | `cargo:rustc-link-lib=delayimp`, and `cargo:rustc-link-arg-bins=/DELAYLOAD:<dll>` for each library below, on MSVC targets |
| `xtask/src/dist.rs` | Its checks of a finished executable also check the two import tables |

Libraries: `dwrite.dll`, `wtsapi32.dll`, `dwmapi.dll`, `bcrypt.dll`, `oleaut32.dll`. Read the real import table after stage 04
and correct this list from it. Never delay `kernel32`, `ntdll`, `user32`, `gdi32` or `bcryptprimitives` (the standard
library uses it for its hash keys): the start needs them all before the cover.

## Grounding

- The `windows` crate links with `raw-dylib`. The audit linked an x64 build with these options, and the libraries moved to the
  delay-load table. **x86 and ARM64 were not tried.** x86 import names are decorated, so check that target first.
- If one target cannot link this way, apply the options to the targets that can, and record it here.
- All five libraries are part of every supported Windows version. A missing one would now fail at the first call and not
  at launch, which cannot happen on a supported system.
- `--password-hash` loads `bcrypt.dll` on the match thread before the cover. That is correct: the lock needs it.
- `wtsapi32` and `dwmapi` now load on the window thread after the focus step. Check that `started` is not later by more than the
  noise.

## Done when

- [ ] All three release targets link, and `cargo xtask dist` checks that the five libraries are delayed and not imported.
- [ ] `main` starts earlier than in the build of stage 04 (audit: -2.0 ms [-2.7, -1.0], with `d2d1` also delayed). Record the
      figure. If the interval includes zero after stage 04 removed `d2d1`, keep the change, because the owner asked for lazy
      loading, and say so here.
- [ ] A lock with `--message`, one with `--password-hash`, and `--make-hash` all work on x64 and x86.
- [ ] The four checks in `CLAUDE.md` pass, and the process tests pass through `--run`.
