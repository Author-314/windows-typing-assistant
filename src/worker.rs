use crate::{access::*, engine::*};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{System::Com::*, UI::Accessibility::*};
pub type Shared = Arc<Mutex<Profile>>;
pub static PAUSE: AtomicBool = AtomicBool::new(false);
pub static STATUS: Mutex<&'static str> = Mutex::new("Starting");
struct Pending {
    field: Field,
    word: String,
    to: String,
    undo: bool,
    start: Instant,
}
fn status(value: &'static str, test: bool) {
    let mut old = STATUS.lock().unwrap();
    if *old != value {
        *old = value;
        if test {
            let _ = std::fs::write(
                std::env::current_exe().unwrap().with_extension("status"),
                value,
            );
        }
    }
}
fn remember(p: &Shared, s: &str, undo: bool, test: bool) {
    let mut p = p.lock().unwrap();
    p.learns(s, (!undo) as u8, undo as u8);
    if !test {
        let _ = p.save();
    }
}
pub fn run(profile: Shared, test: bool) {
    let ui: IUIAutomation = unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
        let Ok(ui) = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else {
            status("Accessibility unavailable", test);
            return;
        };
        ui
    };
    let dict = dictionary();
    let mut last: Option<Field> = None;
    let mut pending: Option<Pending> = None;
    let mut tip = crate::ui::Tip::new();
    loop {
        thread::sleep(Duration::from_millis(65));
        let hit = pressed();
        let result = if PAUSE.load(Ordering::Relaxed) {
            Err("Paused")
        } else {
            read(&ui)
        };
        let field = match result {
            Ok(f) => f,
            Err(reason) => {
                if let Some(edit) = pending.take() {
                    unbind();
                    tip.hide();
                    if !edit.undo && reason != "Paused" {
                        remember(&profile, &edit.word, false, test)
                    }
                }
                last = None;
                status(reason, test);
                continue;
            }
        };
        if let Some(edit) = pending.take() {
            if edit.field.same(&ui, &field)
                && field.before == edit.field.before
                && edit.start.elapsed() < Duration::from_secs(5)
            {
                if !hit {
                    pending = Some(edit);
                    continue;
                }
                unbind();
                tip.hide();
                if field.replace(&ui, &edit.word, &edit.to) {
                    if edit.undo {
                        remember(&profile, &edit.to, true, test)
                    }
                    status(
                        if edit.undo {
                            "Undone"
                        } else {
                            "Suggestion accepted"
                        },
                        test,
                    )
                }
                last = None;
                continue;
            }
            unbind();
            tip.hide();
            if !edit.undo
                && (field.before == edit.field.before
                    || field.before.starts_with(&edit.field.before))
            {
                remember(&profile, &edit.word, false, test)
            }
        }
        let prior = last.replace(field.clone());
        let Some(prior) = prior.filter(|p| p.same(&ui, &field)) else {
            status("Ready in chat", test);
            continue;
        };
        if prior.before == field.before {
            continue;
        }
        status("Ready in chat", test);
        let Some(word) = token(&field.before) else {
            continue;
        };
        if !grew(&prior.before, &field.before) {
            continue;
        }
        let action = decide(word, &profile.lock().unwrap(), dict.as_ref());
        let (undo, to) = match action {
            Action::Correct(to) => (true, to),
            Action::Suggest(to) => (false, to),
            Action::Unknown => {
                remember(&profile, word, false, test);
                continue;
            }
            Action::Keep => continue,
        };
        let mut expected = field.clone();
        let (from, to) = if undo {
            if !field.replace(&ui, word, &to) {
                status("Edit cancelled", test);
                continue;
            }
            let offset = field.before.len() - word.len() - 1;
            expected.before.truncate(offset);
            expected.before.push_str(&to);
            expected.before.push(' ');
            expected.before = expected
                .before
                .chars()
                .rev()
                .take(36)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            status("Corrected", test);
            (to, word.to_owned())
        } else {
            status("Suggestion available", test);
            (word.to_owned(), to)
        };
        last = Some(expected.clone());
        if bind(undo) {
            tip.show(&if undo {
                format!("Corrected to {from}   ·   Tab to undo")
            } else {
                format!("Use {to}   ·   F8 to accept")
            });
            pending = Some(Pending {
                field: expected,
                word: from,
                to,
                undo,
                start: Instant::now(),
            });
        } else {
            status("Shortcut unavailable", test)
        }
    }
}

// Only handle small extensions of the prior snapshot, including a sliding
// 36-character window. Ignore deletions, large pastes and unrelated changes.
fn grew(previous: &str, current: &str) -> bool {
    (1..=5).any(|n| {
        let Some((i, _)) = current.char_indices().rev().nth(n - 1) else {
            return false;
        };
        let prefix = &current[..i];
        if current.chars().count() < 36 {
            prefix == previous
        } else {
            previous.ends_with(prefix)
        }
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits() {
        assert!(grew("teh", "teh "));
        assert!(grew("", "teh "));
        assert!(!grew("teh more", "teh "));
        assert!(!grew("hello", "something else teh "));
        assert!(grew(&"x".repeat(36), &format!("{} ", "x".repeat(35))));
    }
}
