#![windows_subsystem = "windows"]
mod access;
mod engine;
mod ui;
mod worker;
use engine::*;
use std::{
    fs,
    ptr::null_mut,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};
use ui::wide;
use windows_sys::Win32::{
    Foundation::*,
    System::{Registry::*, Threading::*},
};
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
fn install() -> std::io::Result<()> {
    fs::create_dir_all(home())?;
    let dest = home().join("TypingAssistant.exe");
    let current = std::env::current_exe()?;
    if current != dest {
        fs::copy(current, &dest)?;
    }
    let value = wide(&format!("\"{}\" --background", dest.display()));
    let code = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(RUN).as_ptr(),
            wide("TypingAssistantRust").as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            (value.len() * 2) as u32,
        )
    };
    if code != 0 {
        return Err(std::io::Error::from_raw_os_error(code as i32));
    }
    Ok(())
}
fn remove_startup() -> std::io::Result<()> {
    let code = unsafe {
        RegDeleteKeyValueW(
            HKEY_CURRENT_USER,
            wide(RUN).as_ptr(),
            wide("TypingAssistantRust").as_ptr(),
        )
    };
    if code != 0 && code != ERROR_FILE_NOT_FOUND {
        return Err(std::io::Error::from_raw_os_error(code as i32));
    }
    Ok(())
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let test = args.iter().any(|v| v == "--test-session");
    let background = args.iter().any(|v| v == "--background");
    unsafe {
        let lock = CreateMutexW(null_mut(), 0, wide("Local\\TypingAssistantRust").as_ptr());
        if lock.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            if !background {
                ui::alert("Typing Assistant is already running. Open it from the taskbar.")
            }
            return;
        }
    }
    let mut p = if test {
        Profile::default()
    } else {
        match Profile::load() {
            Ok(p) => p,
            Err(_) => {
                ui::alert("Cannot read profile.json. Existing settings have been preserved.");
                return;
            }
        }
    };
    if !test && !home().join("profile.json").exists() {
        p.opt(ui::ask("Enable weekly counts of skipped and undone corrections? Only counts are sent when an HTTPS endpoint is configured. Choose No to leave reporting off."));
        if p.save().is_err() {
            ui::alert("Cannot create profile.");
            return;
        }
    }
    if !test
        && args.iter().any(|a| a == "--install")
        && let Err(e) = install()
    {
        ui::alert(&e.to_string());
        return;
    }
    let profile = Arc::new(Mutex::new(p));
    if !test {
        let reports = profile.clone();
        thread::spawn(move || {
            loop {
                reports.lock().unwrap().send_one();
                thread::sleep(Duration::from_secs(3600))
            }
        });
    }
    let shared = profile.clone();
    thread::spawn(move || worker::run(shared, test));
    if test && !args.iter().any(|a| a == "--window") {
        thread::sleep(Duration::from_secs(600));
        return;
    }
    ui::open(profile, background)
}
