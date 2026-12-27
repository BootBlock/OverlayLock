//! Takes the foreground for an overlay, so typed keys reach it even when a launcher such as a
//! Stream Deck kept the focus.

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SW_SHOW, SetForegroundWindow,
    ShowWindow,
};

/// Brings `hwnd` to the foreground, and returns `true` if one of `ours` is the foreground window
/// afterwards; otherwise, `false`.
///
/// It asks plainly first, which never waits for another program. Only if that fails does it borrow
/// the foreground thread's input state for the call. With the two threads attached, the activation
/// waits for a foreground program that does not respond (issue #23), so most starts must not
/// attach.
pub fn force_foreground(hwnd: HWND, ours: &[HWND]) -> bool {
    let ask = || {
        // SAFETY: plain call; `hwnd` is an overlay of this thread.
        let _ = unsafe { SetForegroundWindow(hwnd) };
    };
    until_taken([&ask, &|| activate_attached(hwnd)], || {
        is_ours_foreground(ours)
    })
}

/// Makes each attempt in turn until `taken` returns `true`. Returns `true` if one worked;
/// otherwise, `false`.
fn until_taken(attempts: [&dyn Fn(); 2], taken: impl Fn() -> bool) -> bool {
    attempts.iter().any(|attempt| {
        attempt();
        taken()
    })
}

/// Activates `hwnd` with the input state of the foreground thread attached to this one.
fn activate_attached(hwnd: HWND) {
    // SAFETY: plain queries with no preconditions; a null foreground window gives thread 0.
    let (foreground_thread, own_thread) = unsafe {
        (
            GetWindowThreadProcessId(GetForegroundWindow(), None),
            GetCurrentThreadId(),
        )
    };
    let attach = foreground_thread != 0 && foreground_thread != own_thread;
    // SAFETY: `hwnd` is an overlay of this thread. The two threads are attached only for the
    // duration of these calls and detached at once.
    unsafe {
        if attach {
            let _ = AttachThreadInput(foreground_thread, own_thread, true);
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        if attach {
            let _ = AttachThreadInput(foreground_thread, own_thread, false);
        }
    }
}

/// Returns `true` if one of `ours` is the foreground window; otherwise, `false`.
pub fn is_ours_foreground(ours: &[HWND]) -> bool {
    // SAFETY: plain query with no preconditions.
    let foreground = unsafe { GetForegroundWindow() };
    !foreground.is_invalid() && ours.contains(&foreground)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetForegroundWindow, SW_SHOW, SW_SHOWNOACTIVATE,
        SetForegroundWindow, ShowWindow, WS_EX_TOOLWINDOW, WS_POPUP,
    };
    use windows::core::w;

    use super::{force_foreground, until_taken};

    #[test]
    fn the_attempt_that_can_wait_runs_only_if_the_plain_one_fails() {
        for plain_works in [true, false] {
            let (taken, attached) = (Cell::new(false), Cell::new(false));
            let plain = || taken.set(plain_works);
            let attach = || {
                attached.set(true);
                taken.set(true);
            };
            assert!(until_taken([&plain, &attach], || taken.get()));
            assert_eq!(attached.get(), !plain_works);
        }
        assert!(!until_taken([&|| (), &|| ()], || false));
    }

    /// Creates a small window of the calling thread.
    fn window() -> HWND {
        // SAFETY: the built-in STATIC class needs no registration. Each caller destroys it.
        unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Focus test"),
                WS_POPUP,
                0,
                0,
                40,
                40,
                None,
                None,
                None,
                None,
            )
        }
        .expect("the window is created")
    }

    /// Issue #23, step 1: with the input threads attached at once, the call waited until the
    /// foreground thread responded again. This process owns the foreground, so the plain request
    /// is allowed.
    #[test]
    #[ignore = "takes the foreground of the real desktop: a private desktop has no foreground window"]
    fn the_focus_step_does_not_wait_for_a_foreground_thread_that_does_not_respond() {
        let (shown, foreground) = mpsc::channel();
        let (done, focused) = mpsc::channel();
        let hung = thread::spawn(move || {
            let hwnd = window();
            // SAFETY: plain calls on a window of this thread.
            let is_foreground = unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
                GetForegroundWindow() == hwnd
            };
            shown.send(is_foreground).expect("the test waits");
            // This thread reads no message until the focus step is over.
            let in_time = focused.recv_timeout(Duration::from_secs(5)).is_ok();
            // SAFETY: a window of this thread.
            unsafe { DestroyWindow(hwnd) }.expect("the window goes");
            in_time
        });
        assert!(
            foreground.recv().expect("the window is shown"),
            "the other window has the foreground"
        );
        let hwnd = window();
        // SAFETY: a window of this thread.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        let taken = force_foreground(hwnd, &[hwnd]);
        let _ = done.send(());
        assert!(hung.join().expect("no panic"), "the focus step waited");
        assert!(taken, "the window took the foreground");
        // SAFETY: a window of this thread.
        unsafe { DestroyWindow(hwnd) }.expect("the window goes");
    }
}
