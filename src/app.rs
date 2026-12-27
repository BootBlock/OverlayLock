//! The state of one lock: the options, the match thread, the overlay windows and the controller
//! window, and the single path that unlocks.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::CreateSolidBrush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, PostMessageW, PostQuitMessage, SW_SHOWNOACTIVATE, SetForegroundWindow,
    ShowWindow,
};

use crate::cli::Options;
use crate::focus;
use crate::hooks::keyboard::KeyboardConfig;
use crate::hooks::{HookConfig, HookThread};
use crate::monitors::{self, Change, MonitorId, Monitors};
use crate::overlay::zorder::{self, RaiseLimiter, ZOrderWatch};
use crate::overlay::{
    ControllerHandle, Overlay, OverlaySet, WM_APP_DISPLAY_CHANGED, WM_APP_UNLOCK, controller,
    window,
};
use crate::password::worker::MatchThread;
use crate::probe;
use crate::render::TextRenderer;
use crate::secure_desktop::{Action, SasDetector, SecureDesktopWatch, Signal};

/// The most times the focus timer repeats the foreground sequence (8 × 250 ms = 2 s, OL10).
const MAX_FOCUS_ATTEMPTS: u32 = 8;

/// The state of one lock, shared by every window through an [`Rc`].
///
/// Every mutable part is a [`Cell`] or a [`RefCell`], and no borrow is held across a Win32 call
/// that can send a message (OL18).
pub struct App {
    options: Options,
    instance: HINSTANCE,
    /// The message renderer, made only when `--message` is given, straight after the cover (OL8).
    text: OnceCell<TextRenderer>,
    /// The thread that matches typed units against the password (OL6), from start to teardown.
    matching: RefCell<Option<MatchThread>>,
    overlays: OverlaySet,
    /// The monitor under the cursor at start. With `--monitors cursor`, the covered monitor.
    kept: RefCell<Option<MonitorId>>,
    controller: Cell<Option<HWND>>,
    unlocking: Cell<bool>,
    display_change_pending: Cell<bool>,
    /// `true` once an overlay was foreground: the app never takes the focus again (OL10).
    focus_settled: Cell<bool>,
    focus_attempts: Cell<u32>,
    /// The z-order event hook that keeps the overlays in front, until the lock yields or ends.
    zorder: RefCell<Option<ZOrderWatch>>,
    raises: RaiseLimiter,
    /// `true` between `WTS_SESSION_LOCK` and `WTS_SESSION_UNLOCK`, when the overlays stay where
    /// they are so the lock screen is never covered.
    session_locked: Cell<bool>,
    /// The input hook thread, while `--block-keys` or `--block-mouse` hooks are installed.
    hooks: RefCell<Option<HookThread>>,
    torn_down: Cell<bool>,
    /// The desktop and session watch, from start until the lock yields or ends.
    watch: RefCell<Option<SecureDesktopWatch>>,
    detector: RefCell<SasDetector>,
    /// `true` once the lock stepped back after Ctrl+Alt+Del. It lasts until unlock (OL15).
    yielded: Cell<bool>,
    /// Runs at each [`TestPoint`] of the start, so a test can look at the lock there or make the
    /// start fail.
    #[cfg(test)]
    test_step: Cell<fn(&App, TestPoint) -> windows::core::Result<()>>,
}

/// A point of [`App::start`] at which a test can act.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
enum TestPoint {
    /// Every overlay was shown, and nothing after the cover has run.
    Covered,
    /// Every step of the start has run.
    End,
}

