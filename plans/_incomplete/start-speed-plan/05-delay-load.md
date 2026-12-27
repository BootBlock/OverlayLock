# 05 Load at first use what the cover does not need

> **Status: done 2026-12-27.**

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

- [x] All three release targets link, and `cargo xtask dist` checks that the five libraries are delayed and not imported.
- [x] `main` starts earlier than in the build of stage 04 (audit: -2.0 ms [-2.7, -1.0], with `d2d1` also delayed). Record the
      figure. If the interval includes zero after stage 04 removed `d2d1`, keep the change, because the owner asked for lazy
      loading, and say so here.
- [x] A lock with `--message`, one with `--password-hash`, and `--make-hash` all work on x64 and x86.
- [x] The four checks in `CLAUDE.md` pass, and the process tests pass through `--run`.

## Result (2026-12-27)

Median paired difference in ms against the build of stage 04, on a private desktop with two monitors:

| Mark | Plain start, 60 starts | `--message Locked`, 40 starts |
|---|---|---|
| `main` | -2.71 [-3.25, -2.22] | -2.33 [-3.20, -1.81] |
| `covered` | -2.10 [-2.76, -1.18] | -2.49 [-3.49, -1.51] |
| `painted` | +0.47 [-0.75, +1.80], no proved change | -2.59 [-4.06, -0.81] |
| `focus` | -0.54 [-1.67, +0.50], no proved change | -0.68 [-1.66, +0.83], no proved change |
| `started` | +0.36 [-0.68, +1.78], no proved change | +0.51 [-0.81, +2.57], no proved change |

- x86, x64 and ARM64 all link this way. The x86 names need nothing special.
- The import table after stage 04 gave two more libraries for the list: `combase.dll` and
  `api-ms-win-core-winrt-error-l1-1-0.dll`, which is a part of it. The list is `DELAYED_LIBRARIES` in `release_targets.rs`.
- The linker option is `delayimp.lib` for the program only (`rustc-link-arg-bins`), so no test program needs it.
- `cargo xtask dist` reads the two tables of every executable that it builds (`xtask/src/imports.rs`) and stops if one of the
  seven is imported, or if nothing uses it any more. `cargo xtask dist --zip` passed for the three targets.
- On x64 and x86, in release builds: a `--message` lock ended at its `--timeout` with exit code 0, and the process tests of
  `--password-hash` and `--make-hash` pass. ARM64 was linked and checked but not run, because this PC cannot run it.
