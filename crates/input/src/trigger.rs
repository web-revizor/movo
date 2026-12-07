//! The push-to-talk trigger: modifiers (ctrl, alt, shift, win) plus one main part, a mouse button or a key.
//!
//! Stored as a "+"-joined string: "mouse:x2", "key:124" (F13), "ctrl+mouse:x1", "ctrl+alt+key:68" (Ctrl+Alt+D),
//! "ctrl+win" (modifiers only: the last one is the main part). It fires when the main part goes down while exactly
//! the trigger's modifiers are held, and ends when the main part goes up. The main part's own events are swallowed
//! (the button / key does nothing else); modifiers always pass through.

use texts::{tr, trf};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mod {
    Ctrl,
    Alt,
    Shift,
    Win,
}

pub const MOD_ORDER: [Mod; 4] = [Mod::Ctrl, Mod::Alt, Mod::Shift, Mod::Win];

impl Mod {
    fn bit(self) -> u8 {
        match self {
            Mod::Ctrl => 1,
            Mod::Alt => 2,
            Mod::Shift => 4,
            Mod::Win => 8,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Mod::Ctrl => "ctrl",
            Mod::Alt => "alt",
            Mod::Shift => "shift",
            Mod::Win => "win",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Mod::Ctrl => "Ctrl",
            Mod::Alt => "Alt",
            Mod::Shift => "Shift",
            Mod::Win => "Win",
        }
    }

    /// The modifier a virtual-key code stands for (left, right or either).
    pub fn from_vk(vk: u32) -> Option<Mod> {
        match vk {
            0x10 | 0xA0 | 0xA1 => Some(Mod::Shift),
            0x11 | 0xA2 | 0xA3 => Some(Mod::Ctrl),
            0x12 | 0xA4 | 0xA5 => Some(Mod::Alt),
            0x5B | 0x5C => Some(Mod::Win),
            _ => None,
        }
    }
}

/// A set of modifiers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods(u8);

impl Mods {
    pub fn has(self, m: Mod) -> bool {
        self.0 & m.bit() != 0
    }

    pub fn with(self, m: Mod) -> Mods {
        Mods(self.0 | m.bit())
    }

    pub fn without(self, m: Mod) -> Mods {
        Mods(self.0 & !m.bit())
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    Middle,
    X1,
    X2,
}

/// One input the hooks report: a modifier key, another key (virtual-key code) or a mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Mod(Mod),
    Key(u32),
    Mouse(Button),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Trigger {
    pub mods: Mods,
    pub main: Part,
}

impl Trigger {
    pub fn parse(s: &str) -> Result<Trigger, String> {
        let parts: Vec<String> = s.split('+').map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            return Err("empty trigger".into());
        }
        let mut mods = Mods::default();
        let last = parts.len() - 1;
        let mut main = None;
        for (i, p) in parts.iter().enumerate() {
            let part = parse_part(p)?;
            match (i == last, part) {
                (true, _) => main = Some(part),
                (false, Part::Mod(m)) => mods = mods.with(m),
                (false, _) => return Err(format!("{p} must be the last part of the trigger")),
            }
        }
        let main = main.expect("parts is not empty");
        if let Part::Mod(m) = main {
            mods = mods.without(m);
        }
        Ok(Trigger { mods, main })
    }

    /// The name people see: "Ctrl + Alt + D", "F13", "Бокова кнопка миші X2 (Вперед)".
    pub fn describe(&self) -> String {
        let mut names: Vec<String> = MOD_ORDER.iter().filter(|m| self.mods.has(**m)).map(|m| m.label().to_string()).collect();
        names.push(part_label(self.main));
        names.join(" + ")
    }

    /// The main part is swallowed unless it is a modifier (a modifier-only trigger must not break typing).
    pub fn swallows(&self) -> bool {
        !matches!(self.main, Part::Mod(_))
    }

    pub fn needs_mouse_hook(&self) -> bool {
        matches!(self.main, Part::Mouse(_))
    }

    pub fn needs_keyboard_hook(&self) -> bool {
        !self.mods.is_empty() || !self.needs_mouse_hook()
    }
}

impl fmt::Display for Trigger {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for m in MOD_ORDER {
            if self.mods.has(m) {
                write!(f, "{}+", m.name())?;
            }
        }
        write!(f, "{}", part_code(self.main))
    }
}

