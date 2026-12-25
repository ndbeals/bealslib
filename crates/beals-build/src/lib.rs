#![doc = include_str!("../README.md")]

use std::fmt::Write as _;
use std::path::PathBuf;
use std::{env, fs};

use embed_resource::CompilationResult;

const PER_MONITOR_DPI: &str = include_str!("per-monitor-dpi.manifest");

/// What Windows shows of the package's programs. [`embed`](Self::embed) puts it into them.
#[must_use = "nothing is embedded without `embed`"]
pub struct Exe {
    product: String,
    description: String,
    icon: Option<PathBuf>,
    per_monitor_dpi: bool,
}

impl Exe {
    /// `product` is the app's name, the same for all its programs; it is also given as the company, which Task Manager
    /// calls the publisher. `description` is this program's name in Task Manager.
    pub fn new(product: &str, description: &str) -> Self {
        Self {
            product: product.to_owned(),
            description: description.to_owned(),
            icon: None,
            per_monitor_dpi: false,
        }
    }

    /// The `.ico` file, from the package's folder.
    pub fn icon(mut self, path: impl Into<PathBuf>) -> Self {
        self.icon = Some(path.into());
        self
    }

    /// Adds a manifest that makes the program draw sharply on each monitor's own scale. Not for a program with GPUI,
    /// which links its own.
    pub fn per_monitor_dpi(mut self) -> Self {
        self.per_monitor_dpi = true;
        self
    }

    /// Embeds it in all programs of the package if the target is Windows.
    ///
    /// # Panics
    ///
    /// Fails the build if the icon can't be read or the resource compiler refuses the input, and outside a build script.
    pub fn embed(self) {
        println!("cargo:rerun-if-changed=build.rs");
        if let Some(icon) = &self.icon {
            println!("cargo:rerun-if-changed={}", icon.display());
        }
        if var("CARGO_CFG_TARGET_OS") != "windows" {
            return;
        }
        // Next to the script: its text then has no path, which could hold characters that a resource compiler misreads.
        let out = PathBuf::from(var("OUT_DIR"));
        if let Some(icon) = &self.icon {
            fs::copy(icon, out.join("icon.ico"))
                .unwrap_or_else(|e| panic!("the icon {}: {e}", icon.display()));
        }
        fs::write(out.join("exe.manifest"), PER_MONITOR_DPI).unwrap();
        let script = out.join("exe.rc");
        let version = ["MAJOR", "MINOR", "PATCH"].map(|n| var(&format!("CARGO_PKG_VERSION_{n}")));
        fs::write(&script, self.script(&version, &var("CARGO_PKG_VERSION"))).unwrap();
        match embed_resource::compile(&script, embed_resource::NONE) {
            CompilationResult::NotWindows | CompilationResult::Ok => {}
            missing @ CompilationResult::NotAttempted(_) => {
                println!("cargo:warning=no version info and icon in the exe: {missing}");
            }
            failed @ CompilationResult::Failed(_) => panic!("{failed}"),
        }
    }

    /// The resource script.
    fn script(&self, [major, minor, patch]: &[String; 3], version: &str) -> String {
        let mut rc = String::new();
        if self.icon.is_some() {
            rc += "1 ICON \"icon.ico\"\n";
        }
        if self.per_monitor_dpi {
            // CREATEPROCESS_MANIFEST_RESOURCE_ID and RT_MANIFEST.
            rc += "1 24 \"exe.manifest\"\n";
        }
        let [product, description, version] =
            [&self.product, &self.description, version].map(literal);
        // 0x409 and 0x4b0 (1200): US English, UTF-16.
        let _ = write!(
            rc,
            r#"1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", {product}
            VALUE "FileDescription", {description}
            VALUE "FileVersion", {version}
            VALUE "ProductName", {product}
            VALUE "ProductVersion", {version}
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#
        );
        rc
    }
}

fn var(name: &str) -> String {
    env::var(name).unwrap_or_else(|e| panic!("{name}, which Cargo sets for build scripts: {e}"))
}

/// `text` as a wide string of a resource script. The compilers disagree on quotes, backslashes and the file's encoding,
/// so those characters are written as numbers.
fn literal(text: &str) -> String {
    let mut out = String::from("L\"");
    for unit in text.encode_utf16() {
        match u8::try_from(unit) {
            Ok(b) if (b == b' ' || b.is_ascii_graphic()) && b != b'"' && b != b'\\' => {
                out.push(char::from(b));
            }
            _ => {
                let _ = write!(out, "\\x{unit:04x}");
            }
        }
    }
    out + "\""
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(exe: &Exe) -> String {
        exe.script(&["1", "2", "3"].map(str::to_owned), "1.2.3-rc.1")
    }

    #[test]
    fn the_version_info() {
        let rc = script(&Exe::new("Tavo", "Tavo daemon"));
        for line in [
            // Without the pre-release part, which is no number.
            "FILEVERSION 1,2,3,0",
            "PRODUCTVERSION 1,2,3,0",
            r#"VALUE "CompanyName", L"Tavo""#,
            r#"VALUE "FileDescription", L"Tavo daemon""#,
            r#"VALUE "FileVersion", L"1.2.3-rc.1""#,
            r#"VALUE "ProductName", L"Tavo""#,
            r#"VALUE "ProductVersion", L"1.2.3-rc.1""#,
        ] {
            assert!(rc.lines().any(|l| l.trim() == line), "{line} in\n{rc}");
        }
        assert!(!rc.contains("ICON") && !rc.contains("manifest"), "{rc}");
    }

    #[test]
    fn icon_and_manifest_are_resource_1() {
        let rc = script(&Exe::new("a", "b").icon("x/y.ico").per_monitor_dpi());
        assert!(rc.contains("1 ICON \"icon.ico\"\n"), "{rc}");
        assert!(rc.contains("1 24 \"exe.manifest\"\n"), "{rc}");
    }

    #[test]
    fn odd_characters_are_numbers() {
        assert_eq!(
            literal(r#"a "b" c\d é 🎧"#),
            r#"L"a \x0022b\x0022 c\x005cd \x00e9 \xd83c\xdfa7""#
        );
    }

    #[test]
    fn other_targets_get_nothing() {
        let out = tempfile::tempdir().unwrap();
        let vars = [
            ("CARGO_CFG_TARGET_OS", Some("linux".as_ref())),
            ("OUT_DIR", Some(out.path().as_os_str())),
        ];
        // Not even the icon has to be there.
        temp_env::with_vars(vars, || Exe::new("a", "b").icon("missing.ico").embed());
        assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
    }
}
