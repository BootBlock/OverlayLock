# 01 The start-time command

> **Status: done 2026-12-27.**

Repo: `P:\Source\Rust\OverlayLock`. Prerequisites: none. Locked: ST5, ST6, ST7. Closes #39.

`measure.py` (deleted at the end of this stage) worked, but it was a plan tool in another language. Port it to `cargo xtask start-time`, so
that the measurement stays when the plan is filed.

## Touch points

| File | Change |
|---|---|
| `xtask/src/start_time.rs` | New: the command |
| `xtask/src/main.rs` | The module, the match arm, the usage text |
| `xtask/Cargo.toml` | The `windows` features for `CreateDesktopW`, `CreateProcessW` and `CreateFileW` |
| `src/probe.rs` | The module documentation names the command |
| `src/app.rs` | The documentation of `App::start` states which steps come before the cover, and why |
| `plans/start-speed-plan/measure.py` | Deleted at the end of the stage |

## What to build

- `cargo xtask start-time [--rounds N] [--against <exe>] [-- <lock options>]`. It builds the working tree with
  `--release --features startup-probes`, and compares it with `<exe>` (an earlier probe build) if
  given, else with itself, which shows the noise.
- `cargo xtask start-time --run <command>` runs one command on a private desktop, prints its output and returns
  its exit code. The process tests need it (ST7).
- Keep the behaviour of `measure.py`: a private desktop, no inherited console output, two warm-up rounds, a random
  order in each round, the median and the 90th percentile of each mark, and the median paired
  difference with a 95 % bootstrap interval. End a started lock when its line arrives. Every lock
  has `--timeout 20s`.
- Close the desktop, the handles and the process on every path, a failed one included.
- No new crate. A small linear congruential generator with a fixed seed is enough for the shuffles and the bootstrap.
- Unit-test the parsing of the `startup` line, the median and the paired difference.
- Do not fail CI on a time: a shared runner gives false failures. CI already lints the probe build.

## Done when

- [x] The command and `measure.py` agree on one pair of builds, within the noise.
- [x] A build against itself gives an interval that includes zero.
- [x] A probe build of `f534ceb` plus the probes is kept in scratch as `before.exe`, for every later stage.
- [x] The four checks in `CLAUDE.md` pass. `cargo test` ran through `--run`.
- [x] `measure.py` is deleted, and no other file in the plan names it as the tool to use.

## Result (2026-12-27)

- `xtask/src/start_time.rs` is the command and `xtask/src/desktop.rs` the private desktop. `xtask/src/cargo.rs` holds the
  build that `dist` and `start-time` share. A pipe replaces the output file, so `CreateFileW` was not needed.
- Both tools on `before.exe` against the working tree, 15 starts each, in a very busy machine: `covered` +3.63 ms
  [-3.71, +22.17] with the command, -4.10 ms [-23.76, +13.76] with `measure.py`. The medians were 61.5 and 60.5 ms.
- The working tree against itself, 60 starts: `covered` -3.58 ms [-13.64, +9.93], `painted` -5.23 ms [-20.14, +3.89]. Every
  interval includes zero. The machine was far busier than in the audit, so the noise was larger.
- `before.exe` is in `D:\OverlayLock-start-scratch`.
