//! Keeps the overlays in front of every other window for the whole lock.
//!
//! `WS_EX_TOPMOST` puts a window in the topmost band, but every topmost window shares that band,
//! and the last one placed with `HWND_TOPMOST` (or shown, or activated) goes in front. A desktop
//! bar that sets `HWND_TOPMOST` again, or any app that shows a topmost window, would cover the
//! lock. So the controller puts the overlays back in front whenever a window it does not own sits
//! over one of them.
//!
//! Measured on Windows 11 (build 26100): each z-order change of a top-level window in any process,
//! a `SetWindowPos` with `HWND_TOPMOST` or `HWND_NOTOPMOST` included, gives one out-of-context
//! `EVENT_OBJECT_REORDER` for the desktop window with `OBJID_CLIENT`. That event is the trigger,
//! and a slow timer in the controller checks as well, in case an event never arrives. A check only
//! walks the windows above each overlay, so it costs almost nothing when the overlays are already
//! in front.
//!
//! Windows in a band above the topmost band (the Start menu, for example) stay above whatever the
//! overlays do. Raising again cannot fix that, so the raises are limited to one per
//! [`MIN_RAISE_INTERVAL`], and a check that finds such a window costs at most that many raises.

use std::cell::Cell;
use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_REORDER, GW_HWNDPREV, GetDesktopWindow, GetWindow, GetWindowRect, IsWindowVisible,
    OBJID_CLIENT, PostMessageW, WINEVENT_OUTOFCONTEXT, WM_APP,
};

use crate::monitors::Rect;

/// Posted to the controller when the z-order of the top-level windows changed. Only one is queued
/// at a time: the controller calls [`acknowledge`] before it checks.
pub const WM_APP_ZORDER_CHANGED: u32 = WM_APP + 3;

/// The shortest time between two raises.
///
/// Another app that puts its window in front each time the order changes, or a window in a higher
/// band, would otherwise make the raises run without end. 100 ms keeps such a window on top of the
/// lock for at most a tenth of a second at a time.
pub const MIN_RAISE_INTERVAL: Duration = Duration::from_millis(100);

thread_local! {
    /// The controller that receives [`WM_APP_ZORDER_CHANGED`]. The `WinEvent` callback has no user
    /// pointer; out-of-context callbacks run on the thread that set the hook, the UI thread.
    static CONTROLLER: Cell<Option<HWND>> = const { Cell::new(None) };
    /// `true` while a [`WM_APP_ZORDER_CHANGED`] is queued and not yet acknowledged.
    static PENDING: Cell<bool> = const { Cell::new(false) };
}

/// The z-order event hook, removed on drop. It runs from start until the lock yields or ends.
pub struct ZOrderWatch {
    hook: HWINEVENTHOOK,
}

impl ZOrderWatch {
    /// Starts watching. Z-order changes arrive as [`WM_APP_ZORDER_CHANGED`] on `controller`.
    pub fn start(controller: HWND) -> windows::core::Result<Self> {
        CONTROLLER.set(Some(controller));
        PENDING.set(false);
        // SAFETY: an out-of-context hook on this thread with a valid callback; removed in `drop`.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_REORDER,
                EVENT_OBJECT_REORDER,
                None,
                Some(reordered),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if hook.is_invalid() {
            CONTROLLER.set(None);
            return Err(windows::core::Error::from_thread());
        }
        Ok(Self { hook })
    }
}

impl Drop for ZOrderWatch {
    fn drop(&mut self) {
        // SAFETY: the hook was set by `start` on this thread and is removed once.
        let _ = unsafe { UnhookWinEvent(self.hook) };
        CONTROLLER.set(None);
    }
}

/// Lets the next z-order change post [`WM_APP_ZORDER_CHANGED`] again. The controller calls it
/// before it checks, so a change during the check is not lost.
pub fn acknowledge() {
    PENDING.set(false);
}

unsafe extern "system" fn reordered(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    // A reorder of the children inside some app's window gives the same event for that window;
    // only the desktop's own children are the top-level windows.
    if object != OBJID_CLIENT.0 {
        return;
    }
    // SAFETY: plain query with no preconditions.
    if hwnd != unsafe { GetDesktopWindow() } {
        return;
    }
    let Some(controller) = CONTROLLER.get() else {
        return;
    };
    if PENDING.replace(true) {
        return;
    }
    // SAFETY: posting plain integers to a window of this thread.
    if unsafe {
        PostMessageW(
            Some(controller),
            WM_APP_ZORDER_CHANGED,
            WPARAM(0),
            LPARAM(0),
        )
    }
    .is_err()
    {
        PENDING.set(false);
    }
}

/// A window found above an overlay, as [`is_covered`] judges it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Above {
    /// `true` if the window is one of the overlays; otherwise, `false`.
    pub ours: bool,
    /// `true` if the window is visible and not cloaked; otherwise, `false`.
    pub shown: bool,
    /// The window rectangle.
    pub rect: Rect,
}

/// Returns `true` if any window above an overlay that covers `overlay` is another app's shown
/// window that overlaps it; otherwise, `false`.
///
/// A hidden or cloaked window draws nothing (Explorer keeps a cloaked topmost window above the
/// topmost band, for one), and a window on another monitor covers nothing of this one.
pub fn is_covered(overlay: Rect, above: impl IntoIterator<Item = Above>) -> bool {
    above
        .into_iter()
        .any(|window| !window.ours && window.shown && window.rect.intersects(overlay))
}

