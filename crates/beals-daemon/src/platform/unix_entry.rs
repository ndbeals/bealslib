//! The file a macOS or Linux autostart entry is: where it goes and what is in it. No system call, so
//! every OS tests both kinds.

#[cfg(any(not(target_os = "macos"), test))]
use std::io;

/// The XDG autostart file that starts `program` with `args` (the Desktop Entry Specification).
#[cfg(any(not(target_os = "macos"), test))]
pub(super) fn desktop_file(name: &str, program: &str, args: &[&str]) -> io::Result<String> {
    if program.contains('=') {
        let why = format!("{program}: a desktop entry can't start a program with a = in its path");
        return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
    }
    let words = std::iter::once(program).chain(args.iter().copied());
    let exec: Vec<_> = words.map(exec_word).collect();
    // Backslashes are escaped once more, as in any value of the file.
    let exec = exec.join(" ").replace('\\', r"\\");
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n"
    ))
}

/// One word of an `Exec` line; `%` starts a field code there.
#[cfg(any(not(target_os = "macos"), test))]
fn exec_word(word: &str) -> String {
    let word = word.replace('%', "%%");
    if !word.is_empty() && !word.contains(|c| " \"'\\><~|&;$*?#()`".contains(c)) {
        return word;
    }
    let mut out = String::from("\"");
    for c in word.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// The launchd agent that starts `program` with `args` when the user signs in.
#[cfg(any(target_os = "macos", test))]
pub(super) fn launch_agent(name: &str, program: &str, args: &[&str]) -> String {
    use super::xml_escaped;
    let words = std::iter::once(program).chain(args.iter().copied());
    let words: String = words
        .map(|word| format!("    <string>{}</string>\n", xml_escaped(word)))
        .collect();
    let name = xml_escaped(name);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{name}</string>
  <key>ProgramArguments</key>
  <array>
{words}  </array>
  <key>RunAtLoad</key>
  <true/>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_file_starts_the_program_with_its_arguments() {
        let text = desktop_file("my app", "/opt/app", &["--instance", "my work"]).unwrap();
        assert_eq!(
            text,
            "[Desktop Entry]\nType=Application\nName=my app\nExec=/opt/app --instance \"my work\"\n"
        );
        let error = desktop_file("app", "/opt/a=b", &[]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    /// Escaped for the `Exec` line, then for the file.
    #[test]
    fn what_an_exec_line_would_read_otherwise_is_escaped() {
        for (arg, want) in [
            ("", r#""""#),
            ("100%", "100%%"),
            ("$HOME", r#""\\$HOME""#),
            (r"a\b", r#""a\\\\b""#),
            (r#"say "hi""#, r#""say \\"hi\\"""#),
        ] {
            let text = desktop_file("app", "/opt/app", &[arg]).unwrap();
            assert!(text.ends_with(&format!("Exec=/opt/app {want}\n")), "{text}");
        }
    }

    #[test]
    fn a_launch_agent_runs_the_program_at_sign_in() {
        let text = launch_agent("my app", "/opt/R&D/app", &["--name", "<a>"]);
        for part in [
            "<key>Label</key>\n  <string>my app</string>",
            "<array>\n    <string>/opt/R&amp;D/app</string>\n    <string>--name</string>\n    <string>&lt;a&gt;</string>\n  </array>",
            "<key>RunAtLoad</key>\n  <true/>",
        ] {
            assert!(text.contains(part), "{part} in {text}");
        }
    }
}
