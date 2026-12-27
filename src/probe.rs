//! Times the start, from the creation of the process to the painted overlays.
//!
//! Off unless the crate is built with the `startup-probes` feature, which no release turns on.
//! Without it every function here is empty, so the shipped program does no work for them. With it,
//! the program writes one line to standard output once the start is over: each mark with the
//! milliseconds since Windows created the process, in the order they happened, such as
//! `startup main=11.412 ... covered=22.031 ... painted=36.900`.
//!
//! `cargo xtask start-time` builds the program with the probes and times its starts. A probe build
//! is still a real lock: that command starts it on a private desktop, with `--timeout`.

#[cfg(feature = "startup-probes")]
pub use enabled::{mark, painted, started};

/// Notes that the start reached a step. A name may occur more than once.
#[cfg(not(feature = "startup-probes"))]
#[inline]
pub fn mark(_: &'static str) {}

/// Notes that an overlay finished a paint.
#[cfg(not(feature = "startup-probes"))]
#[inline]
pub fn painted(_: windows::Win32::Foundation::HWND) {}

/// Notes that `App::start` has returned.
#[cfg(not(feature = "startup-probes"))]
#[inline]
pub fn started(_: &crate::app::App) {}

#[cfg(feature = "startup-probes")]
mod enabled {
    use std::cell::RefCell;
    use std::fmt::Write;

    use windows::Win32::Foundation::{FILETIME, HWND};
    use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    use crate::app::App;

    thread_local! {
        /// The marks so far. Every probe runs on the UI thread.
        static TIMELINE: RefCell<Timeline> = RefCell::new(Timeline::default());
    }

    /// Notes that the start reached a step. A name may occur more than once.
    pub fn mark(name: &'static str) {
        let now = now();
        TIMELINE.with_borrow_mut(|timeline| timeline.marks.push((name, now)));
    }

    /// Notes that an overlay finished a paint.
    pub fn painted(hwnd: HWND) {
        mark("painted");
        report_when(|timeline| timeline.paint(hwnd.0 as usize));
    }

    /// Notes that `App::start` has returned.
    pub fn started(app: &App) {
        mark("started");
        let overlays = app.overlays().hwnds().len();
        report_when(|timeline| timeline.start(overlays));
    }

    /// Prints the timeline if `step` ends the start.
    fn report_when(step: impl FnOnce(&mut Timeline) -> bool) {
        let line = TIMELINE.with_borrow_mut(|timeline| {
            step(timeline).then(|| timeline.line(process_created().unwrap_or_default()))
        });
        if let Some(line) = line {
            println!("{line}");
        }
    }

    /// The marks of one start, in `FILETIME` units of 100 ns.
    #[derive(Default)]
    struct Timeline {
        marks: Vec<(&'static str, u64)>,
        /// The overlays that have painted, each once.
        painted: Vec<usize>,
        /// How many overlays there are, once `App::start` has returned.
        overlays: Option<usize>,
        reported: bool,
    }

    impl Timeline {
        /// Records a paint. Returns `true` if it ends the start; otherwise, `false`.
        fn paint(&mut self, overlay: usize) -> bool {
            if !self.painted.contains(&overlay) {
                self.painted.push(overlay);
            }
            self.over()
        }

        /// Records the end of `App::start`. Returns `true` if it ends the start; otherwise,
        /// `false`.
        fn start(&mut self, overlays: usize) -> bool {
            self.overlays = Some(overlays);
            self.over()
        }

        /// Returns `true` the first time that `App::start` has returned and every overlay has
        /// painted; otherwise, `false`.
        fn over(&mut self) -> bool {
            let over = !self.reported
                && self
                    .overlays
                    .is_some_and(|overlays| self.painted.len() >= overlays);
            self.reported |= over;
            over
        }

        /// Writes the marks as milliseconds since `created`.
        fn line(&self, created: u64) -> String {
            let mut line = String::from("startup");
            for &(name, at) in &self.marks {
                let microseconds = at.saturating_sub(created) / 10;
                let (whole, part) = (microseconds / 1_000, microseconds % 1_000);
                let _ = write!(line, " {name}={whole}.{part:03}");
            }
            line
        }
    }

    fn now() -> u64 {
        // SAFETY: plain query with no preconditions.
        ticks(unsafe { GetSystemTimePreciseAsFileTime() })
    }

    /// Gets the time at which Windows created this process.
    fn process_created() -> windows::core::Result<u64> {
        let mut created = FILETIME::default();
        let [mut exited, mut kernel, mut user] = [FILETIME::default(); 3];
        // SAFETY: the pseudo-handle needs no release, and all four out pointers are writable.
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &raw mut created,
                &raw mut exited,
                &raw mut kernel,
                &raw mut user,
            )
        }?;
        Ok(ticks(created))
    }

    fn ticks(time: FILETIME) -> u64 {
        (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
    }

    #[cfg(test)]
    mod tests {
        use super::Timeline;

        #[test]
        fn the_start_is_over_once_when_every_overlay_painted_after_start_returned() {
            let mut timeline = Timeline::default();
            assert!(!timeline.start(2));
            assert!(!timeline.paint(1));
            assert!(!timeline.paint(1), "a second paint of one overlay");
            assert!(timeline.paint(2));
            assert!(!timeline.paint(2), "only one report");
        }

        #[test]
        fn a_paint_before_start_returned_waits_for_it() {
            let mut timeline = Timeline::default();
            assert!(!timeline.paint(1));
            assert!(timeline.start(1));
        }

        #[test]
        fn the_line_gives_milliseconds_since_the_process_was_created() {
            let timeline = Timeline {
                marks: vec![("main", 114_120), ("painted", 1_369_007)],
                ..Timeline::default()
            };
            assert_eq!(timeline.line(0), "startup main=11.412 painted=136.900");
            assert_eq!(timeline.line(14_120), "startup main=10.000 painted=135.488");
        }
    }
}
