// The release targets and the libraries that load late, shared by `build.rs` (the version resource's
// original file name and the linker options) and `cargo xtask dist` (the zip and executable names,
// and the check of the imports) through `include!`, so the two cannot drift.

/// A target a release ships: the short CPU name its file names use, and the Rust target triple it
/// is built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    name: &'static str,
    triple: &'static str,
}

/// The targets a release ships, in the order they are built. Each triple also needs its static
/// C runtime table in `.cargo/config.toml`.
const TARGETS: [Target; 3] = [
    Target {
        name: "x64",
        triple: "x86_64-pc-windows-msvc",
    },
    Target {
        name: "x86",
        triple: "i686-pc-windows-msvc",
    },
    Target {
        name: "arm64",
        triple: "aarch64-pc-windows-msvc",
    },
];

/// Gets the file name of a target's executable, in its release zip and in `!Distribution\`, such
/// as `overlay-lock_x64.exe`.
fn exe_name(target: Target) -> String {
    format!("overlay-lock_{}.exe", target.name)
}

/// The libraries that Windows loads at the first call into each one and not before `main`, because
/// a plain start needs none of them before the screen is covered. A lock with `--password-hash` loads
/// `bcrypt.dll` earlier, because it checks the hash first.
///
/// `combase.dll` and the `winrt-error` set come from the `windows` crates: the text renderer and the
/// errors with a message.
const DELAYED_LIBRARIES: [&str; 7] = [
    "api-ms-win-core-winrt-error-l1-1-0.dll",
    "bcrypt.dll",
    "combase.dll",
    "dwmapi.dll",
    "dwrite.dll",
    "oleaut32.dll",
    "wtsapi32.dll",
];
