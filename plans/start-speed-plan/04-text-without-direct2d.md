# 04 Draw the message after the cover, without Direct2D

> **Status: not started.**

Repo: `P:\Source\Rust\OverlayLock`. Prerequisites: 02, 03. Locked: ST1, ST3, ST4. Closes #25, #26 and #38.

## Why

The first `EndDraw` of a hardware target starts the graphics driver: about 240 ms. Issue #25 proposes a
software target, which still builds a software Direct3D device: about 30 ms. DirectWrite can draw the same
glyphs into a GDI bitmap in 2 to 3 ms for two monitors, with no device. The message is still text
that is painted only on `WM_PAINT`, so it needs nothing more.

## Touch points

| File | Change |
|---|---|
| `src/render.rs` | `TextRenderer` keeps the DirectWrite factory, the format, the rendering parameters and the colours. `paint` takes the `HDC` of `BeginPaint`. `WindowText`, the Direct2D factory and `resize` go |
| `src/overlay/window.rs` | `paint` passes the `HDC`. The lost-device path goes. `WM_SIZE` and `WM_DPICHANGED` only invalidate. `OverlayWindow` needs no text slot |
| `src/app.rs` | The renderer is a `OnceCell`, filled in `start` straight after the cover. Then invalidate each overlay and call `UpdateWindow`, before `take_focus` |
| `Cargo.toml` | Drop the Direct2D features and `windows-numerics` if nothing else in the program uses them (`xtask` has its own). Add `windows-core` at the version that `windows` uses |
| `.github/dependabot.yml` | Its comments and groups match the dependencies |
| `plans/_complete/overlay-lock-rewrite-plan/00-overview.md` | OL2 and OL8: dated amendments |

The reason for `windows-core` (OL2 asks for one): `#[implement(IDWriteTextRenderer)]` expands to paths in the crate
`windows_core`, which must be a direct dependency. It is already in the lock file, so nothing new is compiled.

## What the prototype lacks

`prototype_gdi_text.rs` beside this file compiled and gave the measured times. Before it ships:

1. Size the bitmap from `GetOverhangMetrics` and not from a fixed margin, and clip it to the client area. A long message at 400
   points is larger than the monitor.
2. Take both colours from `Colour::to_colorref`. The prototype rounds them down.
3. Use rendering parameters for the overlay's own monitor (`CreateMonitorRenderingParams`), and the same smoothing
   as the present text. `IDWriteBitmapRenderTarget1::SetTextAntialiasMode` chooses it.
4. Report an error of `Draw`. The unused `err` field goes.
5. Release each GDI object on every path.
6. Add a `// SAFETY:` comment to each `unsafe` block, and split the function.
7. Draw colour glyphs only if the present code does. It passes `D2D1_DRAW_TEXT_OPTIONS_NONE`, so emoji are in one colour now.

`WM_PAINT` erases with the class brush before the text is copied. Check that a repaint does not flicker.

## Failure

The renderer now fails after the cover. `start` returns the error, stage 02 releases the overlays and the hooks, and
the exit code stays 1. A paint that fails leaves the plain cover, as now.

## Done when

- [ ] The text of the old and the new build is compared side by side: Latin text, `\n`, a wrapped line, Arabic, Japanese, an
      emoji, 4 points and 400 points, 100 % and 150 % scale, light on dark and dark on light. Direct2D output
      cannot be captured on a private desktop (it came back black in the audit), so draw the old side into a WIC
      bitmap target, as `xtask/src/icon.rs` does. Keep the sheet, and name its full path in the report.
- [ ] The last `painted` with `--message` is within about 6 ms of `covered`, and about 240 ms earlier than in
      `before.exe` on a PC with a graphics card. Record the figures here. Take `machine:gpu` for this run.
- [ ] `covered` with `--message` equals `covered` without it, within the noise.
- [ ] `d2d1.dll` is not in the import table. Nothing loads `d3d11.dll` during a lock with `--message`.
- [ ] The tests in `src/app.rs` that expect the renderer from `App::new` are changed. A test proves that a plain
      lock never makes one.
- [ ] The four checks in `CLAUDE.md` pass, and the process tests pass through `--run`.
