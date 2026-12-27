# Start speed plan

> **Status: incomplete, with two live checks left.** Everything shipped to `main` on 2026-12-27. Left: a start from a
> desktop shortcut, and typing in a lock with an input method editor installed. Both need the owner at the desktop. Authored 2026-12-27 from a measured audit of the start at commit
> `f534ceb`. The probes that the plan measures with (`src/probe.rs`) landed with the plan. Filing
> rules: `plans/_complete/README.md`.

## What this adds

A shorter time from the launch to the covered screen, and with `--message` a much shorter time to the
text. Everything the first frame does not need runs after it. The audit's prototype of stages 03 to
05 together measured:

| Moment (median, ms since Windows created the process) | Now | Prototype |
|---|---|---|
| Every monitor covered, `--message` | 30.6 | 19.3 |
| Text on every monitor | 269.9 | 23.7 |
| Keyboard focus step done | 31.3 | 34.6 (paired difference +2.9) |

Of the 19.3 ms, about 11.5 ms is Windows creating any process that uses `user32.dll` (measured with
an empty program), so the program's own part falls from about 19 ms to about 8 ms.

## How it was measured

Release builds, warm starts, on a private desktop, two monitors, Windows 11 build 26300, an RTX 4090
PC that other work kept busy. Builds ran in shuffled rounds. Each figure below is the median paired
difference with its 95 % bootstrap interval. A build against itself gave up to +1.7 ms [-0.6, +4.1],
so treat a gain under about 2 ms as unproved unless its interval excludes zero.

**Not measured:** a cold start, the first run of a new file (antivirus), the time from the window to
the glass (a private desktop is never composed), and focus against a real foreground program.

## Findings

| # | Finding | Measured gain | Stage |
|---|---|---|---|
| F1 | The first overlay is shown **with activation** (`SW_SHOW`, `src/app.rs`, `reconcile`). Windows activates before it erases. The first activation loads the input-method code between `WM_ACTIVATE` and `WM_SETFOCUS` (about 10 ms), and only then does `WM_ERASEBKGND` arrive. The other monitors wait too | First monitor -7.9 ms [-9.1, -6.6], all monitors -8.5 ms [-10.0, -7.1]; a second run gave -10.2 and -10.9 ms | 03 |
| F2 | The first `EndDraw` on a hardware Direct2D target starts the graphics driver (issue #25) | Software target: -194 ms [-218, -180]. No Direct2D at all: a further -30 ms [-36, -26] | 04 |
| F3 | The text waits for the message loop, so it also waits for activation, the z-order guard and the session watch | -17.2 ms [-18.7, -13.4] when painted before activation | 04 |
| F4 | `TextRenderer::new` runs before the cover, which does not need it (issue #38) | 1 to 1.1 ms | 04 |
| F5 | The loader maps `d2d1`, `dwrite`, `wtsapi32`, `dwmapi`, `bcrypt` and `oleaut32` before `main`. No plain start needs any of them before the cover | `main` starts -2.0 ms [-2.7, -1.0] earlier | 05 |
| F6 | Nothing repeatable measures the start (issue #39) | none by itself | 01 |

F4 and F5 are small. The owner asked on 2026-12-27 for everything to load as late as possible, which
overrides the 2 ms limit that `14-verification.md` of the rewrite plan used to refuse delay-loading.

## Rejected, with the measurement

- **`ImmDisableIME`**: all monitors were covered 13.3 ms earlier [-14.8, -10.2], against 10.9 ms for F1 in the
  same rounds. But a password that
  needs an input method editor could then never be typed (issue #30). F1 gets most of the gain with
  no loss.
- **GUI subsystem**: no gain (+1.2 ms [-1.6, +2.6]), and OL4 decides the console subsystem.
- **No Common Controls dependency in the manifest**: no gain (+0.9 ms [-0.8, +2.9]).
- **Create every window, then show them, by itself**: no gain (+1.8 ms [-3.1, +3.0]). Stage 03 does it only
  because activation must follow the last show.
- **Do not wait for the match thread or the hook thread**: the waits are 0.1 to 0.3 ms and about
  0.6 ms. Both report an error before the screen is covered, and the hooks must be in first.
- **Start the z-order guard and the session watch later**: they already run after the cover, and after
  stage 04 nothing visible waits for them.

## Locked decisions

- **ST1 Order of the start.** Hooks in, windows created, every window shown without activation, text made and
  painted, focus taken, then timers and watches. The hooks stay before the first show (OL11's
  ruling in `App::start`).
- **ST2 No behaviour is traded for speed**, except this: the focus step ends about 3 ms later. A key
  typed in the roughly 15 ms between the cover and the focus goes to the program that had the
  focus, as it does today in the milliseconds before the overlay is active. `--block-keys` has no
  such gap.
- **ST3 Text without Direct2D (amends OL8).** DirectWrite lays the text out and draws it into a GDI bitmap
  (`IDWriteBitmapRenderTarget`), which `BitBlt` copies to the window. Nothing touches the graphics
  card. The look must match the present one.
- **ST4 A failure after the cover releases everything first** (issue #24), then reports, with the same exit code
  as now. Stage 04 moves a step that can fail to after the cover, so stage 02 comes before it.
- **ST5 Probes stay, and stay off.** `src/probe.rs` compiles to nothing without the `startup-probes`
  feature. No release, default feature or test turns it on for the shipped program. A stage that
  moves a start step keeps or moves its mark.
- **ST6 Every stage proves its gain** with interleaved starts against the build before it, and records the
  figures in its file. A stage whose interval includes zero says so.
- **ST7 The user's screen is never used for timing.** Timed starts and the process tests run on a
  private desktop (`cargo xtask start-time`).

## Stage map

| № | File | Gist | Issues |
|---|---|---|---|
| 01 | `01-start-time-command.md` | `cargo xtask start-time`: times starts, and runs a command on a private desktop | #39 |
| 02 | `02-release-on-failure.md` | A failed start releases hooks and overlays before it reports | #24 |
| 03 | `03-cover-before-activation.md` | Show every overlay, then activate | part of #23 |
| 04 | `04-text-without-direct2d.md` | Text after the cover, before the focus, without Direct2D | #25, #26, #38 |
| 05 | `05-delay-load.md` | Load the libraries that the cover does not need at first use | |
| 06 | `06-verification.md` | Whole-plan proof, live checks, documents | |

## Parallelisation

One lane: 01 → 02 → 03 → 04 → 05 → 06. Stages 02, 03 and 04 all edit `src/app.rs` and must never overlap. Stage 05
depends on 04, which removes `d2d1.dll` from the imports.

## Reference list

- `src/main.rs` (`lock`, `message_loop`, `failure`), `src/app.rs` (`App::new`, `start`, `reconcile`, `take_focus`,
  `teardown`), `src/focus.rs`, `src/render.rs`, `src/overlay/window.rs` (`create`, `paint`, `repaint`, `paint_now`), `src/probe.rs`
- `build.rs`, `Cargo.toml`, `xtask/src/main.rs`, `xtask/src/dist.rs` (import checks)
- OL1 to OL22: `plans/_complete/overlay-lock-rewrite-plan/00-overview.md`
- Beside this file: `prototype_gdi_text.rs` (stage 04)