fn parse_part(p: &str) -> Result<Part, String> {
    let bad = || format!("bad trigger part {p:?}: use ctrl / alt / shift / win, key:<code> or mouse:x1|x2|middle");
    if let Some(m) = MOD_ORDER.iter().find(|m| m.name() == p) {
        return Ok(Part::Mod(*m));
    }
    if let Some(code) = p.strip_prefix("key:") {
        return code.parse::<u32>().ok().filter(|v| (1..=255).contains(v)).map(Part::Key).ok_or_else(bad);
    }
    match p {
        "mouse:middle" => Ok(Part::Mouse(Button::Middle)),
        "mouse:x1" => Ok(Part::Mouse(Button::X1)),
        "mouse:x2" => Ok(Part::Mouse(Button::X2)),
        _ => Err(bad()),
    }
}

fn part_code(p: Part) -> String {
    match p {
        Part::Mod(m) => m.name().into(),
        Part::Key(vk) => format!("key:{vk}"),
        Part::Mouse(Button::Middle) => "mouse:middle".into(),
        Part::Mouse(Button::X1) => "mouse:x1".into(),
        Part::Mouse(Button::X2) => "mouse:x2".into(),
    }
}

/// The name of one part as people see it.
pub fn part_label(p: Part) -> String {
    match p {
        Part::Mod(m) => m.label().into(),
        Part::Mouse(Button::Middle) => tr("Середня кнопка миші").into(),
        Part::Mouse(Button::X1) => tr("Бокова кнопка миші X1 (Назад)").into(),
        Part::Mouse(Button::X2) => tr("Бокова кнопка миші X2 (Вперед)").into(),
        Part::Key(vk) => key_label(vk),
    }
}

fn key_label(vk: u32) -> String {
    match vk {
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk).map_or_else(String::new, String::from),
        0xAD => tr("Вимкнути звук").into(),
        0xAE => tr("Тихіше").into(),
        0xAF => tr("Гучніше").into(),
        0xB0 => tr("Наступний трек").into(),
        0xB1 => tr("Попередній трек").into(),
        0xB3 => tr("Відтворення / пауза").into(),
        0xA6 => tr("Назад у браузері").into(),
        0xA7 => tr("Вперед у браузері").into(),
        0x13 => "Pause".into(),
        0x91 => "Scroll Lock".into(),
        0x2C => "Print Screen".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "Page Up".into(),
        0x22 => "Page Down".into(),
        0x20 => tr("Пробіл").into(),
        0x0D => "Enter".into(),
        0x1B => "Esc".into(),
        0x09 => "Tab".into(),
        0x08 => "Backspace".into(),
        0x25 => tr("Стрілка вліво").into(),
        0x26 => tr("Стрілка вгору").into(),
        0x27 => tr("Стрілка вправо").into(),
        0x28 => tr("Стрілка вниз").into(),
        0x14 => "Caps Lock".into(),
        0x90 => "Num Lock".into(),
        0x5D => tr("Клавіша меню").into(),
        0xB2 => tr("Зупинити відтворення").into(),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x6A => "Num *".into(),
        0x6B => "Num +".into(),
        0x6D => "Num -".into(),
        0x6E => "Num .".into(),
        0x6F => "Num /".into(),
        _ => layout_char(vk).unwrap_or_else(|| trf("клавіша 0x{}", &[&format!("{vk:02X}")])),
    }
}

/// The character a punctuation key types in the current keyboard layout (";", "[", "Ж"…).
fn layout_char(vk: u32) -> Option<String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};
    if !((0xBA..=0xC0).contains(&vk) || (0xDB..=0xDF).contains(&vk) || vk == 0xE2) {
        return None;
    }
    // SAFETY: a plain lookup; the high bit marks a dead key, the low word is the character.
    let c = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) } & 0xFFFF;
    char::from_u32(c).filter(|c| !c.is_control()).map(|c| c.to_uppercase().collect())
}

/// Alone (without a modifier) these would break typing, so they are not accepted as a trigger.
pub fn is_typing_key(vk: u32) -> bool {
    (0x30..0x5B).contains(&vk) || (0xBA..0xC1).contains(&vk) || (0xDB..0xE0).contains(&vk) || [0x08, 0x09, 0x0D, 0x14, 0x1B, 0x20].contains(&vk)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Press,
    Release,
}

/// Turns hook events into trigger presses and releases.
pub struct Matcher {
    pub trigger: Trigger,
    held: bool,
}

impl Matcher {
    pub fn new(trigger: Trigger) -> Matcher {
        Matcher { trigger, held: false }
    }

