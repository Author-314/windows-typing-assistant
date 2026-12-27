//! Windows UI Automation. Read a bounded caret range only in verified composers.
use std::{mem::size_of, ptr::null_mut};
use windows::Win32::UI::Accessibility::*;
use windows_sys::Win32::{
    Foundation::*,
    System::Threading::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

fn accepted(app: &str, url: &str, name: &str) -> bool {
    let service = match app {
        "brave.exe" | "chrome.exe" => match url
            .strip_prefix("https://")
            .and_then(|u| u.split('/').next())
        {
            Some("chatgpt.com") => "chatgpt",
            Some("claude.ai") => "claude",
            Some("web.whatsapp.com") => "whatsapp",
            Some("gemini.google.com") => "gemini",
            _ => return false,
        },
        "chatgpt.exe" => "chatgpt",
        "claude.exe" => "claude",
        "whatsapp.exe" | "whatsapp.root.exe" => "whatsapp",
        "gemini.exe" => "gemini",
        "codex.exe" => "codex",
        "antigravity.exe" => "antigravity",
        _ => return false,
    };
    match service {
        "chatgpt" => matches!(name, "ask chatgpt" | "message chatgpt"),
        "claude" => {
            (app == "claude.exe" && name == "prompt")
                || matches!(
                    name,
                    "write your prompt to claude"
                        | "message claude"
                        | "reply to claude"
                        | "talk to claude"
                )
        }
        "whatsapp" => {
            matches!(name, "type a message" | "type a message here")
                || name.starts_with("type a message to ")
        }
        "gemini" => matches!(name, "ask gemini" | "enter a prompt for gemini"),
        "codex" => matches!(
            name,
            "ask codex" | "message codex" | "ask for follow-up changes"
        ),
        "antigravity" => matches!(
            name,
            "ask agent" | "message agent" | "ask anything" | "message input"
        ),
        _ => false,
    }
}
fn foreground() -> Option<(HWND, String)> {
    unsafe {
        let win = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(win, &mut pid);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buffer = [0u16; 1024];
        let mut n = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut n);
        CloseHandle(process);
        if ok == 0 {
            return None;
        }
        let filename = String::from_utf16_lossy(&buffer[..n as usize])
            .rsplit('\\')
            .next()?
            .to_ascii_lowercase();
        Some((
            win,
            if pid == GetCurrentProcessId() {
                "self".to_owned()
            } else {
                filename
            },
        ))
    }
}
fn site(ui: &IUIAutomation, el: &IUIAutomationElement) -> Option<String> {
    unsafe {
        let walker = ui.ControlViewWalker().ok()?;
        let mut parent = el.clone();
        for _ in 0..24 {
            parent = walker.GetParentElement(&parent).ok()?;
            if parent.CurrentControlType().ok()? == UIA_DocumentControlTypeId {
                let value: IUIAutomationValuePattern =
                    parent.GetCurrentPatternAs(UIA_ValuePatternId).ok()?;
                return Some(value.CurrentValue().ok()?.to_string());
            }
        }
        None
    }
}
#[derive(Clone)]
pub struct Field {
    pub element: IUIAutomationElement,
    pub before: String,
    win: HWND,
}
impl Field {
    pub fn same(&self, ui: &IUIAutomation, b: &Field) -> bool {
        self.win == b.win
            && unsafe {
                ui.CompareElements(&self.element, &b.element)
                    .is_ok_and(|v| v.as_bool())
            }
    }
    pub fn replace(&self, ui: &IUIAutomation, word: &str, new: &str) -> bool {
        let Ok(check) = read(ui) else { return false };
        if !self.same(ui, &check)
            || self.before != check.before
            || crate::engine::token(&check.before) != Some(word)
        {
            return false;
        }
        let mut keys = Vec::new();
        let mut push = |vk, scan, flags| {
            for up in [0, KEYEVENTF_KEYUP] {
                keys.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: vk,
                            wScan: scan,
                            dwFlags: flags | up,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                })
            }
        };
        for _ in 0..=word.len() {
            push(VK_BACK, 0, 0)
        }
        for ch in new.encode_utf16().chain([32]) {
            push(0, ch, KEYEVENTF_UNICODE)
        }
        unsafe {
            if GetForegroundWindow() != self.win
                || [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN, VK_LBUTTON]
                    .iter()
                    .any(|k| GetAsyncKeyState(*k as i32) < 0)
            {
                return false;
            }
            SendInput(keys.len() as u32, keys.as_ptr(), size_of::<INPUT>() as i32)
                == keys.len() as u32
        }
    }
}
// Only used for the application's own Win32 EDIT. Many providers do not
// implement TextPattern for this control. Never use it for external windows.
fn practice_prefix(edit: HWND) -> Result<String, &'static str> {
    unsafe {
        const EM_GETSEL: u32 = 0xb0;
        if edit.is_null() {
            return Err("Missing practice box");
        }
        let mut start = 0u32;
        let mut end = 0u32;
        SendMessageW(
            edit,
            EM_GETSEL,
            (&mut start as *mut u32) as usize,
            (&mut end as *mut u32) as isize,
        );
        if start != end || end as i32 != GetWindowTextLengthW(edit) {
            return Err("Place caret at the end");
        }
        let mut text = vec![0u16; end as usize + 1];
        if GetWindowTextW(edit, text.as_mut_ptr(), text.len() as i32) != end as i32 {
            return Err("Text changed");
        }
        Ok(String::from_utf16_lossy(
            &text[end.saturating_sub(36) as usize..end as usize],
        ))
    }
}
pub fn read(ui: &IUIAutomation) -> Result<Field, &'static str> {
    unsafe {
        let (win, app) = foreground().ok_or("Idle")?;
        if !matches!(
            app.as_str(),
            "brave.exe"
                | "self"
                | "chrome.exe"
                | "chatgpt.exe"
                | "claude.exe"
                | "whatsapp.exe"
                | "whatsapp.root.exe"
                | "gemini.exe"
                | "antigravity.exe"
                | "codex.exe"
        ) {
            return Err("Outside supported apps");
        }
        let el = ui.GetFocusedElement().map_err(|_| "No focus")?;
        if !el.CurrentIsPassword().is_ok_and(|v| !v.as_bool())
            || !el.CurrentIsEnabled().is_ok_and(|v| v.as_bool())
            || !el.CurrentHasKeyboardFocus().is_ok_and(|v| v.as_bool())
            || !(el.CurrentControlType().ok() == Some(UIA_EditControlTypeId)
                || (app == "antigravity.exe"
                    && el.CurrentControlType().ok() == Some(UIA_ComboBoxControlTypeId)
                    && el
                        .CurrentName()
                        .is_ok_and(|s| s.to_string() == "Message input")))
        {
            return Err("Outside an editable chat box");
        }
        let name = el
            .CurrentName()
            .map_err(|_| "Missing field name")?
            .to_string()
            .to_lowercase();
        let aria = el
            .CurrentAriaProperties()
            .map_err(|_| "Missing field metadata")?
            .to_string()
            .to_lowercase();
        if [
            "readonly=true",
            "disabled=true",
            "password",
            "one-time-code",
            "credit-card",
        ]
        .iter()
        .any(|v| aria.contains(v))
        {
            return Err("Protected field");
        }
        let url = if matches!(app.as_str(), "chrome.exe" | "brave.exe") {
            site(ui, &el).ok_or("Unable to verify site")?
        } else {
            String::new()
        };
        if app == "self" {
            if el
                .CurrentAutomationId()
                .map_err(|_| "Not the practice field")?
                .to_string()
                != "21"
            {
                return Err("Settings");
            }
            return Ok(Field {
                element: el,
                win,
                before: practice_prefix(GetDlgItem(win, 21))?,
            });
        } else if !accepted(&app, &url, &name) {
            return Err("Unrecognized message box");
        }
        let pat: IUIAutomationTextPattern = el
            .GetCurrentPatternAs(UIA_TextPatternId)
            .map_err(|_| "No text range")?;
        let ranges = pat.GetSelection().map_err(|_| "No selection")?;
        if ranges.Length().ok() != Some(1) {
            return Err("No single caret");
        }
        let r = ranges.GetElement(0).map_err(|_| "No caret")?;
        let start = TextPatternRangeEndpoint_Start;
        let end = TextPatternRangeEndpoint_End;
        if r.CompareEndpoints(start, &r, end).ok() != Some(0) {
            return Err("Selection active");
        }
        let after = r.Clone().map_err(|_| "No caret copy")?;
        let moved = after
            .MoveEndpointByUnit(end, TextUnit_Character, 1)
            .map_err(|_| "Cannot check boundary")?;
        if moved > 0
            && !after
                .GetText(2)
                .map_err(|_| "No boundary")?
                .to_string()
                .trim()
                .is_empty()
        {
            return Err("Inside a word");
        }
        r.MoveEndpointByUnit(start, TextUnit_Character, -36)
            .map_err(|_| "No previous text")?;
        let before = r
            .GetText(72)
            .map_err(|_| "No accessible text")?
            .to_string()
            .replace('\u{a0}', " ");
        if GetForegroundWindow() != win {
            return Err("Focus changed");
        }
        Ok(Field {
            element: el,
            before,
            win,
        })
    }
}
pub fn unbind() {
    unsafe {
        UnregisterHotKey(null_mut(), 1);
    }
}
pub fn bind(undo: bool) -> bool {
    unsafe {
        RegisterHotKey(
            null_mut(),
            1,
            MOD_NOREPEAT,
            if undo { VK_TAB } else { VK_F8 } as u32,
        ) != 0
    }
}
pub fn pressed() -> bool {
    unsafe {
        let mut msg = std::mem::zeroed();
        let mut hit = false;
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            if msg.message == WM_HOTKEY {
                hit = true
            } else {
                DispatchMessageW(&msg);
            }
        }
        hit
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_edit() {
        use crate::ui::wide;
        unsafe {
            let edit = CreateWindowExW(
                0,
                wide("EDIT").as_ptr(),
                wide("teh ").as_ptr(),
                WS_POPUP,
                0,
                0,
                120,
                30,
                null_mut(),
                null_mut(),
                null_mut(),
                std::ptr::null(),
            );
            assert!(!edit.is_null());
            SendMessageW(edit, 0xb1, 4, 4);
            assert_eq!(practice_prefix(edit).unwrap(), "teh ");
            SendMessageW(edit, 0xb1, 0, 3);
            assert!(practice_prefix(edit).is_err());
            DestroyWindow(edit);
        }
    }
    #[test]
    fn fields() {
        assert!(accepted("brave.exe", "https://chatgpt.com/", "ask chatgpt"));
        assert!(!accepted(
            "brave.exe",
            "https://chatgpt.com.evil/",
            "ask chatgpt"
        ));
        assert!(!accepted("chrome.exe", "https://chatgpt.com/", "search"));
        assert!(!accepted("code.exe", "", "ask agent"));
        assert!(!accepted("antigravity.exe", "", "terminal"));
        assert!(!accepted("codex.exe", "", "password"));
        assert!(accepted("whatsapp.exe", "", "type a message"));
    }
}
