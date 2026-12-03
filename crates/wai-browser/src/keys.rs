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
    .fold(0, |acc, (_, f)| acc | f.0)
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

/// The Edit command a keystroke means: ⌘ alone (⇧ only for redo) plus c, v, x, a or z.
pub(crate) fn edit_command(k: &Keystroke) -> Option<Edit> {
    let m = &k.modifiers;
    if !m.platform || m.control || m.alt || m.function {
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

/// (Windows virtual key code, macOS virtual key code) for a GPUI key name.
/// Chromium on macOS rebuilds the NSEvent from the macOS code, so that one matters most.
fn codes(key: &str) -> Option<(i32, i32)> {
    const LETTERS: [i32; 26] = [
        0x00, 0x0B, 0x08, 0x02, 0x0E, 0x03, 0x05, 0x04, 0x22, 0x26, 0x28, 0x25, 0x2E, 0x2D, 0x1F,
        0x23, 0x0C, 0x0F, 0x01, 0x11, 0x20, 0x09, 0x0D, 0x07, 0x10, 0x06,
    ];
    const DIGITS: [i32; 10] = [0x1D, 0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1A, 0x1C, 0x19];
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        let c = c.to_ascii_lowercase();
        return match c {
            'a'..='z' => Some((
                c.to_ascii_uppercase() as i32,
                LETTERS[(c as u8 - b'a') as usize],
            )),
            '0'..='9' => Some((c as i32, DIGITS[(c as u8 - b'0') as usize])),
            '-' => Some((0xBD, 0x1B)),
            '=' => Some((0xBB, 0x18)),
            '[' => Some((0xDB, 0x21)),
            ']' => Some((0xDD, 0x1E)),
            '\\' => Some((0xDC, 0x2A)),
            ';' => Some((0xBA, 0x29)),
            '\'' => Some((0xDE, 0x27)),
            ',' => Some((0xBC, 0x2B)),
            '.' => Some((0xBE, 0x2F)),
            '/' => Some((0xBF, 0x2C)),
            '`' => Some((0xC0, 0x32)),
            _ => None,
        };
    }
    Some(match key {
        "enter" => (0x0D, 0x24),
        "backspace" => (0x08, 0x33),
        "tab" => (0x09, 0x30),
        "escape" => (0x1B, 0x35),
        "space" => (0x20, 0x31),
        "left" => (0x25, 0x7B),
        "up" => (0x26, 0x7E),
        "right" => (0x27, 0x7C),
        "down" => (0x28, 0x7D),
        "delete" => (0x2E, 0x75),
        "home" => (0x24, 0x73),
        "end" => (0x23, 0x77),
        "pageup" => (0x21, 0x74),
        "pagedown" => (0x22, 0x79),
        _ => return None,
    })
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
    let (windows, native) = codes(&ks.key).unwrap_or((0, 0));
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
        let k = |s| Keystroke::parse(s).unwrap();
        assert_eq!(edit_command(&k("cmd-c")), Some(Edit::Copy));
        assert_eq!(edit_command(&k("cmd-v")), Some(Edit::Paste));
        assert_eq!(edit_command(&k("cmd-x")), Some(Edit::Cut));
        assert_eq!(edit_command(&k("cmd-a")), Some(Edit::SelectAll));
        assert_eq!(edit_command(&k("cmd-z")), Some(Edit::Undo));
        assert_eq!(edit_command(&k("cmd-shift-z")), Some(Edit::Redo));
        assert_eq!(edit_command(&k("c")), None);
        assert_eq!(edit_command(&k("cmd-alt-c")), None);
        assert_eq!(edit_command(&k("ctrl-c")), None);
        assert_eq!(edit_command(&k("cmd-shift-c")), None);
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
        assert_eq!(enter[0].native_key_code, 0x24);
        let shift_a = key_events(&Keystroke::parse("shift-a").unwrap());
        assert_eq!(shift_a[1].character, 'A' as u16);
    }
}
