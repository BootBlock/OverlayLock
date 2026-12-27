//! Starts programs on a private desktop, so that no window of theirs reaches the user's screen and
//! no overlay takes the user's keyboard.

use std::ffi::OsStr;
use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows::Win32::Foundation::{
    GENERIC_ALL, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, HDESK,
};
use windows::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, INFINITE, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// The time that a process gets to end after it was terminated, in milliseconds.
const TERMINATE_WAIT: u32 = 5_000;

/// A desktop that nobody sees, closed on drop. Windows removes it with its last process.
pub struct PrivateDesktop {
    name: Vec<u16>,
    handle: HDESK,
}

impl PrivateDesktop {
    /// Creates a desktop whose name no other process uses.
    pub fn create() -> Result<Self, String> {
        let name = format!("OverlayLockTask{}", std::process::id());
        // SAFETY: the name is valid for the call, and the other pointers are absent.
        let handle = unsafe {
            CreateDesktopW(
                &HSTRING::from(&name),
                PCWSTR::null(),
                None,
                DESKTOP_CONTROL_FLAGS::default(),
                GENERIC_ALL.0,
                None,
            )
        }
        .map_err(|error| format!("cannot create a private desktop: {error}"))?;
        Ok(Self {
            name: name.encode_utf16().chain([0]).collect(),
            handle,
        })
    }

    /// Starts `command` (the program, then its arguments) on this desktop.
    ///
    /// It takes the streams, so an output pipe ends with the process.
    pub fn spawn<S: AsRef<OsStr>>(
        &self,
        command: &[S],
        streams: Streams,
    ) -> Result<DesktopProcess, String> {
        let mut line = command_line(command);
        let mut desktop = self.name.clone();
        let mut startup = STARTUPINFOW {
            cb: u32::try_from(size_of::<STARTUPINFOW>()).expect("small struct"),
            lpDesktop: PWSTR(desktop.as_mut_ptr()),
            dwFlags: STARTF_USESTDHANDLES,
            ..Default::default()
        };
        [startup.hStdInput, startup.hStdOutput, startup.hStdError] = streams.handles()?;
        let mut process = PROCESS_INFORMATION::default();
        // SAFETY: the command line is writable and ends with a null, `startup` and the desktop name
        // it points to outlive the call, and `process` is writable. The handles in `startup` are
        // open: `streams` lives until this function returns.
        unsafe {
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                true,
                PROCESS_CREATION_FLAGS::default(),
                None,
                PCWSTR::null(),
                &raw const startup,
                &raw mut process,
            )
        }
        .map_err(|error| {
            let program = command.first().map(|program| program.as_ref().display());
            program.map_or_else(
                || "no command".to_string(),
                |program| format!("cannot start {program}: {error}"),
            )
        })?;
        drop(streams);
        // SAFETY: the call above gave this process both handles, and nothing else closes them.
        let (handle, _thread) = unsafe {
            (
                OwnedHandle::from_raw_handle(process.hProcess.0),
                OwnedHandle::from_raw_handle(process.hThread.0),
            )
        };
        Ok(DesktopProcess { handle })
    }
}

impl Drop for PrivateDesktop {
    fn drop(&mut self) {
        // SAFETY: this value owns the handle, and no thread of this process uses the desktop.
        let _ = unsafe { CloseDesktop(self.handle) };
    }
}

/// The standard streams of a started process.
pub enum Streams {
    /// The streams of this task.
    Inherited,
    /// No input, with the output and the errors in one file or pipe.
    Output(File),
}

impl Streams {
    /// Gets the input, output and error handles, each made inheritable.
    fn handles(&self) -> Result<[HANDLE; 3], String> {
        let handles = match self {
            Self::Inherited => [
                std::io::stdin().as_raw_handle(),
                std::io::stdout().as_raw_handle(),
                std::io::stderr().as_raw_handle(),
            ]
            .map(HANDLE),
            Self::Output(file) => {
                let output = HANDLE(file.as_raw_handle());
                [HANDLE::default(), output, output]
            }
        };
        for handle in handles.into_iter().filter(|handle| !handle.is_invalid()) {
            // SAFETY: the handle is open: it is a standard stream of this process or `file`.
            unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }
                .map_err(|error| format!("cannot pass on a standard stream: {error}"))?;
        }
        Ok(handles)
    }
}