impl App {
    /// Initialises a new instance of the [`App`] type for the given options.
    pub fn new(options: Options) -> windows::core::Result<Self> {
        // SAFETY: `None` asks for the handle of the executable itself, which needs no release.
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }?.into();
        Ok(Self {
            options,
            instance,
            text: OnceCell::new(),
            matching: RefCell::new(None),
            overlays: OverlaySet::default(),
            kept: RefCell::new(None),
            controller: Cell::new(None),
            unlocking: Cell::new(false),
            display_change_pending: Cell::new(false),
            focus_settled: Cell::new(false),
            focus_attempts: Cell::new(0),
            zorder: RefCell::new(None),
            raises: RaiseLimiter::default(),
            session_locked: Cell::new(false),
            hooks: RefCell::new(None),
            torn_down: Cell::new(false),
            watch: RefCell::new(None),
            detector: RefCell::new(SasDetector::default()),
            yielded: Cell::new(false),
            #[cfg(test)]
            test_step: Cell::new(|_, _| Ok(())),
        })
    }

    /// Gets the message renderer, if `--message` was given and the screen is covered.
    pub fn text_renderer(&self) -> Option<&TextRenderer> {
        self.text.get()
    }

    /// Gets the module instance that owns the window classes.
    pub fn instance(&self) -> HINSTANCE {
        self.instance
    }

    /// Gets the overlay windows.
    pub fn overlays(&self) -> &OverlaySet {
        &self.overlays
    }

    /// Registers the window classes, makes the controller and covers the monitors.
    ///
    /// The time to the covered screen matters most, so only these steps come before the cover:
    ///
    /// 1. the window classes and the controller, which the threads below post to
    /// 2. the match thread, which reports a password it cannot check while the screen is free
    /// 3. the hooks, so no key typed into the dark screen misses the match thread
    /// 4. the monitor under the cursor, which `--monitors cursor` and the focus step need
    ///
    /// Every other step comes after the cover, the ones that the user notices first: the message,
    /// then the focus, then the timers and the watches. `cargo xtask start-time` measures the start.
    ///
    /// A step that fails releases the lock before this returns the error, so the report of the
    /// error never opens behind the overlays while the hooks block the input.
    pub fn start(self: &Rc<Self>) -> windows::core::Result<()> {
        self.start_steps().inspect_err(|_| {
            self.release();
        })
    }

    fn start_steps(self: &Rc<Self>) -> windows::core::Result<()> {
        // SAFETY: plain GDI call; the brush is the overlay class background for the process life.
        let brush = unsafe { CreateSolidBrush(self.options.background.to_colorref()) };
        window::register(self.instance, brush)?;
        controller::register(self.instance)?;
        let controller = controller::create(self)?;
        self.controller.set(Some(controller));
        probe::mark("controller");
        let handle = ControllerHandle::new(controller);
        let matching =
            MatchThread::start(self.options.password.clone(), move || handle.post_unlock())?;
        *self.matching.borrow_mut() = Some(matching);
        probe::mark("matcher");
        // The hooks go in before any overlay shows: a key typed as soon as the screen goes dark
        // must reach the match thread, which `--block-keys` feeds from the hook thread.
        self.start_hooks(handle)?;
        probe::mark("hooks");
        *self.kept.borrow_mut() = Some(monitors::monitor_at_cursor()?);
        self.reconcile()?;
        probe::mark("covered");
        #[cfg(test)]
        self.test_step.get()(self, TestPoint::Covered)?;
        self.show_message()?;
        let focused = self.take_focus();
        probe::mark("focus");
        if let Some(timeout) = self.options.timeout {
            controller::start_timeout(controller, timeout)?;
        }
        if !focused {
            controller::start_focus_timer(controller)?;
        }
        *self.zorder.borrow_mut() = Some(ZOrderWatch::start(controller)?);
        controller::start_zorder_timer(controller)?;
        probe::mark("zorder");
        // The watch runs for every lock: the hooks and the z-order guard pause while the session
        // is locked, and `--yield-on-ctrl-alt-del` needs it for its signal.
        *self.watch.borrow_mut() = Some(SecureDesktopWatch::start(
            controller,
            self.options.yield_on_ctrl_alt_del,
        )?);
        #[cfg(test)]
        self.test_step.get()(self, TestPoint::End)?;
        Ok(())
    }

    /// Makes the message renderer and paints the message on every overlay, if `--message` was
    /// given.
    fn show_message(&self) -> windows::core::Result<()> {
        let Some(style) = &self.options.message else {
            return Ok(());
        };
        let renderer = TextRenderer::new(style, self.options.background)?;
        let _ = self.text.set(renderer);
        probe::mark("text");
        for hwnd in self.overlays.hwnds() {
            window::paint_now(hwnd);
        }
        Ok(())
    }

    /// Handles one desktop or session signal and returns what the controller must do.
    ///
    /// While the session is locked, the hooks pass input on and the overlays are not raised, so
    /// the lock screen on the same desktop works. The hooks reload their key state on each return.
    /// With `--yield-on-ctrl-alt-del`, the signal also goes to the Ctrl+Alt+Del detector.
    pub fn desktop_signal(&self, signal: Signal) -> Action {
        if self.watch.borrow().is_none() {
            return Action::None;
        }
        match signal {
            Signal::SessionLock => self.session_locked.set(true),
            Signal::SessionUnlock => self.session_locked.set(false),
            Signal::DesktopLeft { .. } | Signal::DesktopReturned | Signal::Settled => {}
        }
        if let Some(hooks) = self.hooks.borrow().as_ref() {
            match signal {
                Signal::SessionLock => hooks.set_paused(true),
                Signal::SessionUnlock => {
                    hooks.set_paused(false);
                    hooks.resync();
                }
                Signal::DesktopReturned => hooks.resync(),
                Signal::DesktopLeft { .. } | Signal::Settled => {}
            }
        }
        if !self.options.yield_on_ctrl_alt_del {
            return Action::None;
        }
        self.detector.borrow_mut().signal(signal)
    }

    /// Steps back after Ctrl+Alt+Del (OL15): removes the hooks, stops keeping the overlays in
    /// front, takes them out of the topmost band and stops watching. The overlays stay, and the
    /// password (now through `WM_CHAR` on a focused overlay) and the timeout still unlock. It
    /// lasts until unlock.
    pub fn yield_lock(&self, foreground: Option<HWND>) {
        if self.yielded.replace(true) {
            return;
        }
        self.release_guards();
        // Keys typed into the hook do not join keys typed into an overlay later.
        if let Some(matching) = self.matching.borrow().as_ref() {
            matching.units().clear();
        }
        let ours = self.overlays.hwnds();
        let foreground = foreground.filter(|window| !ours.contains(window));
        for hwnd in ours {
            window::lower(hwnd, foreground);
        }
    }

    /// Stops everything that holds the lock except the overlays: the desktop and session watch, the
    /// z-order guard and the input hooks.
    fn release_guards(&self) {
        let watch = self.watch.borrow_mut().take();
        drop(watch);
        let zorder = self.zorder.borrow_mut().take();
        drop(zorder);
        let hooks = self.hooks.borrow_mut().take();
        if let Some(hooks) = hooks {
            hooks.stop();
        }
    }

    /// Installs the input hooks the options ask for. With `--block-keys` the hook thread feeds the
    /// match thread. With only `--block-mouse`, the password still arrives through `WM_CHAR` on the
    /// focused overlay; the focus step uses no input, so the hook never blocks it.
    fn start_hooks(&self, controller: ControllerHandle) -> windows::core::Result<()> {
        if !self.options.block_keys && !self.options.block_mouse {
            return Ok(());
        }
        let keyboard = if self.options.block_keys {
            let units = self.matching.borrow().as_ref().map(|m| m.units().clone());
            units.map(|units| KeyboardConfig {
                units,
                alt_f4_unlocks: self.options.alt_f4_unlocks,
            })
        } else {
            None
        };
        let config = HookConfig {
            keyboard,
            mouse: self.options.block_mouse,
        };
        let hooks = HookThread::start(config, controller)?;
        *self.hooks.borrow_mut() = Some(hooks);
        Ok(())
    }

    /// Brings the cursor monitor's overlay to the foreground unless an overlay was foreground
    /// before. Returns `true` once an overlay has been foreground; otherwise, `false`.
    fn take_focus(&self) -> bool {
        if self.focus_settled.get() {
            return true;
        }
        let ours = self.overlays.hwnds();
        let settled = if focus::is_ours_foreground(&ours) {
            true
        } else {
            self.focus_target()
                .is_some_and(|target| focus::force_foreground(target, &ours))
        };
        self.focus_settled.set(settled);
        settled
    }

    /// Runs on each focus timer tick. Returns `true` to keep the timer; otherwise, `false`.
    pub fn focus_tick(&self) -> bool {
        if self.take_focus() {
            return false;
        }
        let attempts = self.focus_attempts.get() + 1;
        self.focus_attempts.set(attempts);
        attempts < MAX_FOCUS_ATTEMPTS
    }

    /// Reconciles the overlays after a display change. The controller then keeps them in front,
    /// as desktop bars set `HWND_TOPMOST` again when the displays change.
    pub fn after_display_change(self: &Rc<Self>) {
        // A failure leaves every overlay that could be placed, and the lock stays in place, so
        // there is nothing better to do with the error here.
        let _ = self.reconcile();
    }

    /// Puts every overlay back at the top of the topmost band, without activating it, if another
    /// app's window sits over one of them (see [`zorder`]). Nothing moves after the lock yielded
    /// or while the session is locked.
    ///
    /// Returns how long to wait before checking again when a raise is due but too soon after the
    /// last one; otherwise, `None`.
    pub fn keep_in_front(&self) -> Option<Duration> {
        if self.yielded.get() || self.torn_down.get() || self.session_locked.get() {
            return None;
        }
        let placed = self.overlays.placed();
        let ours: Vec<HWND> = placed.iter().map(|&(hwnd, _)| hwnd).collect();
        if !placed
            .iter()
            .any(|&(hwnd, rect)| zorder::is_overlay_covered(hwnd, rect, &ours))
        {
            return None;
        }
        let now = Instant::now();
        if let Some(wait) = self.raises.wait_at(now) {
            return Some(wait);
        }
        self.raises.record(now);
        for hwnd in ours {
            window::raise(hwnd);
        }
        None
    }

    /// Ends the lock when no message loop runs, after a normal end or a failure: releases what
    /// still holds it and destroys the controller.
    pub fn finish(&self) {
        self.release();
        if let Some(controller) = self.controller.take() {
            // SAFETY: the controller is a window of this thread that still exists.
            let _ = unsafe { DestroyWindow(controller) };
        }
    }

    /// Feeds one typed UTF-16 code unit to the match thread, which unlocks on a match.
    pub fn push_unit(&self, unit: u16) {
        if let Some(matching) = self.matching.borrow().as_ref() {
            matching.units().push(unit);
        }
    }

    /// Handles Alt+F4 or a close request: unlocks if Alt+F4 unlocks, else does nothing.
    pub fn close_requested(&self) {
        if self.options.alt_f4_unlocks {
            self.unlock();
        }
    }

    /// Asks the controller to end the lock. Only the first request counts.
    ///
    /// The request is posted, so the teardown never runs inside the caller's message.
    pub fn unlock(&self) {
        if !self.unlocking.replace(true) && !self.post(WM_APP_UNLOCK, 0) {
            // The request did not reach the controller: let the next one try again.
            self.unlocking.set(false);
        }
    }

    /// Releases the lock and ends the message loop. Runs on the controller's message.
    pub fn teardown(&self) {
        if self.release() {
            // SAFETY: plain call on the UI thread.
            unsafe { PostQuitMessage(0) };
        }
    }

    /// Gives the screen and the input back: stops the guards and the match thread and destroys
    /// every overlay. Only the first call acts, and it returns `true`; otherwise, `false`.
    ///
    /// It posts no quit message, because one in the queue closes the message box of an error at
    /// once.
    fn release(&self) -> bool {
        if self.torn_down.replace(true) {
            return false;
        }
        self.release_guards();
        let matching = self.matching.borrow_mut().take();
        if let Some(matching) = matching {
            matching.stop();
        }
        for hwnd in self.overlays.take_all() {
            // SAFETY: each overlay is a window of this thread that still exists.
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        true
    }

    /// Notes that the displays changed. Each overlay receives the broadcast, so only the first
    /// one asks the controller to reconcile.
    pub fn display_changed(&self) {
        if !self.display_change_pending.replace(true) && !self.post(WM_APP_DISPLAY_CHANGED, 0) {
            self.display_change_pending.set(false);
        }
    }

    /// Brings the overlay set in line with the monitors: one window per covered monitor, each
    /// sized to its monitor. A new overlay shows without activation: the first activation in a
    /// process loads the input-method code, and Windows erases the window only after that.
    ///
    /// Every change is attempted even when one fails, so one failed window never leaves another
    /// monitor uncovered; the first failure is returned. After the release it does nothing.
    pub fn reconcile(self: &Rc<Self>) -> windows::core::Result<()> {
        if self.torn_down.get() {
            return Ok(());
        }
        self.display_change_pending.set(false);
        let all = monitors::enumerate()?;
        let kept = self.kept.borrow().clone();
        let wanted = monitors::select(&all, self.options.monitors, kept.as_ref());
        if self.options.monitors == Monitors::Cursor {
            *self.kept.borrow_mut() = wanted.first().map(|monitor| monitor.id.clone());
        }
        let kept = self.kept.borrow().clone();
        let mut first_error = None;
        let mut focus_orphaned = false;
        let mut created = Vec::new();
        for change in monitors::reconcile(&self.overlays.current(), &wanted) {
            match change {
                Change::Destroy(id) => {
                    if let Some(hwnd) = self.overlays.remove(&id) {
                        focus_orphaned |= !self.hand_over_focus(hwnd);
                        // SAFETY: the overlay is a window of this thread that still exists.
                        let _ = unsafe { DestroyWindow(hwnd) };
                    }
                }
                Change::Move { id, rect } => {
                    self.overlays.set_rect(&id, rect);
                    if let Some(hwnd) = self.overlays.hwnd_of(&id)
                        && let Err(error) = window::place(hwnd, rect)
                    {
                        first_error.get_or_insert(error);
                    }
                }
                Change::Create(monitor) => {
                    let hwnd = match window::create(self, monitor.rect, !self.yielded.get()) {
                        Ok(hwnd) => hwnd,
                        Err(error) => {
                            first_error.get_or_insert(error);
                            continue;
                        }
                    };
                    probe::mark("created");
                    // In the set before it shows, because the show sends messages that read it.
                    self.overlays.insert(Overlay {
                        id: monitor.id.clone(),
                        rect: monitor.rect,
                        hwnd,
                    });
                    // The cursor's monitor, where the user looks, goes dark first.
                    if kept.as_ref() == Some(&monitor.id) {
                        created.insert(0, hwnd);
                    } else {
                        created.push(hwnd);
                    }
                }
            }
        }
        for hwnd in created {
            // SAFETY: `hwnd` was just created on this thread.
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
            probe::mark("shown");
        }
        // The focused overlay went and no other overlay existed to take the focus over (with
        // `--monitors cursor`). The lock let it go itself, so it takes it back: the one exception
        // OL10 allows.
        if focus_orphaned
            && !self.yielded.get()
            && let Some(target) = self.focus_target()
        {
            focus::force_foreground(target, &self.overlays.hwnds());
        }
        first_error.map_or(Ok(()), Err)
    }

    /// Moves the focus from an overlay that is about to be destroyed (its monitor was removed) to
    /// another overlay, so typed keys keep reaching the lock. It acts only while `leaving` holds
    /// the focus, so the lock never takes the focus from another app (OL10).
    ///
    /// Returns `false` if `leaving` held the focus and no other overlay exists to take it;
    /// otherwise, `true`.
    fn hand_over_focus(&self, leaving: HWND) -> bool {
        if !focus::is_ours_foreground(&[leaving]) {
            return true;
        }
        let Some(target) = self.focus_target() else {
            return false;
        };
        // SAFETY: both are overlays of this thread, and this process holds the foreground.
        let _ = unsafe { SetForegroundWindow(target) };
        true
    }

    /// Gets the overlay that should hold the focus: the one on the cursor's monitor, else the
    /// first.
    pub fn focus_target(&self) -> Option<HWND> {
        let kept = self.kept.borrow().clone();
        kept.and_then(|id| self.overlays.hwnd_of(&id))
            .or_else(|| self.overlays.hwnds().first().copied())
    }

    /// Posts a message to the controller. Returns `true` if it was queued; otherwise, `false`.
    fn post(&self, message: u32, wparam: usize) -> bool {
        self.controller.get().is_some_and(|controller| {
            // SAFETY: posting to a window of this thread with plain integer parameters.
            unsafe { PostMessageW(Some(controller), message, WPARAM(wparam), LPARAM(0)) }.is_ok()
        })
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::sync::{Mutex, PoisonError};

    use windows::Win32::Foundation::{E_FAIL, HWND};
    use windows::Win32::Graphics::Gdi::GetUpdateRect;
    use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowThreadProcessId, IsWindowVisible, MSG, PM_NOREMOVE, PeekMessageW,
        UnregisterClassW, WM_QUIT,
    };
    use windows::core::PCWSTR;

    use super::{App, TestPoint};
    use crate::cli::{Command, parse};
    use crate::overlay::{controller, window};

    fn app(args: &[&str]) -> App {
        let Ok(Command::Run(options)) = parse(args.iter().map(std::ffi::OsString::from)) else {
            panic!("{args:?} is not a lock command line");
        };
        App::new(options).expect("the app builds")
    }

    /// Gets the overlay windows of this process, whether an [`App`] knows them or not.
    fn overlays_of_this_process() -> Vec<HWND> {
        let next = |after: Option<HWND>| {
            // SAFETY: plain search; the class name is static.
            unsafe { FindWindowExW(None, after, window::CLASS, PCWSTR::null()) }.ok()
        };
        std::iter::successors(next(None), |&hwnd| next(Some(hwnd)))
            .filter(|&hwnd| {
                let mut owner = 0;
                // SAFETY: plain query; `owner` is writable.
                unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut owner)) };
                owner == std::process::id()
            })
            .collect()
    }

    fn a_quit_message_waits() -> bool {
        let mut message = MSG::default();
        // SAFETY: `message` is writable, and the message stays in the queue of this thread.
        unsafe { PeekMessageW(&raw mut message, None, WM_QUIT, WM_QUIT, PM_NOREMOVE) }.as_bool()
    }

    /// Runs `check` on a real start that calls `step` at each point. Only one lock runs at a time,
    /// and its window classes go afterwards, so the next one can register them again.
    fn with_start(
        args: &[&str],
        step: fn(&App, TestPoint) -> windows::core::Result<()>,
        check: impl FnOnce(&Rc<App>, windows::core::Result<()>),
    ) {
        static SERIAL: Mutex<()> = Mutex::new(());
        let _serial = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        let app = Rc::new(app(args));
        app.test_step.set(step);
        let started = app.start();
        check(&app, started);
        app.finish();
        for class in [window::CLASS, controller::CLASS] {
            // SAFETY: the class name is static, and no window of the class is left.
            unsafe { UnregisterClassW(class, Some(app.instance())) }.expect("the class goes");
        }
    }

    /// Issue #24: the error of a late step was reported behind the overlays, with the input
    /// still blocked.
    #[test]
    fn a_start_that_fails_late_releases_the_lock_before_it_returns() {
        let fail_at_the_end = |app: &App, point| {
            if point != TestPoint::End {
                return Ok(());
            }
            assert!(!app.overlays.hwnds().is_empty(), "the overlays are up");
            assert!(app.hooks.borrow().is_some(), "the hook is in");
            assert!(app.zorder.borrow().is_some(), "the z-order guard runs");
            assert!(app.watch.borrow().is_some(), "the session watch runs");
            Err(E_FAIL.into())
        };
        let args = ["-p", "go", "--block-mouse", "--timeout", "20s"];
        with_start(&args, fail_at_the_end, |app, started| {
            assert_eq!(started.expect_err("the last step fails").code(), E_FAIL);
            assert!(overlays_of_this_process().is_empty(), "no overlay is left");
            assert!(app.overlays.hwnds().is_empty());
            assert!(app.hooks.borrow().is_none(), "the hook is out");
            assert!(app.matching.borrow().is_none(), "the match thread ended");
            assert!(app.zorder.borrow().is_none());
            assert!(app.watch.borrow().is_none());
            app.reconcile().expect("it does nothing");
            assert!(app.overlays.hwnds().is_empty(), "no overlay comes back");
            app.finish();
            assert!(!a_quit_message_waits(), "it would close the message box");
        });
    }

    /// The first activation in a process loads the input-method code before the window is erased,
    /// so every monitor stayed uncovered for about 8 ms longer.
    #[test]
    fn every_overlay_shows_before_the_first_activation() {
        let look = |app: &App, point| {
            // SAFETY: plain query of this thread.
            let active = unsafe { GetActiveWindow() };
            let ours = app.overlays.hwnds();
            if point == TestPoint::Covered {
                assert!(
                    !ours.is_empty()
                        && ours.iter().all(|&hwnd| {
                            // SAFETY: plain query of a live window.
                            unsafe { IsWindowVisible(hwnd) }.as_bool()
                        })
                );
                assert!(active.is_invalid(), "an overlay was activated");
            } else {
                assert!(ours.contains(&active), "the focus step activates");
            }
            Ok(())
        };
        with_start(&["-p", "go", "--timeout", "20s"], look, |_, started| {
            started.expect("the start succeeds");
        });
    }

    #[test]
    fn a_plain_lock_never_makes_the_text_renderer() {
        let look = |app: &App, _| {
            assert!(app.text_renderer().is_none());
            Ok(())
        };
        with_start(&["-p", "go", "--timeout", "20s"], look, |app, started| {
            started.expect("the start succeeds");
            assert!(app.text_renderer().is_none());
        });
    }

    /// Issues #25 and #38: the cover waited for the text set-up, and the text waited for the
    /// graphics driver and the message loop.
    #[test]
    fn the_message_is_made_after_the_cover_and_painted_before_the_loop() {
        let look = |app: &App, point| {
            assert_eq!(app.text_renderer().is_some(), point == TestPoint::End);
            if point == TestPoint::End {
                for hwnd in app.overlays.hwnds() {
                    // SAFETY: plain query of a live window of this thread.
                    let waits = unsafe { GetUpdateRect(hwnd, None, false) }.as_bool();
                    assert!(!waits, "an overlay still waits for its paint");
                }
            }
            Ok(())
        };
        let args = ["-p", "go", "--message", "Locked", "--timeout", "20s"];
        with_start(&args, look, |_, started| {
            started.expect("the start succeeds");
        });
    }
}