    /// `before`: the modifiers held before this event. Returns (swallow the event, press / release of the trigger).
    pub fn handle(&mut self, part: Part, pressed: bool, before: Mods) -> (bool, Option<Edge>) {
        if part != self.trigger.main {
            return (false, None);
        }
        let swallow = self.trigger.swallows();
        match (pressed, self.held) {
            // key auto-repeat sends more downs: only the first counts
            (true, false) if before == self.trigger.mods => {
                self.held = true;
                (swallow, Some(Edge::Press))
            }
            (true, false) => (false, None),
            (true, true) => (swallow, None),
            (false, true) => {
                self.held = false;
                (swallow, Some(Edge::Release))
            }
            (false, false) => (false, None),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LearnEvent {
    /// several buttons / keys besides modifiers were pressed together
    TooMany(usize),
    /// a typing key alone
    Typing(Part),
    /// pressed `count` of `confirm` times in a row
    Candidate { trigger: Trigger, count: usize },
    Done(Trigger),
}

/// Learns the combination pressed `confirm` times in a row: everything held at once, taken when all of it is
/// released.
pub struct Learner {
    confirm: usize,
    down: Vec<Part>,
    peak: Vec<Part>,
    last: Option<Trigger>,
    count: usize,
}

impl Learner {
    pub fn new(confirm: usize) -> Learner {
        Learner { confirm: confirm.max(1), down: vec![], peak: vec![], last: None, count: 0 }
    }

    pub fn feed(&mut self, part: Part, pressed: bool) -> Option<LearnEvent> {
        if pressed {
            if !self.down.contains(&part) {
                self.down.push(part);
                if self.down.len() > self.peak.len() {
                    self.peak = self.down.clone();
                }
            }
            return None;
        }
        let i = self.down.iter().position(|p| *p == part)?;
        self.down.remove(i);
        if !self.down.is_empty() || self.peak.is_empty() {
            return None;
        }
        let peak = std::mem::take(&mut self.peak);
        let mains: Vec<Part> = peak.iter().copied().filter(|p| !matches!(p, Part::Mod(_))).collect();
        let mut mods = Mods::default();
        for p in &peak {
            if let Part::Mod(m) = p {
                mods = mods.with(*m);
            }
        }
        if mains.len() > 1 {
            return Some(LearnEvent::TooMany(mains.len()));
        }
        let main = match mains.first() {
            Some(&Part::Key(vk)) if mods.is_empty() && is_typing_key(vk) => return Some(LearnEvent::Typing(Part::Key(vk))),
            Some(&m) => m,
            // modifiers only: the last one pressed is the main part
            None => *peak.iter().rev().find(|p| matches!(p, Part::Mod(_))).expect("peak holds modifiers"),
        };
        if let Part::Mod(m) = main {
            mods = mods.without(m);
        }
        let trigger = Trigger { mods, main };
        self.count = if self.last == Some(trigger) { self.count + 1 } else { 1 };
        self.last = Some(trigger);
        if self.count >= self.confirm {
            Some(LearnEvent::Done(trigger))
        } else {
            Some(LearnEvent::Candidate { trigger, count: self.count })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Trigger {
        Trigger::parse(s).unwrap()
    }

    /// Feeds (part, pressed) through a Matcher with modifier tracking; returns (edges, swallowed flags).
    fn sim(trig: &str, events: &[(Part, bool)]) -> (Vec<Edge>, Vec<bool>) {
        let mut m = Matcher::new(t(trig));
        let mut mods = Mods::default();
        let (mut edges, mut sw) = (vec![], vec![]);
        for &(p, pressed) in events {
            let before = mods;
            if let Part::Mod(md) = p {
                mods = if pressed { mods.with(md) } else { mods.without(md) };
            }
            let (s, e) = m.handle(p, pressed, before);
            sw.push(s);
            edges.extend(e);
        }
        (edges, sw)
    }

    fn learn(events: &[(Part, bool)], confirm: usize) -> Option<Trigger> {
        let mut l = Learner::new(confirm);
        events.iter().find_map(|&(p, d)| match l.feed(p, d) {
            Some(LearnEvent::Done(t)) => Some(t),
            _ => None,
        })
    }

    const CTRL: Part = Part::Mod(Mod::Ctrl);
    const ALT: Part = Part::Mod(Mod::Alt);
    const WIN: Part = Part::Mod(Mod::Win);
    const X1: Part = Part::Mouse(Button::X1);
    const X2: Part = Part::Mouse(Button::X2);
    const F13: Part = Part::Key(124);
    use Edge::{Press, Release};

    #[test]
    fn parse_and_print() {
        assert_eq!(t("ctrl+mouse:x1"), Trigger { mods: Mods::default().with(Mod::Ctrl), main: X1 });
        assert_eq!(t("Alt + CTRL + key:68").to_string(), "ctrl+alt+key:68");
        assert_eq!(t("ctrl+win"), Trigger { mods: Mods::default().with(Mod::Ctrl), main: WIN });
        assert_eq!(t("mouse:middle").to_string(), "mouse:middle");
    }

    #[test]
    fn parse_rejects_bad_parts() {
        for bad in ["", "+", "hyper+key:1", "key:", "key:abc", "mouse:left", "key:1+ctrl"] {
            assert!(Trigger::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn describe() {
        assert_eq!(t("ctrl+alt+key:68").describe(), "Ctrl + Alt + D");
        assert_eq!(t("key:124").describe(), "F13");
        assert_eq!(t("mouse:x2").describe(), "Бокова кнопка миші X2 (Вперед)");
        assert_eq!(t("ctrl+win").describe(), "Ctrl + Win");
        assert_eq!(t("key:255").describe(), "клавіша 0xFF");
        assert_eq!(t("ctrl+key:39").describe(), "Ctrl + Стрілка вправо");
        assert_eq!(t("alt+key:101").describe(), "Alt + Num 5");
        assert!(!t("ctrl+key:186").describe().contains("0x"), "a punctuation key is named by its character");
    }

    #[test]
    fn x2_alone_fires_and_is_swallowed() {
        assert_eq!(sim("mouse:x2", &[(X2, true), (X2, false)]), (vec![Press, Release], vec![true, true]));
    }

    #[test]
    fn plain_x2_does_not_fire_with_ctrl_held() {
        assert_eq!(sim("mouse:x2", &[(CTRL, true), (X2, true), (X2, false)]).0, vec![]);
    }

    #[test]
    fn ctrl_x1_fires() {
        assert_eq!(
            sim("ctrl+mouse:x1", &[(CTRL, true), (X1, true), (X1, false), (CTRL, false)]),
            (vec![Press, Release], vec![false, true, true, false])
        );
    }

    #[test]
    fn ctrl_x1_without_ctrl_does_not_fire() {
        assert_eq!(sim("ctrl+mouse:x1", &[(X1, true), (X1, false)]).0, vec![]);
    }

    #[test]
    fn key_repeat_counts_once() {
        assert_eq!(sim("key:124", &[(F13, true), (F13, true), (F13, false)]).0, vec![Press, Release]);
    }

    #[test]
    fn modifier_only_trigger_fires_and_is_not_swallowed() {
        assert_eq!(
            sim("ctrl+win", &[(CTRL, true), (WIN, true), (WIN, false), (CTRL, false)]),
            (vec![Press, Release], vec![false, false, false, false])
        );
    }

    #[test]
    fn learn_combinations() {
        assert_eq!(learn(&[(X2, true), (X2, false)], 1), Some(t("mouse:x2")));
        assert_eq!(
            learn(&[(CTRL, true), (ALT, true), (Part::Key(68), true), (Part::Key(68), false), (ALT, false), (CTRL, false)], 1),
            Some(t("ctrl+alt+key:68"))
        );
        assert_eq!(learn(&[(CTRL, true), (WIN, true), (WIN, false), (CTRL, false)], 1), Some(t("ctrl+win")));
    }

    #[test]
    fn learn_refuses_a_typing_key_then_takes_f13() {
        let a = Part::Key(65);
        let mut l = Learner::new(1);
        assert_eq!(l.feed(a, true), None);
        assert_eq!(l.feed(a, false), Some(LearnEvent::Typing(a)));
        assert_eq!(learn(&[(a, true), (a, false), (F13, true), (F13, false)], 1), Some(t("key:124")));
    }

    #[test]
    fn learn_refuses_two_buttons_at_once() {
        let mut l = Learner::new(1);
        l.feed(X1, true);
        l.feed(X2, true);
        l.feed(X1, false);
        assert_eq!(l.feed(X2, false), Some(LearnEvent::TooMany(2)));
    }

    #[test]
    fn learn_needs_the_same_combination_twice_in_a_row() {
        let x2 = [(X2, true), (X2, false)];
        let f13 = [(F13, true), (F13, false)];
        assert_eq!(learn(&x2, 2), None);
        assert_eq!(learn(&[x2, f13, f13].concat(), 2), Some(t("key:124")));
        assert_eq!(learn(&[x2, f13, x2].concat(), 2), None);
    }
}
