//! `SendInput` (tavo `input/sendinput_win.rs`, PCPanel-rs `os/keys.rs`).
#![allow(unsafe_code)]

use std::io;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE,
    MOUSE_EVENT_FLAGS, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, SendInput, VIRTUAL_KEY,
};

use crate::{Input, MouseButton};

/// Scan codes, the same in every layout.
const ENTER: u16 = 0x1C;
const TAB: u16 = 0x0F;

pub(crate) fn send_input(inputs: &[Input<'_>]) -> io::Result<()> {
    let events = events(inputs);
    if events.is_empty() {
        return Ok(());
    }
    let size = i32::try_from(size_of::<INPUT>()).expect("an INPUT is a few bytes");
    // SAFETY: `events` is a live slice of initialised INPUTs, and the size is that of one.
    let sent = unsafe { SendInput(&events, size) };
    if sent as usize == events.len() {
        return Ok(());
    }
    let why = io::Error::last_os_error();
    let wanted = events.len();
    Err(io::Error::new(
        why.kind(),
        format!("Windows took {sent} of {wanted} inputs: {why}"),
    ))
}

fn events(inputs: &[Input<'_>]) -> Vec<INPUT> {
    let mut events = Vec::with_capacity(inputs.len());
    for input in inputs {
        match *input {
            Input::Scan {
                code,
                extended,
                down,
            } => events.push(scan(code, extended, down)),
            Input::Key { vk, down } => {
                events.push(key(vk, 0, extended_flag(is_extended(vk)), down));
            }
            Input::Text(text) => type_text(text, &mut events),
            Input::Button { button, down } => {
                // X1 and X2 share their flags.
                let (pressed, released, data) = match button {
                    MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
                    MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
                    MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
                    MouseButton::Back => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 1),
                    MouseButton::Forward => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 2),
                };
                events.push(mouse(if down { pressed } else { released }, data));
            }
            Input::Wheel(by) => events.push(mouse(MOUSEEVENTF_WHEEL, by)),
            Input::HWheel(by) => events.push(mouse(MOUSEEVENTF_HWHEEL, by)),
        }
    }
    events
}

fn type_text(text: &str, events: &mut Vec<INPUT>) {
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let code = match c {
            '\r' if chars.peek() == Some(&'\n') => continue,
            '\n' | '\r' => ENTER,
            '\t' => TAB,
            c => {
                for &unit in &*c.encode_utf16(&mut [0; 2]) {
                    events.extend([true, false].map(|down| key(0, unit, KEYEVENTF_UNICODE, down)));
                }
                continue;
            }
        };
        events.extend([true, false].map(|down| scan(code, false, down)));
    }
}

/// The keys whose scan code has the prefix `E0`: arrows and the block above them, the Windows keys, the
/// right-hand modifiers, divide, Num Lock, and the browser and media keys.
fn is_extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2C..=0x2E | 0x5B..=0x5D | 0x6F | 0x90 | 0xA3 | 0xA5..=0xB7)
}

fn extended_flag(extended: bool) -> KEYBD_EVENT_FLAGS {
    if extended {
        KEYEVENTF_EXTENDEDKEY
    } else {
        KEYBD_EVENT_FLAGS(0)
    }
}

fn scan(code: u16, extended: bool, down: bool) -> INPUT {
    key(0, code, KEYEVENTF_SCANCODE | extended_flag(extended), down)
}

fn key(vk: u16, scan: u16, mut flags: KEYBD_EVENT_FLAGS, down: bool) -> INPUT {
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                mouseData: data.cast_unsigned(),
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (vk, scan, flags) of each event, all of them keys.
    fn keys(inputs: &[Input<'_>]) -> Vec<(u16, u16, u32)> {
        let read = |event: &INPUT| {
            assert_eq!(event.r#type, INPUT_KEYBOARD);
            // SAFETY: the type says that the union holds a KEYBDINPUT.
            let key = unsafe { event.Anonymous.ki };
            (key.wVk.0, key.wScan, key.dwFlags.0)
        };
        events(inputs).iter().map(read).collect()
    }

    /// (flags, data) of the one event, a mouse's.
    fn mouse(input: Input<'_>) -> (u32, i32) {
        let events = events(&[input]);
        assert_eq!((events.len(), events[0].r#type), (1, INPUT_MOUSE));
        // SAFETY: the type says that the union holds a MOUSEINPUT.
        let mouse = unsafe { events[0].Anonymous.mi };
        (mouse.dwFlags.0, mouse.mouseData.cast_signed())
    }

    /// Flags: 1 extended, 2 up, 4 Unicode, 8 scan code.
    #[test]
    fn keys_go_by_scan_code_or_by_virtual_key() {
        let scan = |extended, down| Input::Scan {
            code: 0x1D,
            extended,
            down,
        };
        assert_eq!(keys(&[scan(false, true)]), [(0, 0x1D, 8)]);
        assert_eq!(keys(&[scan(true, false)]), [(0, 0x1D, 8 | 1 | 2)]);
        let (ctrl, right_ctrl, play) = (0xA2, 0xA3, 0xB3);
        let key = |vk, down| Input::Key { vk, down };
        assert_eq!(
            keys(&[key(ctrl, true), key(right_ctrl, true), key(play, false)]),
            [(ctrl, 0, 0), (right_ctrl, 0, 1), (play, 0, 1 | 2)]
        );
    }

    #[test]
    fn text_is_typed_unit_by_unit_and_presses_enter_and_tab() {
        let tap = |scan, flags| [(0, scan, flags), (0, scan, flags | 2)];
        let mut units = [0; 2];
        '🎛'.encode_utf16(&mut units);
        assert_eq!(
            keys(&[Input::Text("ß🎛")]),
            [tap(0xDF, 4), tap(units[0], 4), tap(units[1], 4)].concat()
        );
        assert_eq!(
            keys(&[Input::Text("\n\r\n\r\t")]),
            [tap(ENTER, 8), tap(ENTER, 8), tap(ENTER, 8), tap(TAB, 8)].concat()
        );
    }

    #[test]
    fn mouse_buttons_and_wheels() {
        let button = |button, down| mouse(Input::Button { button, down });
        assert_eq!(button(MouseButton::Left, true), (0x2, 0));
        assert_eq!(button(MouseButton::Right, false), (0x10, 0));
        assert_eq!(button(MouseButton::Middle, true), (0x20, 0));
        assert_eq!(button(MouseButton::Back, true), (0x80, 1));
        assert_eq!(button(MouseButton::Forward, false), (0x100, 2));
        assert_eq!(mouse(Input::Wheel(-120)), (0x800, -120));
        assert_eq!(mouse(Input::HWheel(120)), (0x1000, 120));
    }

    #[test]
    fn nothing_to_send_is_fine() {
        send_input(&[]).unwrap();
        send_input(&[Input::Text("")]).unwrap();
    }
}
