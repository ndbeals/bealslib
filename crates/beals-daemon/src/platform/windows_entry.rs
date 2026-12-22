//! The text a Windows autostart entry is made of, and what `schtasks` answers: no Windows call, so
//! that every OS tests it.

use std::io;

/// The most characters a `Run` value may have (Microsoft's "Run and RunOnce Registry Keys").
const RUN_LIMIT: usize = 260;

/// The `Run` value that starts `program` with `args`.
pub(super) fn run_line(program: &str, args: &[&str]) -> io::Result<String> {
    let line = format!("\"{program}\" {}", arguments(args));
    let line = line.trim_end_matches(' ').to_owned();
    if line.encode_utf16().count() > RUN_LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "the command line is over {RUN_LIMIT} characters, the most Windows starts at sign-in"
            ),
        ));
    }
    Ok(line)
}

/// The program of a `Run` value, and its arguments as they stand.
pub(super) fn split_run_line(line: &str) -> (&str, &str) {
    let line = line.trim_start();
    let (program, args) = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
        // Not one of ours, which are always quoted.
        None => line.split_once(' ').unwrap_or((line, "")),
    };
    (program, args.trim_start())
}

/// `args` as the end of a command line.
fn arguments(args: &[&str]) -> String {
    let quoted: Vec<_> = args.iter().map(|arg| quoted(arg)).collect();
    quoted.join(" ")
}

/// `arg` so that `CommandLineToArgvW` and the C runtime read it back as one argument: backslashes
/// are plain, except before a quote, where they are doubled. `Autostart` lets no tab or newline through.
fn quoted(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '"']) {
        return arg.to_owned();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0;
    for c in arg.chars() {
        if c == '"' {
            out.push_str(&"\\".repeat(backslashes + 1));
        }
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
        out.push(c);
    }
    out.push_str(&"\\".repeat(backslashes));
    out.push('"');
    out
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The task that starts `program` when `user` (a SID) signs in, with all the rights the user has.
///
/// The settings undo Task Scheduler's defaults, which are for background work: not on battery, ended
/// after 72 hours, below normal priority (7), and no second start while the first still runs (a
/// daemon that is on its way out would swallow the start of the next one).
pub(super) fn task_xml(user: &str, program: &str, args: &[&str]) -> String {
    let (user, program) = (escaped(user), escaped(program));
    let arguments = match args {
        [] => String::new(),
        args => format!("<Arguments>{}</Arguments>", escaped(&arguments(args))),
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>Parallel</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec><Command>{program}</Command>{arguments}</Exec>
  </Actions>
</Task>
"#
    )
}

/// What `schtasks /xml` reads: UTF-16LE with a byte order mark.
pub(super) fn utf16_file(xml: &str) -> Vec<u8> {
    let units = std::iter::once(0xFEFF).chain(xml.encode_utf16());
    units.flat_map(u16::to_le_bytes).collect()
}

/// Whether there is a task, from the exit code of `schtasks /query /hresult`. Without `/hresult` it is
/// 1 for every failure, and the text is in the user's language.
pub(super) fn task_found(code: Option<i32>, said: &[u8]) -> io::Result<bool> {
    match code.map(i32::cast_unsigned) {
        Some(0) => Ok(true),
        // No such file, no such folder.
        Some(0x8007_0002 | 0x8007_0003) => Ok(false),
        Some(0x8007_0005) => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "this user may not read the scheduled task",
        )),
        _ => Err(failure("/query", code, said)),
    }
}

/// `schtasks <action>` ended with `code`, not 0, and wrote `said`.
pub(super) fn failure(action: &str, code: Option<i32>, said: &[u8]) -> io::Error {
    let code = code.map_or("no exit code".into(), |code| format!("exit code {code}"));
    let said = String::from_utf8_lossy(said);
    io::Error::other(format!(
        "schtasks {action} failed ({code}): {}",
        said.trim()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"X:\Program Files\R&D\app.exe"; // path-ok

    #[test]
    fn arguments_are_quoted_by_the_c_runtimes_rules() {
        for (arg, want) in [
            ("--instance", "--instance"),
            ("", r#""""#),
            ("two words", r#""two words""#),
            (r"back\slash\", r"back\slash\"),
            (r"a folder\", r#""a folder\\""#),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r#"a\"b"#, r#""a\\\"b""#),
        ] {
            assert_eq!(quoted(arg), want, "{arg}");
        }
    }

    #[test]
    fn a_run_line_splits_back() {
        let line = run_line(EXE, &["--instance", "my work"]).unwrap();
        assert_eq!(line, format!(r#""{EXE}" --instance "my work""#));
        assert_eq!(split_run_line(&line), (EXE, r#"--instance "my work""#));
        let bare = run_line(EXE, &[]).unwrap();
        assert_eq!(bare, format!("\"{EXE}\""));
        assert_eq!(split_run_line(&bare), (EXE, ""));
        // Another program's entry.
        assert_eq!(split_run_line("app.exe -x -y"), ("app.exe", "-x -y"));
        assert_eq!(split_run_line("app.exe"), ("app.exe", ""));
    }

    #[test]
    fn a_run_line_windows_would_not_start_is_refused() {
        let fits = "a".repeat(RUN_LIMIT - EXE.len() - 3);
        assert_eq!(run_line(EXE, &[&fits]).unwrap().len(), RUN_LIMIT);
        let error = run_line(EXE, &[&fits, "b"]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn the_task_starts_the_program_elevated_and_is_never_stopped() {
        let xml = task_xml("S-1-5-21-1", EXE, &["--name", "<a & b>"]);
        for part in [
            r"<Command>X:\Program Files\R&amp;D\app.exe</Command>", // path-ok
            r#"<Arguments>--name "&lt;a &amp; b&gt;"</Arguments>"#,
            "<Enabled>true</Enabled><UserId>S-1-5-21-1</UserId></LogonTrigger>",
            "<RunLevel>HighestAvailable</RunLevel>",
            "<DisallowStartIfOnBatteries>false<",
            "<StopIfGoingOnBatteries>false<",
            "<ExecutionTimeLimit>PT0S<",
        ] {
            assert!(xml.contains(part), "{part} in {xml}");
        }
        assert!(!task_xml("S-1", EXE, &[]).contains("Arguments"));
    }

    #[test]
    fn the_task_file_is_utf16le_with_a_byte_order_mark() {
        assert_eq!(utf16_file("<é"), [0xFF, 0xFE, b'<', 0, 0xE9, 0]);
    }

    #[test]
    fn no_task_is_told_apart_from_a_failed_query() {
        let code = |hresult: u32| Some(hresult.cast_signed());
        assert!(task_found(Some(0), b"").unwrap());
        assert!(!task_found(code(0x8007_0002), b"").unwrap());
        let denied = task_found(code(0x8007_0005), b"").unwrap_err();
        assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);
        for code in [Some(1), None] {
            let error = task_found(code, b"ERROR: broken\r\n").unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::Other);
            assert!(error.to_string().ends_with("ERROR: broken"), "{error}");
        }
    }
}
