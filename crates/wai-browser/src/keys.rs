use cef::sys::cef_event_flags_t as Flags;
use cef::{KeyEvent, KeyEventType};
use gpui_kit::{Keystroke, Modifiers};

/// GPUI modifiers as CEF event flags.
pub(crate) fn modifier_flags(m: &Modifiers) -> u32 {
    [
        (m.shift, Flags::CEF_EVENTFLAG_SHIFT_DOWN),
        (m.control, Flags::CEF_EVENTFLAG_CONTROL_DOWN),
        (m.alt, Flags::CEF_EVENTFLAG_ALT_DOWN),
        (m.platform, Flags::CEF_EVENTFLAG_COMMAND_DOWN),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .fold(0, |acc, (_, f)| acc | flag(f))
}

/// A CEF event flag as the u32 CEF's events carry: bindgen makes the enum i32 on Windows.
#[allow(clippy::unnecessary_cast)]
pub(crate) fn flag(f: Flags) -> u32 {
    f.0 as u32
}

/// An Edit menu command: OSR has no menu to turn ⌘C and friends into commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Edit {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// The Edit command a keystroke means: ⌘ (Ctrl off macOS) alone, ⇧ only for redo, plus c, v, x,
/// a or z.
pub(crate) fn edit_command(k: &Keystroke) -> Option<Edit> {
    let m = &k.modifiers;
    let (primary, other) = if cfg!(target_os = "macos") {
        (m.platform, m.control)
    } else {
        (m.control, m.platform)
    };
    if !primary || other || m.alt || m.function {
        return None;
    }
    match (k.key.as_str(), m.shift) {
        ("z", true) => Some(Edit::Redo),
        (_, true) => None,
        ("z", false) => Some(Edit::Undo),
        ("x", false) => Some(Edit::Cut),
        ("c", false) => Some(Edit::Copy),
        ("v", false) => Some(Edit::Paste),
        ("a", false) => Some(Edit::SelectAll),
        _ => None,
    }
}

/// (Windows virtual key code, macOS virtual key code, Windows scan code) for a GPUI key name.
/// Chromium on macOS rebuilds the NSEvent from the macOS code; on Windows the scan code gives
/// `KeyboardEvent.code`. An E0 scan code is an extended key.
fn codes(key: &str) -> Option<(i32, i32, i32)> {
    const LETTERS: [(i32, i32); 26] = [
        (0x00, 0x1E),
        (0x0B, 0x30),
        (0x08, 0x2E),
        (0x02, 0x20),
        (0x0E, 0x12),
        (0x03, 0x21),
        (0x05, 0x22),
        (0x04, 0x23),
        (0x22, 0x17),
        (0x26, 0x24),
        (0x28, 0x25),
        (0x25, 0x26),
        (0x2E, 0x32),
        (0x2D, 0x31),
        (0x1F, 0x18),
        (0x23, 0x19),
        (0x0C, 0x10),
        (0x0F, 0x13),
        (0x01, 0x1F),
        (0x11, 0x14),
        (0x20, 0x16),
        (0x09, 0x2F),
        (0x0D, 0x11),
        (0x07, 0x2D),
        (0x10, 0x15),
        (0x06, 0x2C),
    ];
    const DIGITS: [(i32, i32); 10] = [
        (0x1D, 0x0B),
        (0x12, 0x02),
        (0x13, 0x03),
        (0x14, 0x04),
        (0x15, 0x05),
        (0x17, 0x06),
        (0x16, 0x07),
        (0x1A, 0x08),
        (0x1C, 0x09),
        (0x19, 0x0A),
    ];
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        let c = c.to_ascii_lowercase();
        return match c {
            'a'..='z' => {
                let (mac, scan) = LETTERS[(c as u8 - b'a') as usize];
                Some((c.to_ascii_uppercase() as i32, mac, scan))
            }
            '0'..='9' => {
                let (mac, scan) = DIGITS[(c as u8 - b'0') as usize];
                Some((c as i32, mac, scan))
            }
            '-' => Some((0xBD, 0x1B, 0x0C)),
            '=' => Some((0xBB, 0x18, 0x0D)),
            '[' => Some((0xDB, 0x21, 0x1A)),
            ']' => Some((0xDD, 0x1E, 0x1B)),
            '\\' => Some((0xDC, 0x2A, 0x2B)),
            ';' => Some((0xBA, 0x29, 0x27)),
            '\'' => Some((0xDE, 0x27, 0x28)),
            ',' => Some((0xBC, 0x2B, 0x33)),
            '.' => Some((0xBE, 0x2F, 0x34)),
            '/' => Some((0xBF, 0x2C, 0x35)),
            '`' => Some((0xC0, 0x32, 0x29)),
            _ => None,
        };
    }
    Some(match key {
        "enter" => (0x0D, 0x24, 0x1C),
        "backspace" => (0x08, 0x33, 0x0E),
        "tab" => (0x09, 0x30, 0x0F),
        "escape" => (0x1B, 0x35, 0x01),
        "space" => (0x20, 0x31, 0x39),
        "left" => (0x25, 0x7B, 0xE04B),
        "up" => (0x26, 0x7E, 0xE048),
        "right" => (0x27, 0x7C, 0xE04D),
        "down" => (0x28, 0x7D, 0xE050),
        "delete" => (0x2E, 0x75, 0xE053),
        "home" => (0x24, 0x73, 0xE047),
        "end" => (0x23, 0x77, 0xE04F),
        "pageup" => (0x21, 0x74, 0xE049),
        "pagedown" => (0x22, 0x79, 0xE051),
        _ => return None,
    })
}

