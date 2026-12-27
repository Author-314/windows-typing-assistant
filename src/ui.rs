use crate::{engine::*, worker::*};
use std::{
    ptr::{null, null_mut},
    sync::{OnceLock, atomic::Ordering},
};
use windows_sys::Win32::{
    Foundation::*, Graphics::Gdi::*, System::LibraryLoader::*, UI::WindowsAndMessaging::*,
};
static PROFILE: OnceLock<Shared> = OnceLock::new();
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn ask(s: &str) -> bool {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(s).as_ptr(),
            wide("Typing Assistant").as_ptr(),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
        ) == IDYES
    }
}
pub fn alert(s: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(s).as_ptr(),
            wide("Typing Assistant").as_ptr(),
            MB_OK,
        );
    }
}
pub struct Tip(HWND);
impl Tip {
    pub fn new() -> Self {
        unsafe {
            let w = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                wide("STATIC").as_ptr(),
                null(),
                WS_POPUP | WS_BORDER | 0x201,
                0,
                0,
                370,
                46,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            SendMessageW(w, WM_SETFONT, GetStockObject(DEFAULT_GUI_FONT) as usize, 1);
            Self(w)
        }
    }
    pub fn show(&mut self, s: &str) {
        unsafe {
            SetWindowTextW(self.0, wide(s).as_ptr());
            SetWindowPos(
                self.0,
                HWND_TOPMOST,
                GetSystemMetrics(SM_CXSCREEN) - 395,
                GetSystemMetrics(SM_CYSCREEN) - 125,
                370,
                46,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            UpdateWindow(self.0);
        }
    }
    pub fn hide(&mut self) {
        unsafe {
            ShowWindow(self.0, SW_HIDE);
        }
    }
}
fn label(w: HWND, id: i32, s: &str) {
    unsafe {
        SetWindowTextW(GetDlgItem(w, id), wide(s).as_ptr());
    }
}
unsafe extern "system" fn proc(w: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_TIMER => {
                label(w, 10, &format!("English   /   {}", *STATUS.lock().unwrap()));
                if let Ok(p) = PROFILE.get().unwrap().try_lock() {
                    label(w, 11, &p.summary());
                    label(
                        w,
                        4,
                        if p.reports {
                            "Turn reports off"
                        } else {
                            "Enable reports"
                        },
                    );
                }
            }
            WM_COMMAND => {
                let id = wp & 65535;
                if id == 1 {
                    let prev = PAUSE.fetch_xor(true, Ordering::Relaxed);
                    label(w, 1, if prev { "Pause" } else { "Resume" });
                } else if id == 5 {
                    ShowWindow(w, SW_MINIMIZE);
                } else if id == 6 {
                    DestroyWindow(w);
                } else if id == 7 {
                    match crate::install() {
                        Ok(()) => alert(
                            "Installed for this Windows account. Typing Assistant will start minimized at sign-in.",
                        ),
                        Err(e) => alert(&e.to_string()),
                    }
                } else if id == 8 {
                    if let Err(e) = crate::remove_startup() {
                        alert(&e.to_string())
                    } else {
                        alert("Automatic startup disabled.")
                    }
                } else if (2..=4).contains(&id) && wp >> 16 == 0 {
                    if id == 3 && !ask("Clear learned and saved words?") {
                        return 0;
                    }
                    let mut p = PROFILE.get().unwrap().lock().unwrap();
                    match id {
                        2 => {
                            let mut buf = [0u16; 64];
                            let n = GetDlgItemTextW(w, 20, buf.as_mut_ptr(), 64);
                            let word = String::from_utf16_lossy(&buf[..n as usize]);
                            if !valid(&word) {
                                drop(p);
                                alert("Enter one English word of 2 to 32 letters.");
                                return 0;
                            }
                            p.learns(&word, 5, 0);
                            label(w, 20, "");
                            label(w, 12, "Saved locally. This spelling will be kept.")
                        }
                        3 => {
                            p.reset();
                            label(w, 12, "Vocabulary cleared.")
                        }
                        _ => {
                            let b = !p.reports;
                            p.opt(b)
                        }
                    }
                    if !std::env::args().any(|a| a == "--test-session") && p.save().is_err() {
                        drop(p);
                        alert("Could not save local settings.")
                    }
                }
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(w, msg, wp, lp),
        }
        0
    }
}
pub fn open(profile: Shared, minimized: bool) {
    let _ = PROFILE.set(profile);
    unsafe {
        let instance = GetModuleHandleW(null());
        let name = wide("TypingAssistantRustWindow");
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_WINDOW + 1) as _,
            ..std::mem::zeroed()
        };
        RegisterClassW(&class);
        let w = CreateWindowExW(
            0,
            name.as_ptr(),
            wide("Typing Assistant").as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            526,
            516,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if w.is_null() {
            return;
        }
        let font = CreateFontW(
            -17,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            wide("Segoe UI").as_ptr(),
        );
        let control = |class: &str, id: i32, text: &str, x, y, width, height| {
            let style = if class == "EDIT" {
                WS_BORDER | WS_TABSTOP | 0x80
            } else if class == "BUTTON" {
                WS_TABSTOP
            } else {
                0
            };
            let h = CreateWindowExW(
                0,
                wide(class).as_ptr(),
                wide(text).as_ptr(),
                WS_VISIBLE | WS_CHILD | style,
                x,
                y,
                width,
                height,
                w,
                id as _,
                instance,
                null(),
            );
            SendMessageW(h, WM_SETFONT, font as usize, 1);
        };
        control("STATIC", 10, "Starting", 22, 21, 340, 28);
        control("BUTTON", 1, "Pause", 374, 13, 110, 36);
        control(
            "STATIC",
            13,
            "Space corrects   ·   Tab undoes   ·   F8 accepts a suggestion",
            22,
            60,
            468,
            26,
        );
        control(
            "STATIC",
            12,
            "Personal dictionary   /   Saved on this PC",
            22,
            107,
            462,
            26,
        );
        control("EDIT", 20, "", 22, 138, 225, 33);
        control("BUTTON", 2, "Save word", 255, 137, 112, 35);
        control("BUTTON", 3, "Reset", 374, 137, 110, 35);
        control("STATIC", 11, "Weekly reports", 22, 201, 470, 26);
        control("BUTTON", 4, "Reports", 22, 231, 155, 36);
        control(
            "STATIC",
            14,
            "Counts only. Sending requires an endpoint.",
            188,
            238,
            313,
            30,
        );
        control(
            "BUTTON",
            7,
            "Install and start at sign-in",
            22,
            290,
            224,
            36,
        );
        control("BUTTON", 8, "Disable automatic startup", 257, 290, 227, 36);
        control("BUTTON", 5, "Minimize", 257, 342, 110, 35);
        control("BUTTON", 6, "Quit", 374, 342, 110, 35);
        control(
            "STATIC",
            15,
            "Practice here     /     Try typing teh followed by Space",
            22,
            393,
            460,
            26,
        );
        control("EDIT", 21, "", 22, 425, 462, 32);
        SetTimer(w, 1, 500, None);
        ShowWindow(
            w,
            if minimized {
                SW_SHOWMINNOACTIVE
            } else {
                SW_SHOW
            },
        );
        let mut m = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(w, &m) == 0 {
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        DeleteObject(font);
    }
}