/// Returns `true` if a window that is not one of `ours` sits over `overlay`, whose rectangle is
/// `rect`; otherwise, `false`.
pub fn is_overlay_covered(overlay: HWND, rect: Rect, ours: &[HWND]) -> bool {
    let windows_above = std::iter::successors(previous(overlay), |&hwnd| previous(hwnd));
    is_covered(
        rect,
        windows_above.map(|hwnd| {
            let ours = ours.contains(&hwnd);
            Above {
                ours,
                // Skip the queries for our own windows, which are judged by `ours` alone.
                shown: !ours && is_shown(hwnd),
                rect: window_rect(hwnd),
            }
        }),
    )
}

/// Gets the window just above `hwnd` in the z-order, or `None` at the top.
fn previous(hwnd: HWND) -> Option<HWND> {
    // SAFETY: plain query; a window that is gone gives an error, which ends the walk.
    unsafe { GetWindow(hwnd, GW_HWNDPREV) }
        .ok()
        .filter(|hwnd| !hwnd.is_invalid())
}

/// Returns `true` if `hwnd` is visible and not cloaked; otherwise, `false`.
fn is_shown(hwnd: HWND) -> bool {
    // SAFETY: plain query on any window handle.
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return false;
    }
    let mut cloaked = 0u32;
    // SAFETY: `DWMWA_CLOAKED` writes one `u32` into `cloaked`, whose size is passed.
    let queried = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast::<c_void>(),
            u32::try_from(size_of::<u32>()).expect("small type"),
        )
    };
    // A window DWM cannot answer for counts as shown, so doubt keeps the lock in front.
    queried.is_err() || cloaked == 0
}

/// Gets the rectangle of `hwnd`, or an empty one if it is gone.
fn window_rect(hwnd: HWND) -> Rect {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid, writable `RECT`.
    match unsafe { GetWindowRect(hwnd, &raw mut rect) } {
        Ok(()) => rect.into(),
        Err(_) => RECT::default().into(),
    }
}

/// Spaces the raises at least [`MIN_RAISE_INTERVAL`] apart.
#[derive(Debug, Default)]
pub struct RaiseLimiter {
    last: Cell<Option<Instant>>,
}

impl RaiseLimiter {
    /// Gets how long to wait before the next raise at `now`, or `None` if it may run now.
    pub fn wait_at(&self, now: Instant) -> Option<Duration> {
        let next = self.last.get()? + MIN_RAISE_INTERVAL;
        (next > now).then(|| next - now)
    }

    /// Records a raise at `now`.
    pub fn record(&self, now: Instant) {
        self.last.set(Some(now));
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Above, MIN_RAISE_INTERVAL, RaiseLimiter, is_covered};
    use crate::monitors::Rect;

    const MONITOR: Rect = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    /// A bar docked to the right edge of the monitor.
    const BAR: Rect = Rect {
        left: 1800,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    /// A window on the monitor to the right.
    const ELSEWHERE: Rect = Rect {
        left: 1920,
        top: 0,
        right: 3840,
        bottom: 1080,
    };

    fn window(ours: bool, shown: bool, rect: Rect) -> Above {
        Above { ours, shown, rect }
    }

    #[test]
    fn nothing_above_is_not_covered() {
        assert!(!is_covered(MONITOR, []));
    }

    #[test]
    fn a_shown_window_of_another_app_over_the_overlay_covers_it() {
        assert!(is_covered(MONITOR, [window(false, true, BAR)]));
    }

    #[test]
    fn another_overlay_above_does_not_cover() {
        assert!(!is_covered(MONITOR, [window(true, true, ELSEWHERE)]));
        assert!(!is_covered(MONITOR, [window(true, true, MONITOR)]));
    }

    #[test]
    fn a_hidden_or_cloaked_window_does_not_cover() {
        assert!(!is_covered(MONITOR, [window(false, false, BAR)]));
    }

    #[test]
    fn a_window_on_another_monitor_does_not_cover() {
        assert!(!is_covered(MONITOR, [window(false, true, ELSEWHERE)]));
    }

    #[test]
    fn one_covering_window_among_others_is_found() {
        assert!(is_covered(
            MONITOR,
            [
                window(true, true, ELSEWHERE),
                window(false, false, MONITOR),
                window(false, true, ELSEWHERE),
                window(false, true, BAR),
            ]
        ));
    }

    #[test]
    fn the_first_raise_runs_at_once() {
        assert_eq!(RaiseLimiter::default().wait_at(Instant::now()), None);
    }

    #[test]
    fn a_raise_soon_after_another_waits_for_the_rest_of_the_interval() {
        let limiter = RaiseLimiter::default();
        let start = Instant::now();
        limiter.record(start);
        assert_eq!(limiter.wait_at(start), Some(MIN_RAISE_INTERVAL));
        assert_eq!(
            limiter.wait_at(start + Duration::from_millis(30)),
            MIN_RAISE_INTERVAL.checked_sub(Duration::from_millis(30))
        );
    }

    #[test]
    fn a_raise_after_the_interval_runs_at_once() {
        let limiter = RaiseLimiter::default();
        let start = Instant::now();
        limiter.record(start);
        assert_eq!(limiter.wait_at(start + MIN_RAISE_INTERVAL), None);
        assert_eq!(limiter.wait_at(start + Duration::from_secs(5)), None);
    }
}