/// A Windows key message's lParam for a scan code: repeat count 1, the code in bits 16-23 and
/// bit 24 for an extended (E0) key. CEF hands it to Chromium as the message's lParam.
fn lparam(scan: i32) -> i32 {
    let extended = (scan >> 8 == 0xE0) as i32;
    1 | (scan & 0xFF) << 16 | extended << 24
}

/// The character a keystroke types, if any. Command and control chords type nothing.
fn typed(ks: &Keystroke) -> Option<u16> {
    if ks.modifiers.platform || ks.modifiers.control {
        return None;
    }
    let text = match (&ks.key_char, ks.key.as_str()) {
        (Some(c), _) => c.clone(),
        (None, "enter") => "\r".into(),
        (None, "space") => " ".into(),
        (None, k) if k.chars().count() == 1 && ks.modifiers.shift => k.to_uppercase(),
        (None, k) if k.chars().count() == 1 => k.into(),
        _ => return None,
    };
    let mut units = text.encode_utf16();
    match (units.next(), units.next()) {
        (Some(u), None) => Some(u),
        _ => None, // ponytail: multi-unit text (emoji, IME) needs ImeCommitText, S1+
    }
}

/// One GPUI keystroke as CEF key events: RAWKEYDOWN, CHAR when it types, KEYUP.
pub fn key_events(ks: &Keystroke) -> Vec<KeyEvent> {
    let (windows, mac, scan) = codes(&ks.key).unwrap_or((0, 0, 0));
    let native = if cfg!(target_os = "macos") {
        mac
    } else {
        lparam(scan)
    };
    let character = typed(ks);
    let base = KeyEvent {
        size: std::mem::size_of::<KeyEvent>(),
        modifiers: modifier_flags(&ks.modifiers),
        windows_key_code: windows,
        native_key_code: native,
        character: character.unwrap_or(0),
        unmodified_character: character.unwrap_or(0),
        ..Default::default()
    };
    let mut out = vec![KeyEvent {
        type_: KeyEventType::RAWKEYDOWN,
        ..base.clone()
    }];
    if character.is_some() {
        out.push(KeyEvent {
            type_: KeyEventType::CHAR,
            ..base.clone()
        });
    }
    out.push(KeyEvent {
        type_: KeyEventType::KEYUP,
        ..base
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cef::KeyEventType;
    use gpui_kit::Keystroke;

    #[test]
    fn edit_shortcuts_become_frame_commands() {
        // ⌘ on macOS, Ctrl elsewhere; the other one is a different chord.
        let (primary, other) = if cfg!(target_os = "macos") {
            ("cmd", "ctrl")
        } else {
            ("ctrl", "cmd")
        };
        // `parse` wants a static str.
        let k = |s: &str| Keystroke::parse(s.replace("primary", primary).leak()).unwrap();
        assert_eq!(edit_command(&k("primary-c")), Some(Edit::Copy));
        assert_eq!(edit_command(&k("primary-v")), Some(Edit::Paste));
        assert_eq!(edit_command(&k("primary-x")), Some(Edit::Cut));
        assert_eq!(edit_command(&k("primary-a")), Some(Edit::SelectAll));
        assert_eq!(edit_command(&k("primary-z")), Some(Edit::Undo));
        assert_eq!(edit_command(&k("primary-shift-z")), Some(Edit::Redo));
        assert_eq!(edit_command(&k("c")), None);
        assert_eq!(edit_command(&k("primary-alt-c")), None);
        assert_eq!(edit_command(&k(&format!("{other}-c"))), None);
        assert_eq!(edit_command(&k(&format!("primary-{other}-c"))), None);
        assert_eq!(edit_command(&k("primary-shift-c")), None);
    }

    #[test]
    fn windows_native_codes_are_key_lparams() {
        // Repeat count 1, the scan code in bits 16-23, bit 24 for an extended (E0) key.
        let lparam_of = |key| lparam(codes(key).unwrap().2);
        assert_eq!(lparam_of("a"), 0x001E_0001);
        assert_eq!(lparam_of("z"), 0x002C_0001);
        assert_eq!(lparam_of("1"), 0x0002_0001);
        assert_eq!(lparam_of("0"), 0x000B_0001);
        assert_eq!(lparam_of("/"), 0x0035_0001);
        assert_eq!(lparam_of("enter"), 0x001C_0001);
        assert_eq!(lparam_of("escape"), 0x0001_0001);
        assert_eq!(lparam_of("left"), 0x014B_0001);
        assert_eq!(lparam_of("delete"), 0x0153_0001);
    }

    #[test]
    fn letters_and_enter_become_cef_key_events() {
        let a = key_events(&Keystroke::parse("a").unwrap());
        assert_eq!(
            a.iter().map(|e| e.type_).collect::<Vec<_>>(),
            [
                KeyEventType::RAWKEYDOWN,
                KeyEventType::CHAR,
                KeyEventType::KEYUP
            ]
        );
        assert_eq!(a[0].windows_key_code, 0x41);
        assert_eq!(a[1].character, 'a' as u16);
        let enter = key_events(&Keystroke::parse("enter").unwrap());
        assert_eq!(enter[0].windows_key_code, 0x0D);
        let native = if cfg!(target_os = "macos") {
            0x24
        } else {
            0x001C_0001
        };
        assert_eq!(enter[0].native_key_code, native);
        let shift_a = key_events(&Keystroke::parse("shift-a").unwrap());
        assert_eq!(shift_a[1].character, 'A' as u16);
    }
}
