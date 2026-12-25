//! Pressing keys, typing text, and the mouse's buttons and wheel, as the user's own would.

use std::io;

use crate::platform;

/// One thing to send with [`send_input`]. What is pressed (`down`) stays pressed until its release is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input<'a> {
    /// A key by its place on the keyboard: a scan code of set 1, `extended` for one with the prefix `E0`.
    /// Games read keys this way.
    Scan {
        code: u16,
        extended: bool,
        down: bool,
    },
    /// A key by Windows' virtual-key code, such as `0xB3` for play/pause.
    Key {
        vk: u16,
        down: bool,
    },
    /// Text as it is, whatever the keyboard's layout, with nothing to release. A line end (`\n`, `\r\n` or
    /// `\r`) presses Enter and `\t` presses Tab, since most apps ignore those as text.
    Text(&'a str),
    Button {
        button: MouseButton,
        down: bool,
    },
    /// 120 is one notch. More than 0 is up, away from the user.
    Wheel(i32),
    /// 120 is one notch. More than 0 is to the right.
    HWheel(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    /// X1, the thumb button that goes back in a browser.
    Back,
    /// X2.
    Forward,
}

/// Sends `inputs` in one call, so that nothing the user presses comes between them.
///
/// An error can come after some of them were sent: release what you pressed. Windows takes the input and
/// drops it, **with no error**, when the window in front belongs to an elevated program and this process
/// isn't elevated.
///
/// # Errors
/// - `Unsupported`: any OS but Windows.
/// - Anything else: Windows took fewer of them, for example because the PC is locked.
pub fn send_input(inputs: &[Input<'_>]) -> io::Result<()> {
    platform::send_input(inputs)
}
