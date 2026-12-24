#[cfg(unix)]
pub(crate) mod unix;
#[cfg(any(unix, test))]
mod unix_entry;
#[cfg(windows)]
pub(crate) mod windows;
#[cfg(any(windows, test))]
mod windows_entry;

#[cfg(unix)]
pub(crate) use unix::{
    Proof, entry_registered, is_crash, register_entry, start_entry, unregister_entry,
};
#[cfg(windows)]
pub(crate) use windows::{
    Proof, entry_registered, is_crash, register_entry, start_entry, unregister_entry,
};

/// `text` as the text of an XML element.
#[cfg(any(windows, target_os = "macos", test))]
fn xml_escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
