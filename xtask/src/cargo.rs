//! Finds the repository and builds the program with the Cargo that runs this task.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The file name of the executable Cargo builds, and of the copy earlier versions of
/// `cargo xtask dist` installed into `!Distribution\`.
pub const EXE: &str = "overlay-lock.exe";

/// Gets the repository root: the parent of the `xtask` package.
pub fn repository_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "cannot find the repository root".to_string())
}

/// Gets the Cargo that runs this task, or `cargo` from `PATH` outside `cargo run`.
pub fn cargo() -> std::ffi::OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

/// Builds the release executable of `overlay-lock` with `options`, and returns its path as Cargo
/// reports it, so a `CARGO_TARGET_DIR` or `build.target-dir` setting is followed.
pub fn build(root: &Path, options: &[&str]) -> Result<PathBuf, String> {
    let output = Command::new(cargo())
        .current_dir(root)
        .args([
            "build",
            "--release",
            "--locked",
            "--package",
            "overlay-lock",
        ])
        .args(options)
        .arg("--message-format=json-render-diagnostics")
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("cannot start cargo: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo build {} failed ({})",
            options.join(" "),
            output.status
        ));
    }
    let messages = String::from_utf8_lossy(&output.stdout);
    let exe = messages
        .lines()
        .filter(|line| line.contains(r#""reason":"compiler-artifact""#))
        .filter_map(|line| json_string_field(line, "executable"))
        .find(|path| Path::new(path).file_name() == Some(EXE.as_ref()))
        .ok_or_else(|| format!("cargo build {} reported no {EXE}", options.join(" ")))?;
    Ok(PathBuf::from(exe))
}

/// Gets the string value of the first `"key":"..."` member in one line of Cargo's JSON messages,
/// with its JSON escapes decoded, or `None` if the line has no such string member.
fn json_string_field(line: &str, key: &str) -> Option<String> {
    let start = line.find(&format!("\"{key}\":\""))? + key.len() + 4;
    let mut value = String::new();
    let mut chars = line[start..].chars();
    loop {
        match chars.next()? {
            '"' => return Some(value),
            '\\' => match chars.next()? {
                '"' => value.push('"'),
                '\\' => value.push('\\'),
                '/' => value.push('/'),
                'b' => value.push('\u{8}'),
                'f' => value.push('\u{c}'),
                'n' => value.push('\n'),
                'r' => value.push('\r'),
                't' => value.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let unit = u16::from_str_radix(&hex, 16).ok()?;
                    value.push(char::from_u32(u32::from(unit))?);
                }
                _ => return None,
            },
            other => value.push(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::json_string_field;

    /// A line in the form `cargo build --message-format=json` printed for this workspace.
    #[test]
    fn json_string_field_decodes_a_windows_path() {
        let line = r#"{"reason":"compiler-artifact","package_id":"path+file:///P:/x#overlay-lock@0.1.0","filenames":["P:\\x\\target\\release\\overlay-lock.exe"],"executable":"P:\\x\\target\\release\\overlay-lock.exe","fresh":true}"#;
        assert_eq!(
            json_string_field(line, "executable").as_deref(),
            Some(r"P:\x\target\release\overlay-lock.exe")
        );
    }

    #[test]
    fn json_string_field_decodes_escapes_and_rejects_bad_input() {
        assert_eq!(
            json_string_field(r#"{"k":"a\"b\/c\u0041"}"#, "k").as_deref(),
            Some("a\"b/cA")
        );
        assert_eq!(
            json_string_field(r#"{"executable":null}"#, "executable"),
            None
        );
        assert_eq!(json_string_field(r#"{"k":"no end"#, "k"), None);
        assert_eq!(json_string_field(r#"{"k":"bad \q"}"#, "k"), None);
    }
}
