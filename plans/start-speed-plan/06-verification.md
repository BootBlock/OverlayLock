# 06 Verification

> **Status: not started.**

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

- [ ] Every step is done and its result is in this file.
- [ ] Every status line and the table in `00-overview.md` are true.
- [ ] The scratch builds and the worktree are deleted.
- [ ] The folder is filed as `plans/_complete/README.md` says. A live check that nobody could do keeps it in `_incomplete`.
