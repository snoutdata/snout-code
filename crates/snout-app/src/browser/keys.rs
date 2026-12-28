//! Keys as Chromium's debugging protocol names them, from GPUI's.

use gpui::{Keystroke, Modifiers};
use serde_json::{Value, json};

/// The protocol's bits for the modifier keys held.
pub fn modifiers(m: &Modifiers) -> u32 {
    u32::from(m.alt) | u32::from(m.control) << 1 | u32::from(m.platform) << 2 | u32::from(m.shift) << 3
}

/// A key as a page sees it: its `key`, its `code` and its (Windows) key code, with the text it
/// types if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub key: String,
    pub code: String,
    pub number: u32,
    pub text: Option<&'static str>,
}

/// The key that types no character of its own (or a control one): Enter, the arrows, F5.
pub fn named(name: &str) -> Option<Key> {
    let (key, number, text) = match name {
        "enter" => ("Enter", 13, Some("\r")),
        "tab" => ("Tab", 9, None),
        "backspace" => ("Backspace", 8, None),
        "delete" => ("Delete", 46, None),
        "escape" => ("Escape", 27, None),
        "up" => ("ArrowUp", 38, None),
        "down" => ("ArrowDown", 40, None),
        "left" => ("ArrowLeft", 37, None),
        "right" => ("ArrowRight", 39, None),
        "home" => ("Home", 36, None),
        "end" => ("End", 35, None),
        "pageup" => ("PageUp", 33, None),
        "pagedown" => ("PageDown", 34, None),
        "insert" => ("Insert", 45, None),
        _ => {
            let n: u32 = name.strip_prefix('f')?.parse().ok().filter(|n| (1..=24).contains(n))?;
            let key = format!("F{n}");
            return Some(Key { code: key.clone(), key, number: 111 + n, text: None });
        }
    };
    Some(Key { key: key.into(), code: key.into(), number, text })
}

/// The key of a character, on a US keyboard: its `code` and its number.
pub fn character(name: &str) -> Key {
    let c = if name == "space" { ' ' } else { name.chars().next().unwrap_or_default() };
    let (code, number) = match c.to_ascii_lowercase() {
        c @ 'a'..='z' => (format!("Key{}", c.to_ascii_uppercase()), c.to_ascii_uppercase() as u32),
        c @ '0'..='9' => (format!("Digit{c}"), c as u32),
        ' ' => ("Space".into(), 32),
        ';' => ("Semicolon".into(), 186),
        '=' => ("Equal".into(), 187),
        ',' => ("Comma".into(), 188),
        '-' => ("Minus".into(), 189),
        '.' => ("Period".into(), 190),
        '/' => ("Slash".into(), 191),
        '`' => ("Backquote".into(), 192),
        '[' => ("BracketLeft".into(), 219),
        '\\' => ("Backslash".into(), 220),
        ']' => ("BracketRight".into(), 221),
        '\'' => ("Quote".into(), 222),
        // Another keyboard's key (`ç`): the page still gets its character.
        _ => (String::new(), 0),
    };
    Key { key: c.to_string(), code, number, text: None }
}

/// What the key does in a text field on a Mac, where Chromium leaves it to the system to say
/// (and there is no system between us and it): the editing commands' names.
pub fn mac_commands(k: &Keystroke) -> Vec<&'static str> {
    let m = &k.modifiers;
    let select = m.shift;
    let pick = |plain: &'static str, selecting: &'static str| vec![if select { selecting } else { plain }];
    match (k.key.as_str(), m.alt, m.platform) {
        ("left", false, false) => pick("moveLeft", "moveLeftAndModifySelection"),
        ("right", false, false) => pick("moveRight", "moveRightAndModifySelection"),
        ("up", false, false) => pick("moveUp", "moveUpAndModifySelection"),
        ("down", false, false) => pick("moveDown", "moveDownAndModifySelection"),
        ("left", true, false) => pick("moveWordLeft", "moveWordLeftAndModifySelection"),
        ("right", true, false) => pick("moveWordRight", "moveWordRightAndModifySelection"),
        ("up", true, false) => pick("moveParagraphBackward", "moveParagraphBackwardAndModifySelection"),
        ("down", true, false) => pick("moveParagraphForward", "moveParagraphForwardAndModifySelection"),
        ("left", _, true) => pick("moveToLeftEndOfLine", "moveToLeftEndOfLineAndModifySelection"),
        ("right", _, true) => pick("moveToRightEndOfLine", "moveToRightEndOfLineAndModifySelection"),
        ("up", _, true) => pick("moveToBeginningOfDocument", "moveToBeginningOfDocumentAndModifySelection"),
        ("down", _, true) => pick("moveToEndOfDocument", "moveToEndOfDocumentAndModifySelection"),
        ("backspace", true, false) => vec!["deleteWordBackward"],
        ("backspace", _, true) => vec!["deleteToBeginningOfLine"],
        ("backspace", false, false) => vec!["deleteBackward"],
        ("delete", true, false) => vec!["deleteWordForward"],
        ("delete", false, false) => vec!["deleteForward"],
        ("a", false, true) => vec!["selectAll"],
        ("z", false, true) => vec![if select { "redo" } else { "undo" }],
        _ => Vec::new(),
    }
}

/// The message that presses `key` (`Input.dispatchKeyEvent`), typing `text` if it types any.
pub fn press(key: &Key, m: &Modifiers, text: Option<&str>, commands: &[&str], held: bool) -> Value {
    let mut v = json!({
        "type": if text.is_some() { "keyDown" } else { "rawKeyDown" },
        "key": key.key,
        "code": key.code,
        "windowsVirtualKeyCode": key.number,
        "modifiers": modifiers(m),
        "autoRepeat": held,
        "commands": commands,
    });
    if let Some(text) = text {
        v["text"] = text.into();
        v["unmodifiedText"] = text.into();
    }
    v
}

/// The message that lets go of `key`.
pub fn release(key: &Key, m: &Modifiers) -> Value {
    json!({
        "type": "keyUp",
        "key": key.key,
        "code": key.code,
        "windowsVirtualKeyCode": key.number,
        "modifiers": modifiers(m),
    })
}
