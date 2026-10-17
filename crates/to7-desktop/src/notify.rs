//! A system notification when a screenshot is written, which opens it when
//! clicked.
//!
//! The on-screen message says that a screenshot was taken; this says where it
//! went — the on-screen font has no lower case — and takes you to it. The
//! notification is the host's, so it lives in the binary beside the sound
//! card and the menu, and nothing about it is tested: a test that needed a
//! notification centre would not run on a build machine.
//!
//! # One library per platform
//!
//! - **macOS**: `mac-usernotifications`, on `UNUserNotificationCenter`. Not
//!   the older `NSUserNotificationCenter`, which was tried first: its delegate
//!   does not implement `shouldPresentNotification`, so macOS files a
//!   notification from the application in front straight into Notification
//!   Center, and the emulator is always in front when `Cmd`+`S` is pressed.
//!   This one presents it, and reports the click. Used directly rather than
//!   through `notify-rust`, whose 4.18 keeps the call that waits for a click
//!   commented out until its 5.0. The identity is the bundle's own, from
//!   `Info.plist`, so a process that is not a bundle — `cargo run` — raises
//!   nothing.
//! - **Windows**: `notify-rust`, on `WinRT` toasts, under the `AppUserModelID`
//!   the installer puts on the Start menu shortcut (`installer/windows/aumid.nsh`).
//!   A toast under an ID no shortcut carries is dropped by the system, so a
//!   bare `.exe` raises nothing either. A click is reported while the toast is
//!   on screen; one in the Action Center afterwards would need a COM server
//!   registered with the shortcut, which the installer does not set up.
//! - **Linux**: nothing. `notify-rust` would be D-Bus through `zbus`, some
//!   forty crates of async runtime for one toast.
//!
//! # Waiting for the click
//!
//! On a thread per notification, which ends when the notification is clicked
//! or goes away. The event loop never waits on a notification: the answer
//! comes from the system on its own schedule, and both libraries can be
//! waited on from any thread. Sending is another matter on macOS, where it
//! waits for the system to accept the request by running the main run loop,
//! so it happens on the event loop's thread; that is a pause for as long as
//! the system takes, which has not been long enough to notice.

use std::path::Path;

/// What the notification is called; its body is the file's path.
#[cfg(any(target_os = "macos", target_os = "windows"))]
const TITLE: &str = "Screenshot saved";

/// The identity Windows files the toasts under: the `AppUserModelID` the
/// installer sets on the Start menu shortcut, which is also the macOS bundle's
/// `CFBundleIdentifier`. The three must agree.
#[cfg(target_os = "windows")]
const APP_ID: &str = "org.chelonix.rusto770";

/// Notifications can be raised. There is one only where they can.
#[derive(Debug, Clone, Copy)]
pub struct Notifier {
    _private: (),
}

impl Notifier {
    /// A notifier, or `None` where there is nothing to raise notifications
    /// under, which is said on stderr.
    ///
    /// On macOS this also asks for permission, once and on a thread of its
    /// own: the first time, the system puts up a prompt, and nothing here
    /// should wait for an answer. A refusal is not tracked; a notification
    /// sent without permission is dropped by the system, which is the answer.
    #[must_use]
    // Always `Some` on Windows, where nothing can be checked up front; the
    // `Option` is for the other two.
    #[cfg_attr(target_os = "windows", allow(clippy::unnecessary_wraps))]
    pub fn new() -> Option<Self> {
        #[cfg(target_os = "macos")]
        {
            if let Err(e) = mac_usernotifications::check_bundle() {
                eprintln!("no notifications: {e}");
                return None;
            }
            std::thread::spawn(|| {
                if let Err(e) = mac_usernotifications::blocking::request_auth() {
                    eprintln!("no notifications: {e}");
                }
            });
            Some(Self { _private: () })
        }
        #[cfg(target_os = "windows")]
        {
            Some(Self { _private: () })
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            None
        }
    }

    /// Says that a screenshot was written to `path`, and opens it in the
    /// host's default viewer if the notification is clicked.
    ///
    /// A failure to notify is a line on stderr and nothing more: the
    /// screenshot is written either way, and the on-screen message has said
    /// so.
    // The receiver carries nothing: it is the proof that notifications can be
    // raised, which only `new` hands out.
    #[allow(clippy::unused_self)]
    pub fn screenshot(self, path: &Path) {
        #[cfg(target_os = "macos")]
        {
            let handle = match mac_usernotifications::Notification::new()
                .title(TITLE)
                .message(path.display())
                .send_blocking()
            {
                Ok(handle) => handle,
                Err(e) => {
                    eprintln!("no notification: {e}");
                    return;
                }
            };
            let path = path.to_path_buf();
            std::thread::spawn(move || {
                // A click on the body is the default action; a dismissal
                // resolves this too, and ends the thread.
                if let Ok(response) = mac_usernotifications::block_on(handle.response())
                    && response.is_default_action()
                {
                    open(&path);
                }
            });
        }
        #[cfg(target_os = "windows")]
        {
            let mut notification = notify_rust::Notification::new();
            notification
                .summary(TITLE)
                .body(&path.display().to_string())
                .app_id(APP_ID);
            let handle = match notification.show() {
                Ok(handle) => handle,
                Err(e) => {
                    eprintln!("no notification: {e}");
                    return;
                }
            };
            let path = path.to_path_buf();
            std::thread::spawn(move || {
                // Returns when the toast is clicked or goes away; an error is
                // the toast going away without a word, which needs none.
                let _ = handle.wait_for_response(|response: &notify_rust::NotificationResponse| {
                    if response.is_default_action() {
                        open(&path);
                    }
                });
            });
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let _ = path;
    }
}

/// Opens `path` in whatever the host opens a PNG with.
///
/// The host's own command, with the path as an argument and no shell in
/// between, so nothing in the path is ever interpreted: `open` on macOS, which
/// is Preview unless the user chose otherwise, and `explorer` on Windows,
/// which hands a file to its associated application.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn open(path: &Path) {
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(target_os = "windows")]
    let program = "explorer";
    if let Err(e) = std::process::Command::new(program).arg(path).spawn() {
        eprintln!("{}: {e}", path.display());
    }
}
