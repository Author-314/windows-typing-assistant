# Windows Typing Assistant

A standalone Rust preview for Windows 11 x64. It uses Windows UI Automation, Windows English spelling suggestions, and a small set of common typo corrections. No browser extension or native messaging host is required.

## Run

Launch the executable, choose whether to collect weekly counts, and try the practice field. Click **Install and start at sign-in** to copy the app into %LOCALAPPDATA%\TypingAssistantRust and register it under the current user's Run key. The app starts minimized on subsequent sign-ins. Running with --install also installs it. Minimize keeps it active. Quit stops it.

- Type **teh** and Space. The expected result is **the**. Tab restores the original word while the correction hint is active.
- Type **enviroment** and Space. F8 accepts **environment**. Ignoring a suggestion leaves the original spelling in place.
- Shortcuts are registered temporarily for up to five seconds. Other apps can reserve the same key. Rapid input, focus changes and accessibility delays can cancel a correction or shortcut.
- Save an English spelling in the personal dictionary to protect it. Two undos or five recognized occurrences of an unfamiliar word also protect that spelling. Reset clears the vocabulary.

Use **Disable automatic startup**, quit, and delete the installed executable to uninstall. Delete the profile folder separately to erase local vocabulary, settings and counts. This preview uses a fresh profile and does not migrate earlier extension data.

## Scope and limitations

Only the active message box is eligible. The app checks the foreground executable, the accessible field name and control type, password and disabled state, and for Brave and Chrome the document URL. It reads up to 36 character units before the caret plus a boundary check. It uses simulated Backspace and Unicode input after rechecking the field. A race with typing or changing focus can still produce an incorrect edit. Use disposable drafts for initial testing. Pause before typing private material. Terminals, source editors and unknown fields are excluded.

| Target | Preview test status |
| --- | --- |
| ChatGPT in Brave | A live correction succeeded. Repeated corrections and Tab undo have been inconsistent. |
| Gemini in Brave | Live prompt reached. Correction unconfirmed. |
| Claude and Antigravity desktop | Composer labels identified. End-to-end keyboard focus unverified. |
| Claude Web and WhatsApp Web | Sign-in or pairing required. |
| Gemini, ChatGPT, Codex and WhatsApp desktop | Compatibility unverified. |
| Chrome | Browser rules included. This build was tested primarily with Brave. |

These are experimental field rules. Different versions, languages, or accessibility providers can leave a supported app inactive. No desktop app is certified for unattended use.

## Local data and reporting

The local profile is a plain JSON file. It includes saved words and counts for individual unfamiliar or undone spellings, which may be sensitive. Full drafts are never written to the profile. The app does not use a global keyboard hook or read the clipboard.

Reporting defaults off. When enabled, skipped and undone counts are grouped by UTC week starting Monday. Completed weeks stay local until an HTTPS receiver URL is provided in endpoint.txt in the profile folder. The sender checks on start and hourly, sending one queued week per check. The POST body contains only two numbers, for example {"skipped":3,"undone":1}. The Idempotency-Key header is unique per weekly delivery. The receiver should deduplicate retries. Turning off reports clears pending counts.

## Build and test

Use stable Rust with the Windows MSVC target, Visual Studio C++ build tools, Windows SDK and CMake for native TLS dependencies.

~~~powershell
cargo test --locked --release
cargo build --locked --release
.\target\release\typing-assistant.exe
~~~

The sender test opens a temporary loopback socket. To test with a temporary in-memory vocabulary and no outgoing reports run with --test-session --window. Without --window the test process exits after ten minutes. Test mode writes a short diagnostic status next to the executable. It does not include typed text. For live testing use a blank, focused, foreground draft, verify the result, then clear it without sending.

