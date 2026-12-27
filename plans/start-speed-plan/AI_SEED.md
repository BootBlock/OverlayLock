# Start speed plan - AI seed

Paste the block below into a fresh agent session to execute this plan end to end.

---

```markdown
Execute the start speed plan for OverlayLock. The repository is `P:\Source\Rust\OverlayLock`, and the plan folder is `P:\Source\Rust\OverlayLock\plans\start-speed-plan\`. The aim is the shortest time from the launch to the covered screen, and to the text of `--message`, with everything else loaded as late as possible.

Read `CLAUDE.md`, then `00-overview.md` of the plan in full. The findings are measured: do not audit the start again. Decisions ST1 to ST7 are settled, and so is each rejected idea in the overview. I approve the amendments that the plan makes to OL2, OL8 and OL10 in `plans/_complete/overlay-lock-rewrite-plan/00-overview.md`, and no other change to OL1 to OL22. If a decision proves impossible, stop and say so.

Work in a git worktree of your own, on one lane, strictly in this order: 01 → 02 → 03 → 04 → 05 → 06. For each stage: read its file and the GitHub issues that it names; assign `BootBlock` to each issue before the first change; do the work; run its Done-when checks; tick the boxes; write the measured figures into the file; set its status line to `done <date>`; commit; and go on to the next stage. Land and push through the normal path when the work is finished and reviewed.

Watch-outs:
- All: a lock covers my screen and takes my keyboard. Start timed locks and `cargo test` only on a private desktop: `python plans/start-speed-plan/measure.py --run cargo test --workspace` until stage 01 replaces the script with `cargo xtask start-time`. Every lock has `--timeout 60s` or less.
- All: build probe builds with `cargo build --release --features startup-probes`. The probes stay in the code, and they stay off by default. No release turns them on. When you move a start step, keep or move its mark.
- All: compare builds in interleaved starts, and run the old build against itself first to see the noise. An interval that includes zero is not a gain, so say so.
- 01: keep a probe build of the code before stage 02 as `before.exe` in scratch. Every later stage compares with it.
- 02: this comes before 04, because 04 makes a step fail after the cover. `release()` must not post a quit message.
- 03: try `SetForegroundWindow` without the attach first. Without it, every start attaches to the foreground thread, and a program that does not respond can freeze the lock (#23).
- 04: `prototype_gdi_text.rs` proves the method and is not finished code. The stage lists what it lacks. The new text must look like the old text: compare them side by side.
- 04: Direct2D output is black in a capture from a private desktop. Draw the old side into a WIC bitmap target.
- 05: the delay-load link was tried on x64 only. Check x86 first.
- 06: the live checks need me at the desktop. Ask for all of them at one time, with the question panel. If I do not answer, record them as outstanding and finish the rest.

Other agent sessions work on this machine now. Take the Gambit keys (`gambit_coordination`, `gambit_acquire`) before a build, a test run or a measurement, and release them straight after. On a fault in code that you did not touch, wait and read it again before you change anything. Never end a process that you did not start. Leave edits that are not yours in the primary checkout alone.

Run the plan as far as you can without me. Do not ask permission between stages. If something blocks you, do all the work that does not depend on it first. Stop only for a decision that proves impossible, an account or secret that you do not have, or a judgement that is mine to make.

At the end, report a short table with `covered`, `painted` and `focus` before and after, for each kind of start. State plainly what is not finished or not verified. File the plan folder as `plans/_complete/README.md` says. Then ask every open question at one time.
```
