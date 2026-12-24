//! Windows command lines as text: no Windows call, so that every OS tests it.

/// `args` as the end of a Windows command line, so that `CommandLineToArgvW` and the C runtime read
/// them back as they are. No argument may have a NUL in it.
///
/// Only for this workspace's other crates.
#[doc(hidden)]
#[must_use]
pub fn windows_arguments(args: &[&str]) -> String {
    let quoted: Vec<_> = args.iter().map(|arg| quoted(arg)).collect();
    quoted.join(" ")
}

/// Backslashes are plain, except before a quote, where they are doubled.
fn quoted(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\u{b}', '"']) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_by_the_c_runtimes_rules() {
        for (arg, want) in [
            ("--instance", "--instance"),
            ("", r#""""#),
            ("two words", r#""two words""#),
            ("a\ttab", "\"a\ttab\""),
            (r"back\slash\", r"back\slash\"),
            (r"a folder\", r#""a folder\\""#),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r#"a\"b"#, r#""a\\\"b""#),
        ] {
            assert_eq!(windows_arguments(&[arg]), want, "{arg}");
        }
        assert_eq!(windows_arguments(&["a", "b c"]), r#"a "b c""#);
        assert_eq!(windows_arguments(&[]), "");
    }
}
