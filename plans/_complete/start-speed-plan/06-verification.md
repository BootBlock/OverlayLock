# 06 Verification

> **Status: done 2026-12-27.**

Repo: `P:\Source\Rust\OverlayLock`. Prerequisites: 01 to 05. Locked: all.

## Steps

1. **Whole-plan proof.** `cargo xtask start-time --rounds 40 --against before.exe` for: a plain start, `--message Locked`,
   `--block-keys --block-mouse`, `--password-hash`, and `--monitors cursor`. Record the median, the 90th percentile and the interval of
   `covered`, `painted` and `focus` for each. Take `machine:quiet` for the timed minutes.
2. **The shipped program has no probe.** Build without the feature. The executable must not contain the text
   `GetSystemTimePreciseAsFileTime`, and a lock must write nothing to standard output.
3. **All the checks** of `CLAUDE.md`, the probe build's clippy and tests, `cargo xtask dist`, and the ignored hook tests. The
   hook tests send real input, so run them only with the owner's agreement.
4. **Live checks, with the owner at the desktop**, each with `--timeout 60s` or less:
   - Start from a Stream Deck button while another program has the focus. The password must work at once with no click.
   - The same from a shortcut and from a terminal.
   - Several monitors go dark together, and the message is there with no visible delay.
   - An input method editor, if one is installed: no worse than before (#30 stays open).
5. **Documents.** The OL2, OL8 and OL10 amendments are in the rewrite plan. The README names nothing that changed. The vault
   note on the locked decisions is still true.
6. **Review.** `auto-review` at `medium`. Correct what it finds.
7. **Issues.** Close #24, #25, #26, #38 and #39 with their figures. Comment on #23 (part done) and tick the list in #44.
8. **Record** the faster start and the faster message with `gambit_record_change`.

## Done when

- [x] Every step is done and its result is in this file.
- [x] Every status line and the table in `00-overview.md` are true.
- [x] The scratch builds and the worktree are deleted.
- [x] The folder is filed as `plans/_complete/README.md` says. A live check that nobody could do keeps it in `_incomplete`.

## Result (2026-12-27)

Step 1, against `before.exe`: 40 starts of each build for each kind of start, on a private desktop with two monitors. Each cell has
the medians before and after, the 90th percentiles before and after, and the median paired difference with its 95 %
interval, in ms since Windows created the process.

| Start | `covered` | `painted` (last) | `focus` |
|---|---|---|---|
| Plain | 29.11 → 16.89, p90 35.98 → 20.23, -12.18 [-13.29, -11.48] | 33.21 → 31.96, p90 40.78 → 43.67, -0.67 [-2.06, +0.23] | 30.21 → 28.31, p90 38.06 → 40.61, -1.47 [-2.95, -0.23] |
| `--message Locked` | 26.56 → 14.56, p90 30.30 → 16.61, -11.64 [-12.67, -10.76] | 348.60 → 19.02, p90 359.77 → 21.14, -329.22 [-331.35, -327.00] | 27.55 → 29.25, p90 31.32 → 33.77, +2.19 [+1.09, +2.85] |
| `--block-keys --block-mouse` | 26.96 → 15.91, p90 34.63 → 19.56, -11.03 [-12.56, -10.15] | 30.91 → 30.64, p90 38.95 → 38.10, +0.97 [-1.32, +2.40] | 28.39 → 27.20, p90 36.43 → 33.45, -0.49 [-2.35, +0.79] |
| `--password-hash` | 31.45 → 18.26, p90 39.78 → 23.18, -13.32 [-14.71, -11.76] | 36.17 → 36.24, p90 44.00 → 40.52, +0.20 [-2.03, +1.37] | 32.71 → 32.55, p90 41.41 → 37.05, -1.34 [-2.84, +0.38] |
| `--monitors cursor` | 27.94 → 15.83, p90 34.07 → 20.36, -12.30 [-13.40, -11.12] | 31.28 → 31.34, p90 37.74 → 37.38, +0.23 [-1.10, +2.29] | 28.85 → 27.55, p90 34.23 → 33.74, -0.58 [-2.13, +0.72] |

- An interval that includes zero is no proved change. That is so for `painted` in every start with no message (the paint of a plain
  cover changes nothing on the screen) and for `focus` with the block options, the hash and one monitor.
- With `--message` the focus is 2.2 ms later, because the text comes first. ST2 allows about 3 ms.
- A first run held `machine:quiet`, but the machine was not quiet: its times were three to five times these. The table is
  from a second run without that key. In the first run `covered` was earlier in the four kinds of start that completed too.
- In that first run one start with `--message` ended with no timing line, as one start of `before.exe` did in stage 04. The
  cause is not proved. 362 more starts of both builds had no such end, and the Windows event log has no crash. A
  second lock that runs at the same moment gives the same picture. `start-time` now names the exit code.

The other steps:

- Step 2: the release executable does not contain `GetSystemTimePreciseAsFileTime` (the probe build does), and a lock wrote
  nothing to standard output.
- Step 3: the four checks, the Clippy run of the probe build and `cargo xtask dist` for the three targets passed. The owner allowed the
  tests that send real input: the 8 hook tests passed, and the focus test of #23 passed 3 times. With the old order of
  the two attempts the focus test fails: `the focus step waited`.
- Step 4, by the owner with `--message` and `--timeout 60s`: a Stream Deck button and a terminal passed. The monitors go dark together, and the
  message is there with no visible delay. The owner then
  asked for the other two to be run without them:
  - Shortcut: a script started a real `.lnk` through Explorer 3 times while another window had the focus. Each time the lock came
    to the front, `go` unlocked it at once with no click, and no key reached the other window.
  - Input method editor: none is installed on this PC, so the check does not apply. An attempt to switch on the Japanese editor
    of Windows did not work without its language pack: in a control window it converted nothing. With the
    Japanese layout active, the old and the new build both unlocked. **No lock was tested with an editor that converts.**
- Step 5: the amendments are in, the README names nothing that changed, and the vault note is still true.
- Step 6: four lanes. Five small faults in comments, plan text and one Cargo feature were corrected. No bug was found.
