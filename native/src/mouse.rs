//! What the mouse sends to a program that asked to hear it.

use alacritty_terminal::term::TermMode;

use crate::term::Held;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Left,
    Middle,
    Right,
    /// none held: the pointer only moved
    None,
    WheelUp,
    WheelDown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Press,
    Release,
    Move,
}

/// The report for a mouse event at a cell, or None if the program didn't ask for that kind.
pub fn report(button: Button, act: Act, (col, row): (usize, usize), held: Held, mode: TermMode) -> Option<Vec<u8>> {
    let asked = match act {
        Act::Move if button == Button::None => TermMode::MOUSE_MOTION,
        Act::Move => TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG,
        _ => TermMode::MOUSE_MODE,
    };
    if !mode.intersects(asked) {
        return None;
    }
    let sgr = mode.contains(TermMode::SGR_MOUSE);
    let which = match button {
        // only SGR says which button came up
        _ if act == Act::Release && !sgr => 3,
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
        Button::None => 3,
        Button::WheelUp => 64,
        Button::WheelDown => 65,
    };
    let code = which + 4 * held.shift as usize + 8 * held.alt as usize + 16 * held.ctrl as usize + 32 * (act == Act::Move) as usize;
    if sgr {
        let end = if act == Act::Release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{};{}{end}", col + 1, row + 1).into_bytes());
    }
    // The older ways add 32 to each number, to make a character of it: one byte, which can't say
    // more than 223, or UTF-8, which stops at two bytes. Past that there is nothing to send.
    let mut out = b"\x1b[M".to_vec();
    for n in [code + 32, col + 33, row + 33] {
        if mode.contains(TermMode::UTF8_MOUSE) {
            let c = char::from_u32(n as u32).filter(|c| c.len_utf8() <= 2)?;
            out.extend(c.encode_utf8(&mut [0; 2]).bytes());
        } else {
            out.push(u8::try_from(n).ok()?);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Held = Held { shift: false, ctrl: false, alt: false };
    const CLICKS: TermMode = TermMode::MOUSE_REPORT_CLICK;

    fn said(button: Button, act: Act, at: (usize, usize), held: Held, mode: TermMode) -> Option<String> {
        report(button, act, at, held, mode).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    #[test]
    fn sgr_says_the_button_the_cell_and_whether_it_came_up() {
        let m = CLICKS | TermMode::SGR_MOUSE;
        assert_eq!(said(Button::Left, Act::Press, (0, 0), NONE, m).unwrap(), "\x1b[<0;1;1M");
        assert_eq!(said(Button::Right, Act::Release, (299, 9), NONE, m).unwrap(), "\x1b[<2;300;10m");
        assert_eq!(said(Button::WheelUp, Act::Press, (4, 5), NONE, m).unwrap(), "\x1b[<64;5;6M");
        assert_eq!(said(Button::Left, Act::Press, (0, 0), Held { ctrl: true, alt: true, shift: true }, m).unwrap(), "\x1b[<28;1;1M");
    }

    #[test]
    fn a_program_hears_only_the_moves_it_asked_for() {
        let sgr = TermMode::SGR_MOUSE;
        let drag = |m| said(Button::Left, Act::Move, (1, 1), NONE, m | sgr);
        let hover = |m| said(Button::None, Act::Move, (1, 1), NONE, m | sgr);
        assert_eq!((drag(CLICKS), hover(CLICKS)), (None, None));
        assert_eq!((drag(TermMode::MOUSE_DRAG), hover(TermMode::MOUSE_DRAG)), (Some("\x1b[<32;2;2M".into()), None));
        assert_eq!(hover(TermMode::MOUSE_MOTION).unwrap(), "\x1b[<35;2;2M");
        assert_eq!(said(Button::Left, Act::Press, (0, 0), NONE, sgr), None);
    }

    #[test]
    fn the_old_encoding_makes_a_byte_of_each_number_and_stops_where_a_byte_does() {
        assert_eq!(report(Button::Left, Act::Press, (0, 1), NONE, CLICKS).unwrap(), b"\x1b[M !\"");
        assert_eq!(report(Button::Left, Act::Release, (0, 0), NONE, CLICKS).unwrap(), b"\x1b[M#!!");
        assert_eq!(report(Button::Left, Act::Press, (222, 0), NONE, CLICKS).unwrap(), [27, b'[', b'M', 32, 255, 33]);
        assert_eq!(report(Button::Left, Act::Press, (223, 0), NONE, CLICKS), None);
    }

    #[test]
    fn the_utf8_encoding_reaches_further() {
        let m = CLICKS | TermMode::UTF8_MOUSE;
        assert_eq!(said(Button::Left, Act::Press, (223, 0), NONE, m).unwrap(), "\x1b[M \u{100}!");
        assert_eq!(said(Button::Left, Act::Press, (2014, 0), NONE, m).unwrap(), "\x1b[M \u{7ff}!");
        assert_eq!(said(Button::Left, Act::Press, (2015, 0), NONE, m), None);
    }
}
