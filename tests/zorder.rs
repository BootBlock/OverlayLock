//! Process test: the overlay comes back in front of a topmost window that another app shows or
//! puts in front while the lock runs, as a desktop bar that sets `HWND_TOPMOST` again does.

mod common;

use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{Lock, post_text, serial};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GW_HWNDPREV, GetWindow, GetWindowRect,
    HWND_TOPMOST, MSG, PM_REMOVE, PeekMessageW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SetWindowPos, TranslateMessage, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WS_VISIBLE,
};
use windows::core::w;

const SAFE: [&str; 6] = ["-p", "go", "--monitors", "cursor", "--timeout", "20s"];

/// How long the lock may take to come back in front. The z-order event brings it back at once;
/// the slower timer that checks as well runs once a second, so this proves the event path.
const BACK_IN_FRONT_WITHIN: Duration = Duration::from_millis(500);

/// A topmost, visible window of this process docked to the right edge of the overlay, as a desktop
/// bar is. Destroyed on drop.
struct Bar(HWND);

impl Bar {
    fn over(overlay: HWND) -> Self {
        let mut rect = RECT::default();
        // SAFETY: `rect` is a valid, writable `RECT`.
        unsafe { GetWindowRect(overlay, &raw mut rect) }.expect("the overlay has a rectangle");
        // SAFETY: the built-in STATIC class needs no registration; the window is destroyed on drop.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("Bar"),
                WS_POPUP | WS_VISIBLE,
                rect.right - 200,
                rect.top,
                200,
                rect.bottom - rect.top,
                None,
                None,
                None,
                None,
            )
        }
        .expect("the bar window is created");
        Self(hwnd)
    }

    /// Puts the bar at the top of the topmost band, as a bar that sets `HWND_TOPMOST` again does.
    fn put_in_front(&self) {
        // SAFETY: the bar is a window of this thread.
        unsafe {
            SetWindowPos(
                self.0,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        }
        .expect("the bar is put in front");
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        // SAFETY: the bar is a window of this thread that still exists.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Returns `true` if `upper` is above `lower` in the z-order; otherwise, `false`.
fn is_above(upper: HWND, lower: HWND) -> bool {
    std::iter::successors(Some(lower), |&hwnd| {
        // SAFETY: plain query; the end of the list or a window that is gone ends the walk.
        unsafe { GetWindow(hwnd, GW_HWNDPREV) }
            .ok()
            .filter(|hwnd| !hwnd.is_invalid())
    })
    .skip(1)
    .any(|hwnd| hwnd == upper)
}

/// Handles the messages of this thread's windows.
fn pump() {
    let mut message = MSG::default();
    // SAFETY: `message` is a valid, writable `MSG`; each message is dispatched to its window.
    unsafe {
        while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }
}

/// Waits up to `limit` for `overlay` to be above `bar`, and returns how long it took.
fn wait_for_overlay_above(overlay: HWND, bar: &Bar, limit: Duration) -> Option<Duration> {
    let start = Instant::now();
    loop {
        pump();
        if is_above(overlay, bar.0) {
            return Some(start.elapsed());
        }
        if start.elapsed() >= limit {
            return None;
        }
        sleep(Duration::from_millis(5));
    }
}

#[test]
fn overlay_comes_back_in_front_of_a_topmost_window() {
    let _serial = serial();
    let mut lock = Lock::start(&SAFE);
    let overlay = lock.overlay();
    // Let the focus retries (2 s at most) end first, so only the z-order guard can raise the
    // overlay from here on.
    sleep(Duration::from_millis(2500));
    let bar = Bar::over(overlay);
    for round in 1..=3 {
        bar.put_in_front();
        let took = wait_for_overlay_above(overlay, &bar, BACK_IN_FRONT_WITHIN);
        assert!(
            took.is_some(),
            "round {round}: the overlay stayed behind a topmost window for {BACK_IN_FRONT_WITHIN:?}"
        );
        // Space the rounds wider than the raise interval, so each round's raise runs at once.
        sleep(Duration::from_millis(300));
    }
    drop(bar);
    post_text(overlay, "go");
    assert_eq!(lock.exit_code_within(Duration::from_secs(2)), Some(0));
}
