//! `tinyasr-ptt --learn`: in a console window of its own, shows every press and saves the button pressed twice in a
//! row as the trigger. Started by the app (first start, tray "Змінити кнопку…"); closing the window saves nothing.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use input::trigger::part_label;
use input::{LearnEvent, LearnLine};

use crate::settings::Settings;

pub fn run(settings: &Path) -> Result<(), String> {
    crate::win::own_console();
    println!("Натисни й відпусти кнопку, клавішу або поєднання, яке хочеш тримати для диктування.");
    println!("Кожне натискання з'являється нижче. Натисни те саме двічі поспіль, щоб зберегти. Закрий вікно, щоб скасувати.");
    println!("Якщо твоя кнопка нічого не показує, Windows її не бачить: признач їй клавішу (наприклад F13) у програмі миші.\n");
    let cancel = AtomicBool::new(false);
    let t = input::learn(2, None, &cancel, |line| match line {
        LearnLine::Event(s) => println!("{s}"),
        LearnLine::Step(LearnEvent::TooMany(n)) => println!("   {n} кнопки разом — візьми одну (можна з Ctrl / Alt / Shift / Win)"),
        LearnLine::Step(LearnEvent::Typing(p)) => println!("   {} — звичайна клавіша, вона потрібна для набору; візьми іншу або додай Ctrl / Alt / Win", part_label(*p)),
        LearnLine::Step(LearnEvent::Candidate { trigger, count }) => println!("→ {}  ({count}/2: натисни ще раз, щоб підтвердити, або іншу)", trigger.describe()),
        LearnLine::Step(LearnEvent::Done(_)) => {}
    })?;
    let Some(t) = t else { return Ok(()) };
    let (mut s, _) = Settings::load(settings);
    s.trigger = t.to_string();
    s.save(settings)?;
    println!("\n✓ Збережено: {}. Вікно закриється саме.", t.describe());
    std::thread::sleep(Duration::from_millis(1500));
    Ok(())
}