/// A process on a [`PrivateDesktop`], ended on drop if it still runs.
pub struct DesktopProcess {
    handle: OwnedHandle,
}

impl DesktopProcess {
    /// Waits for the process to end, and returns its exit code.
    pub fn wait(&self) -> Result<u32, String> {
        let mut code = 0;
        // SAFETY: this value owns the handle, and `code` is writable.
        unsafe {
            if WaitForSingleObject(self.raw(), INFINITE) != WAIT_OBJECT_0 {
                return Err(format!(
                    "cannot wait for the process: {}",
                    windows::core::Error::from_thread()
                ));
            }
            GetExitCodeProcess(self.raw(), &raw mut code)
        }
        .map_err(|error| format!("cannot read the exit code: {error}"))?;
        Ok(code)
    }

    fn raw(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }
}

impl Drop for DesktopProcess {
    fn drop(&mut self) {
        // SAFETY: this value owns the handle. A process that has already ended refuses the call,
        // which is harmless.
        unsafe {
            let _ = TerminateProcess(self.raw(), 1);
            WaitForSingleObject(self.raw(), TERMINATE_WAIT);
        }
    }
}

/// Joins a command into the one string that `CreateProcessW` takes, ending with a null, quoted as
/// the C runtime and Rust split it again.
fn command_line<S: AsRef<OsStr>>(command: &[S]) -> Vec<u16> {
    const QUOTE: u16 = b'"' as u16;
    const BACKSLASH: u16 = b'\\' as u16;
    let mut line = Vec::new();
    for argument in command {
        if !line.is_empty() {
            line.push(u16::from(b' '));
        }
        let units: Vec<u16> = argument.as_ref().encode_wide().collect();
        let needs_quotes = units.is_empty()
            || units
                .iter()
                .any(|&unit| unit == u16::from(b' ') || unit == u16::from(b'\t'));
        if needs_quotes {
            line.push(QUOTE);
        }
        let mut backslashes = 0;
        for unit in units {
            if unit == QUOTE {
                // Backslashes before a quotation mark count double, and one more escapes the mark.
                line.extend(std::iter::repeat_n(BACKSLASH, backslashes + 1));
            }
            backslashes = if unit == BACKSLASH {
                backslashes + 1
            } else {
                0
            };
            line.push(unit);
        }
        if needs_quotes {
            line.extend(std::iter::repeat_n(BACKSLASH, backslashes));
            line.push(QUOTE);
        }
    }
    line.push(0);
    line
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::{PrivateDesktop, Streams, command_line};

    /// The examples of Microsoft's "Parsing C++ command-line arguments", in reverse.
    #[test]
    fn a_command_line_quotes_what_the_c_runtime_would_split() {
        let line = |command: &[&str]| {
            let units = command_line(command);
            String::from_utf16_lossy(units.strip_suffix(&[0]).expect("a null at the end"))
        };
        assert_eq!(line(&["cargo", "test"]), "cargo test");
        assert_eq!(line(&["a b", ""]), r#""a b" """#);
        assert_eq!(line(&[r"C:\x\", r"C:\x y\"]), r#"C:\x\ "C:\x y\\""#);
        assert_eq!(line(&[r#"a\"b"#]), r#"a\\\"b"#);
    }

    #[test]
    fn a_process_on_the_desktop_gives_its_output_and_its_exit_code() {
        let desktop = PrivateDesktop::create().expect("a desktop");
        let (mut reader, writer) = std::io::pipe().expect("a pipe");
        let output = Streams::Output(std::os::windows::io::OwnedHandle::from(writer).into());
        let process = desktop
            .spawn(&["cmd.exe", "/c", "echo hello& exit 7"], output)
            .expect("cmd starts");
        let mut text = String::new();
        reader.read_to_string(&mut text).expect("readable");
        assert_eq!(text.trim_end(), "hello");
        assert_eq!(process.wait(), Ok(7));
    }
}
