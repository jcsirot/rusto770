//! The window and the event pump, and nothing else.
//!
//! Creates the window, hands it a buffer, and turns the event loop's callbacks
//! into calls on the machine. The scaling, the pacing and the key mapping are
//! in the library beside this file. Design notes are in `docs/to7-desktop.md`.
//!
//! Read `README.md` in this directory for how to run it.

// A release build for Windows is a GUI program; debug builds keep the console.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use clap::Parser;
use pixels::{Pixels, SurfaceTexture};
use to7_core::{Machine, System};
use to7_desktop::files::{self, NoScreenshotDir};
use to7_desktop::keymap::{self, Host, Modifier, Named};
use to7_desktop::osd::{self, Osd};
use to7_desktop::pace::{self, Pace};
use to7_desktop::scale;
use to7_desktop::states::{self, Shelf};
use to7_desktop::transport::{self, Deck};
use to7_files::savestate::{self, SaveState, Slot};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

mod notify;
mod speaker;

/// A TO7/70, in a window.
#[derive(Debug, Parser)]
// `-V` gives the version alone, and `--version` gives the About box's own
// words, `about::BODY`. `name` is `rusto770` for the usage line and the
// version's first word.
#[command(
    name = to7_desktop::about::NAME,
    version,
    about,
    long_version = to7_desktop::about::BODY
)]
struct Options {
    /// A MAME romset zip holding the monitor and the MC6846's ROM, instead of
    /// the ones built in.
    ///
    /// See `bundled/README.md` for those, and whose they are.
    #[arg(long, value_name = "ZIP")]
    romset: Option<PathBuf>,

    /// A `.m7` cartridge image to put in the slot.
    #[arg(long, value_name = "IMAGE")]
    cartridge: Option<PathBuf>,

    /// A `.k7` cassette image to put in the reader, for BASIC's `LOAD`.
    ///
    /// The tape is rewound and the motor is off until a program asks for it,
    /// so it can be given at start-up whatever the machine does afterwards.
    /// Like the ROMs, a `.k7` of real software is not in this repository.
    #[arg(long, value_name = "IMAGE")]
    cassette: Option<PathBuf>,

    /// Where save states are kept, instead of the user's data directory.
    ///
    /// By default they go in `rusto770/saves` inside the platform's own data
    /// directory — see this crate's `README.md`. Slots belong to a
    /// configuration, so one directory can hold several ROM and cartridge
    /// pairs' slots side by side.
    #[arg(long, value_name = "DIR")]
    save_dir: Option<PathBuf>,

    /// Where screenshots are written, instead of the user's pictures
    /// directory.
    ///
    /// By default they go in `rusto770` inside the platform's own pictures
    /// directory — see this crate's `README.md`.
    #[arg(long, value_name = "DIR")]
    screenshot_dir: Option<PathBuf>,

    /// The starting scale factor. The window is resizable and refits itself
    /// whatever this is.
    #[arg(long, default_value_t = DEFAULT_SCALE, value_parser = clap::value_parser!(u32).range(1..=16))]
    scale: u32,

    /// Starts with the sound off. `Cmd`+`U` turns it back on.
    #[arg(long)]
    mute: bool,
}

/// How big the window starts: 4x, which is 1280 x 800.
const DEFAULT_SCALE: u32 = 4;

/// Attaches the standard streams to the console the program was started from.
///
/// With no parent console, as after a double-click, the call fails and
/// nothing is attached. Its argument is a process id (`ATTACH_PARENT_PROCESS`),
/// not a pointer or a handle, so the call cannot touch memory it does not own.
#[cfg(all(target_os = "windows", not(debug_assertions)))]
#[allow(unsafe_code)]
fn attach_parent_console() {
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    // SAFETY: `AttachConsole` reads a process id and nothing else; see above.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(all(target_os = "windows", not(debug_assertions)))]
    attach_parent_console();

    let options = Options::parse();

    let roms = match options.romset.as_deref() {
        Some(path) => to7_files::romset::load(path)?,
        None => to7_desktop::bundled::roms(),
    };
    let cartridge = options
        .cartridge
        .as_deref()
        .map(to7_files::Image::load)
        .transpose()?;
    let cassette = options
        .cassette
        .as_deref()
        .map(to7_files::k7::load)
        .transpose()?;
    if let Some(k7) = &cassette {
        report(k7);
    }
    let save_dir = states::save_dir(options.save_dir.as_deref(), dirs::data_dir());
    let screenshot_dir =
        files::screenshot_dir(options.screenshot_dir.as_deref(), dirs::picture_dir());

    let event_loop = EventLoop::new()?;
    // `about_to_wait` decides how long to give the host between frames.
    event_loop.set_control_flow(ControlFlow::Poll);
    event_loop.run_app(&mut Emulator::new(
        roms,
        cartridge,
        Deck::new(cassette.as_ref()),
        save_dir,
        screenshot_dir,
        options.scale,
        options.mute,
    ))?;
    Ok(())
}

/// Says what is on a tape and what is wrong with it: the program names on
/// stdout, the defects on stderr. Nothing is refused; see `to7_files::k7`.
fn report(k7: &to7_files::K7) {
    for program in k7.programs() {
        println!("cassette: {}.{}", program.name, program.extension);
    }
    if k7.leading > 0 || k7.irregular_filler > 0 {
        eprintln!(
            "cassette: {} byte(s) skipped before the leader, {} filler byte(s) other than $FF",
            k7.leading, k7.irregular_filler
        );
    }
    // Not a defect: the stretches that are not blocks are put on the tape as
    // they are.
    if !k7.raw.is_empty() {
        println!(
            "cassette: {} byte(s) in {} stretch(es) that are not blocks, put on the \
             tape as they are — a loader of the tape's own reads them",
            k7.raw_bytes(),
            k7.raw.len()
        );
    }
    let damaged = k7.damaged();
    if !damaged.is_empty() {
        eprintln!(
            "cassette: {} block(s) with a checksum that does not match — BASIC will \
             report an I/O error when it reads them",
            damaged.len()
        );
    }
}

/// A machine with the ROMs and whatever is in the slot and the reader. The tape
/// goes in through [`to7_desktop::transport::Deck::fit`].
fn build(roms: &to7_files::Roms, cartridge: Option<&to7_files::Image>, deck: &Deck) -> Machine {
    let mut machine = Machine::with_cartridge(
        &roms.monitor,
        &roms.mc6846,
        cartridge.map(to7_files::Image::cartridge),
    );
    deck.fit(&mut machine);
    machine
}

/// The keys the frontend keeps for itself.
///
/// None of them is a Thomson key — `keymap`'s `no_reserved_key_is_in_the_table`
/// is what keeps that true — so nothing here can also type a character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    /// Build the machine again from the same ROMs and the same cartridge.
    ///
    /// On `Escape`. See [`keymap::RESERVED`].
    Reset,
    /// Mute the audio output.
    Mute,
    /// Borderless fullscreen, on and off.
    Fullscreen,
    /// Write the frame as the same PNG the tools produce.
    Screenshot,
    /// Say what this program is, and which version of it this is.
    About,
    /// Freeze the machine into a numbered slot of this configuration.
    SaveState(Slot),
    /// Put the machine back as a slot of this configuration froze it.
    LoadState(Slot),
    /// Put the recording head down on the tape, or lift it.
    Record,
    /// Wind the tape back to its start.
    Rewind,
    /// Put a fresh blank tape in, to record on.
    BlankTape,
    /// Take the tape out.
    Eject,
    /// Write what is on the tape out as a `.k7`.
    SaveCassette,
    /// Take the cartridge out, which starts the machine again.
    EjectCartridge,
}

/// What a bare host key does, if it is one of ours.
///
/// Takes a [`Host`] rather than a `winit` key so that it and
/// [`keymap::RESERVED`] can be checked against each other; see
/// `every_reserved_key_does_something`.
const fn command(host: Host) -> Option<Command> {
    match host {
        Host::Named(Named::Escape) => Some(Command::Reset),
        _ => None,
    }
}

/// The modifier that turns a key into one of the frontend's own.
///
/// The command key on a Mac, the Windows key elsewhere. The TO7/70 has no
/// counterpart to it, so nothing is taken away from the machine by claiming it.
const COMMAND_MODIFIER: ModifiersState = ModifiersState::SUPER;

/// Whether a key pressed with `modifiers` down is the frontend's rather than
/// the machine's.
///
/// All of it, whatever else is held, so `Cmd`+`1` loads a slot and types
/// nothing.
const fn for_the_frontend(modifiers: ModifiersState) -> bool {
    modifiers.contains(COMMAND_MODIFIER)
}

/// The modifier that, added to [`COMMAND_MODIFIER`], makes a digit save its
/// slot instead of loading it.
///
/// `Option` on a Mac, `Alt` elsewhere. Not shift: `Cmd`+`Shift`+`3`, `4` and
/// `5` are the Mac's screenshots and never reach the window.
const SAVE_MODIFIER: ModifiersState = ModifiersState::ALT;

/// What a key held with [`COMMAND_MODIFIER`] does, given everything else that
/// is held.
///
/// Matched on where the key **is**, not on what it produces.
const fn shortcut(code: KeyCode, modifiers: ModifiersState) -> Option<Command> {
    match code {
        KeyCode::KeyU => Some(Command::Mute),
        KeyCode::KeyF => Some(Command::Fullscreen),
        KeyCode::KeyS => Some(Command::Screenshot),
        KeyCode::KeyA => Some(Command::About),
        // The deck: Record, Rewind, New blank, Eject, and `K` for the `.k7` it
        // writes.
        KeyCode::KeyR => Some(Command::Record),
        KeyCode::KeyB => Some(Command::Rewind),
        KeyCode::KeyN => Some(Command::BlankTape),
        KeyCode::KeyE => Some(Command::Eject),
        KeyCode::KeyK => Some(Command::SaveCassette),
        // `C` for cartridge: only the way out is on a key.
        KeyCode::KeyC => Some(Command::EjectCartridge),
        _ => match slot_of(code) {
            Some(slot) if modifiers.contains(SAVE_MODIFIER) => Some(Command::SaveState(slot)),
            Some(slot) => Some(Command::LoadState(slot)),
            None => None,
        },
    }
}

/// The slot a key of the digit row names, if it is one. The keypad is not
/// included.
const fn slot_of(code: KeyCode) -> Option<Slot> {
    let number = match code {
        KeyCode::Digit1 => 1,
        KeyCode::Digit2 => 2,
        KeyCode::Digit3 => 3,
        KeyCode::Digit4 => 4,
        KeyCode::Digit5 => 5,
        KeyCode::Digit6 => 6,
        KeyCode::Digit7 => 7,
        KeyCode::Digit8 => 8,
        KeyCode::Digit9 => 9,
        _ => return None,
    };
    Slot::new(number)
}

/// `winit`'s idea of a key, as the table's.
///
/// A translation and nothing more: what a key *means* is decided in `keymap`.
fn host(key: &Key) -> Option<Host> {
    match key {
        // A `Character` of more than one `char` is not one of ours.
        Key::Character(text) => {
            let mut characters = text.chars();
            match (characters.next(), characters.next()) {
                (Some(character), None) => Some(Host::Char(character)),
                _ => None,
            }
        }
        Key::Named(named) => named_host(*named),
        _ => None,
    }
}

/// The named half of the translation, one line per name.
const fn named_host(named: NamedKey) -> Option<Host> {
    let named = match named {
        NamedKey::Enter => Named::Enter,
        NamedKey::Space => Named::Space,
        NamedKey::Backspace => Named::Backspace,
        NamedKey::Escape => Named::Escape,
        NamedKey::Tab => Named::Tab,
        NamedKey::F3 => Named::F3,
        NamedKey::Shift => Named::Shift,
        NamedKey::Control => Named::Control,
        NamedKey::Home => Named::Home,
        NamedKey::ArrowUp => Named::ArrowUp,
        NamedKey::ArrowDown => Named::ArrowDown,
        NamedKey::ArrowLeft => Named::ArrowLeft,
        NamedKey::ArrowRight => Named::ArrowRight,
        NamedKey::F1 => Named::F1,
        NamedKey::F2 => Named::F2,
        _ => return None,
    };
    Some(Host::Named(named))
}

/// The native menu bar, where the platform has one a `winit` window can carry.
///
/// Which entries are usable, and when, is [`to7_desktop::transport::items`],
/// which this module only obeys. Compiled on macOS and Windows only.
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod menu {
    use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
    use to7_desktop::states::{self, SLOTS};
    use to7_desktop::transport::Items;
    use to7_files::savestate::Slot;

    /// What a click on the menu asked for. `Play` and `Record` are the two
    /// states of one head.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Action {
        /// Choose a `.k7` and put it in.
        Insert,
        /// Put a fresh blank tape in.
        Blank,
        /// Take out what is in there.
        Eject,
        /// Write what is on the tape out as a `.k7`.
        Save,
        /// Lift the recording head: playing is not recording.
        Play,
        /// Put the head down, or lift it.
        Record,
        /// Wind back to the start.
        Rewind,
        /// Say what this program is.
        About,
        /// Build the machine again, as `Escape` does.
        Reset,
        /// Choose a `.m7` and put it in the slot, which starts the machine
        /// again.
        InsertCartridge,
        /// Take the cartridge out, which starts the machine again.
        EjectCartridge,
        /// Turn the sound off, or back on, as `Cmd`+`U` does.
        Sound,
        /// Borderless fullscreen, on and off, as `Cmd`+`F` does. Only Windows
        /// has an entry for it.
        #[cfg(target_os = "windows")]
        Fullscreen,
        /// Write the picture out as a PNG, as `Cmd`+`S` does.
        Screenshot,
        /// Leave, as closing the window does. Only Windows has an entry for
        /// it.
        #[cfg(target_os = "windows")]
        Quit,
        /// Freeze the machine into a slot.
        SaveState(Slot),
        /// Put the machine back as a slot froze it.
        LoadState(Slot),
    }

    /// The menu bar, and the items whose state has to be kept up.
    pub struct Bar {
        /// The bar itself; dropping it drops the menu off the window.
        root: Menu,
        about: MenuItem,
        insert: MenuItem,
        blank: MenuItem,
        eject: MenuItem,
        save_cassette: MenuItem,
        play: CheckMenuItem,
        record: CheckMenuItem,
        rewind: MenuItem,
        reset: MenuItem,
        /// `Machine` → `Insert Cartridge…`.
        insert_cartridge: MenuItem,
        /// `Machine` → `Eject Cartridge`, usable while one is in.
        eject_cartridge: MenuItem,
        /// `View` → `Fullscreen`, as `Cmd`+`F` does. Windows only.
        #[cfg(target_os = "windows")]
        fullscreen: MenuItem,
        /// `View` → `Take Screenshot`, as `Cmd`+`S` does.
        screenshot: MenuItem,
        /// `Machine` → `Sound`: ticked while the sound plays, greyed when
        /// there is no sound card to play it on.
        sound: CheckMenuItem,
        /// `File` → `Exit`, which only Windows has.
        #[cfg(target_os = "windows")]
        quit: MenuItem,
        /// `Machine` → `Save State` → one entry per slot, always usable.
        save: [MenuItem; SLOTS],
        /// `Machine` → `Load State` → one entry per slot, usable when the slot
        /// holds something.
        load: [MenuItem; SLOTS],
        /// What was last pushed to the items, so that `set_enabled` is called
        /// only on a change.
        shown: Option<Items>,
        /// The same, for the `Load State` entries.
        shown_slots: Option<[bool; SLOTS]>,
        /// The same, for `Sound`: whether it is ticked, and whether it can be
        /// used at all.
        shown_sound: Option<(bool, bool)>,
        /// The same, for `Eject Cartridge`: whether there is one to eject.
        shown_cartridge: Option<bool>,
    }

    impl std::fmt::Debug for Bar {
        /// By hand: nothing in `muda` derives it.
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Bar")
                .field("shown", &self.shown)
                .finish_non_exhaustive()
        }
    }

    impl Bar {
        /// Builds the bar. `None` if the platform refused any part of it.
        ///
        /// Every item is built, then every submenu is filled, in the order the
        /// bar shows them.
        #[allow(clippy::too_many_lines)]
        pub fn new() -> Option<Self> {
            // Asks for the frontend's own box; see `Emulator::show_about`.
            let about = MenuItem::new(format!("About {}", to7_desktop::about::NAME), true, None);
            let reset = MenuItem::new("Reset Machine", true, None);
            // An ellipsis, because this one asks for a file. Both entries
            // start the machine again.
            let insert_cartridge = MenuItem::new("Insert Cartridge…", true, None);
            // Greyed until `refresh_cartridge` says there is one.
            let eject_cartridge = MenuItem::new("Eject Cartridge", false, None);
            #[cfg(target_os = "windows")]
            let fullscreen = MenuItem::new("Fullscreen", true, None);
            // No ellipsis: it writes a named file without asking. See
            // `Emulator::screenshot`.
            let screenshot = MenuItem::new("Take Screenshot", true, None);
            // Ticked and usable to begin with; `refresh_sound` corrects both.
            let sound = CheckMenuItem::new("Sound", true, true, None);
            let insert = MenuItem::new("Insert Cassette…", true, None);
            let blank = MenuItem::new("New Blank Tape", true, None);
            let eject = MenuItem::new("Eject Cassette", false, None);
            // No ellipsis: it asks for no file. See `Emulator::save_cassette`.
            let save_cassette = MenuItem::new("Save Cassette", false, None);
            // The two states of one head; `refresh` keeps exactly one ticked.
            let play = CheckMenuItem::new("Play", false, true, None);
            let record = CheckMenuItem::new("Record", false, false, None);
            let rewind = MenuItem::new("Rewind", false, None);

            // No accelerators: the shortcuts are `command` and `shortcut` in the
            // parent module.
            let cassette = Submenu::new("Cassette", true);
            cassette
                .append_items(&[
                    &insert,
                    &blank,
                    &eject,
                    &save_cassette,
                    &PredefinedMenuItem::separator(),
                    &play,
                    &record,
                    &rewind,
                ])
                .ok()?;

            // Named by number; only the running configuration's slots are
            // offered.
            let slot_items = |enabled: bool| -> [MenuItem; SLOTS] {
                std::array::from_fn(|i| MenuItem::new(format!("Slot {}", i + 1), enabled, None))
            };
            let save = slot_items(true);
            let load = slot_items(false);
            let save_menu = Submenu::new("Save State", true);
            for item in &save {
                save_menu.append(item).ok()?;
            }
            let load_menu = Submenu::new("Load State", true);
            for item in &load {
                load_menu.append(item).ok()?;
            }
            let machine = Submenu::new("Machine", true);
            machine
                .append_items(&[
                    &reset,
                    &PredefinedMenuItem::separator(),
                    &insert_cartridge,
                    &eject_cartridge,
                    &PredefinedMenuItem::separator(),
                    &sound,
                    &PredefinedMenuItem::separator(),
                    &save_menu,
                    &load_menu,
                ])
                .ok()?;

            // Also reached from the keyboard (`Cmd`+`F` and `Cmd`+`S`, see
            // `shortcut`). `Fullscreen` has no tick. On a Mac AppKit adds its
            // own `Enter Full Screen` after the separator.
            let view = Submenu::new("View", true);
            view.append(&screenshot).ok()?;
            view.append(&PredefinedMenuItem::separator()).ok()?;
            #[cfg(target_os = "windows")]
            view.append(&fullscreen).ok()?;

            let root = Menu::new();
            // On macOS the **first** submenu is the application menu, whatever
            // it is called.
            #[cfg(target_os = "macos")]
            {
                let app = Submenu::new(to7_desktop::about::NAME, true);
                app.append_items(&[
                    &about,
                    &PredefinedMenuItem::separator(),
                    &PredefinedMenuItem::hide(None),
                    &PredefinedMenuItem::separator(),
                    &PredefinedMenuItem::quit(None),
                ])
                .ok()?;
                root.append(&app).ok()?;
            }
            // Windows keeps its way out under `File`, first in the bar.
            #[cfg(target_os = "windows")]
            let quit = {
                let quit = MenuItem::new("Exit", true, None);
                let file = Submenu::new("File", true);
                file.append_items(&[&quit]).ok()?;
                root.append(&file).ok()?;
                quit
            };
            root.append(&machine).ok()?;
            root.append(&view).ok()?;
            root.append(&cassette).ok()?;
            // Windows has no application menu: the About is under `Help`, last.
            #[cfg(target_os = "windows")]
            {
                let help = Submenu::new("Help", true);
                help.append_items(&[&about]).ok()?;
                root.append(&help).ok()?;
            }

            Some(Self {
                root,
                about,
                insert,
                blank,
                eject,
                save_cassette,
                play,
                record,
                rewind,
                reset,
                insert_cartridge,
                eject_cartridge,
                sound,
                #[cfg(target_os = "windows")]
                fullscreen,
                screenshot,
                #[cfg(target_os = "windows")]
                quit,
                save,
                load,
                shown: None,
                shown_slots: None,
                shown_sound: None,
                shown_cartridge: None,
            })
        }

        /// Puts the bar where the platform keeps one.
        ///
        /// On macOS that is the application, not the window, and it can only
        /// be done once `NSApp` exists, so this is called from `resumed`.
        #[allow(unused_variables)]
        pub fn attach(&self, window: &winit::window::Window) {
            #[cfg(target_os = "macos")]
            self.root.init_for_nsapp();

            #[cfg(target_os = "windows")]
            {
                use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
                if let Ok(handle) = window.window_handle()
                    && let RawWindowHandle::Win32(win32) = handle.as_raw()
                {
                    // SAFETY: `init_for_hwnd` requires a valid window
                    // handle. This one comes from `winit`, out of the
                    // `window` borrowed for the length of this call, so it
                    // names a window that exists while the call runs.
                    #[allow(unsafe_code)]
                    let _ = unsafe { self.root.init_for_hwnd(isize::from(win32.hwnd)) };
                }
            }
        }

        /// Makes the items agree with `items`.
        ///
        /// The rule is `transport::items`; this pushes it into the window
        /// system.
        pub fn refresh(&mut self, items: Items) {
            if self.shown == Some(items) {
                return;
            }
            self.insert.set_enabled(items.insert);
            self.blank.set_enabled(items.blank);
            self.eject.set_enabled(items.eject);
            self.save_cassette.set_enabled(items.save);
            self.play.set_enabled(items.play);
            self.record.set_enabled(items.record);
            self.rewind.set_enabled(items.rewind);
            // Exactly one of the two is ticked, and the deck says which.
            self.play.set_checked(!items.recording);
            self.record.set_checked(items.recording);
            self.shown = Some(items);
        }

        /// Greys every `Load State` entry whose slot is empty.
        ///
        /// The rule is `states::Shelf::occupied`; this pushes it into the window
        /// system.
        pub fn refresh_slots(&mut self, occupied: [bool; SLOTS]) {
            if self.shown_slots == Some(occupied) {
                return;
            }
            for (item, &full) in self.load.iter().zip(&occupied) {
                item.set_enabled(full);
            }
            self.shown_slots = Some(occupied);
        }

        /// Ticks `Sound` while the sound plays, and greys it when there is no
        /// sound card.
        pub fn refresh_sound(&mut self, playing: bool, available: bool) {
            if self.shown_sound == Some((playing, available)) {
                return;
            }
            self.sound.set_checked(playing);
            self.sound.set_enabled(available);
            self.shown_sound = Some((playing, available));
        }

        /// Greys `Eject Cartridge` while the slot is empty.
        pub fn refresh_cartridge(&mut self, inserted: bool) {
            if self.shown_cartridge == Some(inserted) {
                return;
            }
            self.eject_cartridge.set_enabled(inserted);
            self.shown_cartridge = Some(inserted);
        }

        /// What was clicked since the last look, if anything. Not blocking:
        /// one `try_recv` per frame.
        pub fn poll(&self) -> Option<Action> {
            let event = MenuEvent::receiver().try_recv().ok()?;
            let id = event.id();
            if id == self.about.id() {
                return Some(Action::About);
            }
            #[cfg(target_os = "windows")]
            if id == self.quit.id() {
                return Some(Action::Quit);
            }
            if id == self.insert.id() {
                return Some(Action::Insert);
            }
            if id == self.blank.id() {
                return Some(Action::Blank);
            }
            if id == self.eject.id() {
                return Some(Action::Eject);
            }
            if id == self.save_cassette.id() {
                return Some(Action::Save);
            }
            if id == self.play.id() {
                return Some(Action::Play);
            }
            if id == self.record.id() {
                return Some(Action::Record);
            }
            if id == self.rewind.id() {
                return Some(Action::Rewind);
            }
            if id == self.reset.id() {
                return Some(Action::Reset);
            }
            if id == self.insert_cartridge.id() {
                return Some(Action::InsertCartridge);
            }
            if id == self.eject_cartridge.id() {
                return Some(Action::EjectCartridge);
            }
            if id == self.sound.id() {
                return Some(Action::Sound);
            }
            #[cfg(target_os = "windows")]
            if id == self.fullscreen.id() {
                return Some(Action::Fullscreen);
            }
            if id == self.screenshot.id() {
                return Some(Action::Screenshot);
            }
            for slot in Slot::all() {
                if id == self.save[states::index(slot)].id() {
                    return Some(Action::SaveState(slot));
                }
                if id == self.load[states::index(slot)].id() {
                    return Some(Action::LoadState(slot));
                }
            }
            None
        }
    }
}

/// A free name in `dir`, stamped with the current second, for a file with
/// nothing of its own to be called after.
fn stamped_path(dir: &Path, extension: &str) -> PathBuf {
    let since_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    files::free_path(dir, &files::stamped_stem(since_epoch), extension)
}

/// The machine, the window it is shown in, and where the loop has got to.
struct Emulator {
    system: System<Machine>,
    /// Kept so the reset key can build the machine again.
    roms: to7_files::Roms,
    cartridge: Option<to7_files::Image>,
    /// The tape, kept for the same reason and rewound by the same key; see
    /// [`Emulator::reset`]. Keeping it and the machine in step is [`Deck`]'s.
    deck: Deck,
    /// Where this configuration's save state slots are kept, and what they
    /// are called.
    shelf: Shelf,
    /// Which of those slots hold something. Looked up at start-up and after
    /// every save.
    occupied: [bool; states::SLOTS],
    /// Set once the event loop has come up.
    window: Option<Arc<Window>>,
    /// Where the picture goes. Its buffer is the window's own size, in
    /// physical pixels: `scale.rs` does the scaling, and `pixels` carries the
    /// result to the GPU.
    pixels: Option<Pixels<'static>>,
    /// The starting scale factor, for the window's initial size only. After
    /// that the window's own size decides, through `scale::fit`.
    scale: u32,
    /// When frame 0 was due. Every deadline is measured from here — see
    /// `pace`.
    start: Instant,
    /// What the host's modifier keys are doing.
    modifiers: ModifiersState,
    /// The surface size the buffer was last sized for.
    surface: (u32, u32),
    /// The frame the loop is about to run.
    frame: u64,
    /// How many cycles the last frame's final instruction ran past its end,
    /// which the next frame counts as already spent. See `pace::run_frame`.
    carry: u32,
    /// How many frames have been given up to a host that fell behind.
    dropped: u64,
    /// Set once the CPU has trapped. The machine stops; the window stays up
    /// showing the last frame, so whatever is on the screen can still be read.
    stopped: bool,
    /// Where the cursor is, in physical pixels of the surface, or `None` once
    /// it has left the window.
    ///
    /// The mouse **is** the light pen: where it is over the picture is where
    /// the pen points.
    cursor: Option<(f64, f64)>,
    /// Whether the left button is down, which is the pen in contact.
    contact: bool,
    /// The title the window is currently wearing, so that `set_title` is
    /// called only on a change.
    title: String,
    /// Whether the cursor is currently the waiting one.
    waiting: bool,
    /// The native menu bar, where there is one. `None` on Linux, and on the
    /// other two if the platform refused to build it.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    menu: Option<menu::Bar>,
    /// The sound card, if there is one to play on. `None` when it could not be
    /// opened.
    speaker: Option<speaker::Speaker>,
    /// The confirmation on screen, if one is still up. See `osd`.
    osd: Osd,
    /// Where screenshots go, or `None` when there is nowhere. See `files`.
    screenshot_dir: Option<PathBuf>,
    /// The host's notifications, where it has any. See `notify`.
    notifier: Option<notify::Notifier>,
}

impl std::fmt::Debug for Emulator {
    /// By hand because neither `Pixels` nor `Window` derives it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Emulator")
            .field("frame", &self.frame)
            .field("dropped", &self.dropped)
            .field("stopped", &self.stopped)
            .field("contact", &self.contact)
            .finish_non_exhaustive()
    }
}

impl Emulator {
    fn new(
        roms: to7_files::Roms,
        cartridge: Option<to7_files::Image>,
        deck: Deck,
        save_dir: Option<PathBuf>,
        screenshot_dir: Option<PathBuf>,
        scale: u32,
        mute: bool,
    ) -> Self {
        let system = System::new(build(&roms, cartridge.as_ref(), &deck));
        let shelf = Shelf::new(
            save_dir,
            &system.bus().fingerprint(),
            cartridge.as_ref().map(|image| image.file.as_str()),
        );
        match shelf.dir() {
            Some(dir) => println!(
                "save states: slots of {} in {}",
                shelf.configuration(),
                dir.display()
            ),
            None => eprintln!("{}", states::NoSaveDir),
        }
        match &screenshot_dir {
            Some(dir) => println!("screenshots: in {}", dir.display()),
            None => eprintln!("{NoScreenshotDir}"),
        }
        let occupied = shelf.occupied();

        let speaker = match speaker::Speaker::open() {
            Ok(mut speaker) => {
                speaker.set_muted(mute);
                Some(speaker)
            }
            Err(e) => {
                eprintln!("no sound: {e}");
                None
            }
        };

        let mut emulator = Self {
            system,
            roms,
            cartridge,
            deck,
            shelf,
            occupied,
            window: None,
            pixels: None,
            scale,
            start: Instant::now(),
            modifiers: ModifiersState::empty(),
            surface: (0, 0),
            frame: 0,
            carry: 0,
            dropped: 0,
            stopped: false,
            cursor: None,
            contact: false,
            title: String::from(transport::TITLE),
            waiting: false,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            menu: menu::Bar::new(),
            speaker,
            osd: Osd::default(),
            screenshot_dir,
            notifier: notify::Notifier::new(),
        };
        emulator.listen();
        emulator
    }

    /// Replaces a speaker whose stream has died with one on whatever the
    /// default output device now is.
    ///
    /// The old speaker is dropped before the new one is opened. The machine is
    /// asked for the new rate through `listen`, and the sound stays off if it
    /// was off. If no device will open, the reason is said and the machine
    /// runs silent.
    fn reopen_a_lost_speaker(&mut self) {
        let Some(muted) = self
            .speaker
            .as_ref()
            .filter(|speaker| speaker.lost())
            .map(speaker::Speaker::muted)
        else {
            return;
        };
        self.speaker = None;
        match speaker::Speaker::open() {
            Ok(mut speaker) => {
                speaker.set_muted(muted);
                self.speaker = Some(speaker);
                self.listen();
            }
            Err(e) => eprintln!("no sound: {e}"),
        }
    }

    /// Asks the machine for samples at the sound card's rate, if there is a
    /// card. Called wherever a machine is built: start-up, a reset, a loaded
    /// save state.
    fn listen(&mut self) {
        if let Some(speaker) = &self.speaker {
            self.system.bus_mut().enable_sound(speaker.rate());
        }
    }

    /// Puts a tape in, from a file chosen in the host's own dialog.
    ///
    /// The same two steps `main` takes for `--cassette`, and the same
    /// `report`. A file the parser refuses is said in a dialog. Cancelling
    /// changes nothing.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn choose_cassette(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Thomson cassette", &["k7", "K7"])
            .set_title("Insert a cassette")
            .pick_file()
        else {
            return;
        };

        match to7_files::k7::load(&path) {
            Ok(k7) => {
                report(&k7);
                self.deck.insert(&k7);
                self.deck.fit(self.system.bus_mut());
            }
            Err(e) => {
                eprintln!("{e}");
                rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Error)
                    .set_title("That is not a cassette this can read")
                    .set_description(e.to_string())
                    .show();
            }
        }
    }

    /// Puts a cartridge in, from a file chosen in the host's own dialog.
    ///
    /// The same loader `--cartridge` uses, so the same refusals: an image that
    /// is not a legal cartridge size is turned away, and the file's name is not
    /// looked at. They are said in a dialog. Cancelling changes nothing.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn choose_cartridge(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Thomson cartridge", &["m7", "M7"])
            .set_title("Insert a cartridge")
            .pick_file()
        else {
            return;
        };
        match to7_files::Image::load(&path) {
            Ok(image) => self.swap_cartridge(Some(image)),
            Err(e) => self.complain("That is not a cartridge this can read", &e.to_string()),
        }
    }

    /// Replaces what is in the slot — or empties it — and starts the machine
    /// again with it.
    ///
    /// A reset. The tape goes through the same `take_back` and `fit` as for
    /// any reset, so it is rewound and a recording in progress is not lost.
    ///
    /// **The save state slots change with it.** They belong to a
    /// configuration, which names the cartridge, so the shelf is rebuilt: the
    /// slots on offer are those of the new pair. The old pair's files are left
    /// where they were.
    fn swap_cartridge(&mut self, cartridge: Option<to7_files::Image>) {
        if cartridge.is_none() && self.cartridge.is_none() {
            return;
        }
        self.cartridge = cartridge;
        self.reset();
        self.shelf = Shelf::new(
            self.shelf.dir().map(Path::to_path_buf),
            &self.system.bus().fingerprint(),
            self.cartridge.as_ref().map(|image| image.file.as_str()),
        );
        self.occupied = self.shelf.occupied();
        match &self.cartridge {
            Some(image) => eprintln!("cartridge: {}", image.file),
            None => eprintln!("cartridge: ejected"),
        }
        eprintln!("save states: slots of {}", self.shelf.configuration());
        self.feedback();
    }

    /// Takes the tape out, of the deck and of the machine at once.
    fn eject_cassette(&mut self) {
        if self.deck_items().eject {
            self.deck.eject();
            self.deck.fit(self.system.bus_mut());
        }
    }

    /// The deck's rules, `transport::items`, for a shortcut to ask before
    /// acting.
    fn deck_items(&self) -> transport::Items {
        let motor = self
            .system
            .bus()
            .cassette()
            .is_some_and(to7_core::Cassette::motor);
        transport::items(self.deck.is_loaded(), motor, self.deck.is_recording())
    }

    /// Puts the recording head down on the tape, or lifts it.
    ///
    /// The head goes down on the tape where it stands, not through
    /// `Deck::fit`, which would rewind it.
    ///
    /// Lifting writes out the burst under the head and takes the machine's
    /// tape back into the deck. See
    /// [`to7_desktop::transport::Deck::take_back`].
    fn set_recording(&mut self, on: bool) {
        self.system.bus_mut().set_cassette_recording(on);
        self.deck.set_recording(on);
        if !on {
            self.deck.take_back(self.system.bus());
        }
    }

    /// Puts the head down if it is up, and lifts it if it is down.
    fn toggle_recording(&mut self) {
        if self.deck_items().record {
            self.set_recording(!self.deck.is_recording());
        }
    }

    /// Lifts the head.
    fn stop_recording(&mut self) {
        if self.deck_items().play && self.deck.is_recording() {
            self.set_recording(false);
        }
    }

    /// Winds the tape back to its start.
    ///
    /// The deck is not told: it holds a tape and no position.
    fn rewind_cassette(&mut self) {
        if self.deck_items().rewind {
            self.system.bus_mut().rewind_cassette();
        }
    }

    /// Puts a fresh blank tape in, in the deck and in the machine at once.
    fn blank_tape(&mut self) {
        if self.deck_items().blank {
            self.deck.blank();
            self.deck.fit(self.system.bus_mut());
        }
    }

    /// Writes what is on the tape out as a `.k7`.
    ///
    /// **A tape with no block on it is refused**, as `transport::image_of`
    /// says.
    ///
    /// The name is the caller's where a dialog can ask for one and the tape's
    /// own where none can; see [`Emulator::choose_save_path`]. Either way it
    /// opens on the name of the program the tape carries.
    fn save_cassette(&mut self) {
        if !self.deck_items().save {
            return;
        }
        // Lifting the head writes the burst under it.
        self.stop_recording();

        let Some(tape) = self
            .system
            .bus()
            .cassette()
            .map(|cassette| cassette.tape().clone())
        else {
            return;
        };
        let Some(image) = transport::image_of(&tape) else {
            self.complain(
                "There is nothing on this cassette to save",
                "No block was found on the tape: record a program with SAVE first.",
            );
            return;
        };
        let suggested = transport::name_of_image(&image).map_or_else(
            || stamped_path(Path::new(""), "k7"),
            |name| files::free_path(Path::new(""), &name, "k7"),
        );
        let Some(path) = self.choose_save_path(&suggested) else {
            return;
        };
        match to7_files::k7::save(&path, &image) {
            Ok(()) => eprintln!("wrote {}", path.display()),
            Err(e) => self.complain("The cassette could not be written", &e.to_string()),
        }
    }

    /// Where to write the cassette, asked for in the host's own dialog.
    ///
    /// `None` when the dialog was cancelled, which changes nothing.
    ///
    /// The dialog is modal, so the clock is re-origined before returning; see
    /// `docs/to7-desktop.md`.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn choose_save_path(&mut self, suggested: &Path) -> Option<PathBuf> {
        let path = rfd::FileDialog::new()
            .add_filter("Thomson cassette", &["k7", "K7"])
            .set_title("Save the cassette")
            .set_file_name(suggested.to_string_lossy())
            .save_file();
        self.start = Instant::now();
        self.frame = 0;
        path
    }

    /// The tape's own name, where there is no dialog to ask in.
    ///
    /// The name is the one the tape suggests and the path is printed, as for
    /// a screenshot. It never answers `None`.
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    #[allow(clippy::unused_self, clippy::unnecessary_wraps)]
    fn choose_save_path(&mut self, suggested: &Path) -> Option<PathBuf> {
        Some(suggested.to_path_buf())
    }

    /// Reads whatever the menu has to say, and does it.
    ///
    /// The clock is re-origined afterwards, because the dialogs are modal; see
    /// `docs/to7-desktop.md`.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[cfg_attr(not(target_os = "windows"), allow(unused_variables))]
    fn serve_the_menu(&mut self, event_loop: &ActiveEventLoop) {
        let Some(action) = self.menu.as_ref().and_then(menu::Bar::poll) else {
            return;
        };
        match action {
            menu::Action::Insert => self.choose_cassette(),
            menu::Action::Blank => self.blank_tape(),
            menu::Action::Eject => self.eject_cassette(),
            menu::Action::Save => self.save_cassette(),
            menu::Action::Play => self.stop_recording(),
            menu::Action::Record => self.toggle_recording(),
            menu::Action::Rewind => self.rewind_cassette(),
            menu::Action::About => self.show_about(),
            menu::Action::Reset => self.reset(),
            menu::Action::InsertCartridge => self.choose_cartridge(),
            menu::Action::EjectCartridge => self.swap_cartridge(None),
            menu::Action::Sound => self.toggle_sound(),
            #[cfg(target_os = "windows")]
            menu::Action::Fullscreen => self.toggle_fullscreen(),
            menu::Action::Screenshot => self.screenshot(),
            #[cfg(target_os = "windows")]
            menu::Action::Quit => {
                event_loop.exit();
                return;
            }
            menu::Action::SaveState(slot) => self.save_state(slot),
            menu::Action::LoadState(slot) => self.load_state(slot),
        }
        self.start = Instant::now();
        self.frame = 0;
        self.feedback();
    }

    /// Nothing to serve where there is no menu.
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    #[allow(clippy::unused_self)]
    const fn serve_the_menu(&mut self, _event_loop: &ActiveEventLoop) {}

    /// Runs one frame's worth of cycles, then draws what came out.
    ///
    /// The cycle budget is the machine's own frame, and the loop overshoots it
    /// by at most one instruction, which is carried into the next frame; see
    /// `pace::run_frame`.
    fn run_frame(&mut self) {
        self.reopen_a_lost_speaker();
        if !self.stopped {
            let system = &mut self.system;
            match pace::run_frame(self.carry, || {
                system.step().map(|step| u32::from(step.cycles))
            }) {
                Ok(carry) => self.carry = carry,
                Err(trap) => {
                    eprintln!("the CPU trapped at ${:04X}: {trap:?}", self.system.cpu().pc);
                    eprintln!("the machine has stopped; the window stays up.");
                    self.stopped = true;
                }
            }
            if let Some(speaker) = &mut self.speaker {
                speaker.play(self.system.bus_mut().drain_sound());
                // Once a second.
                if self.frame.is_multiple_of(50) {
                    speaker.report();
                }
            }
        }
        self.frame += 1;
        self.draw();
        self.feedback();
    }

    /// Says on the window what the cassette is doing.
    ///
    /// The cursor becomes the host's waiting one while the motor turns, and
    /// the title carries how far the tape has got. The motor and the head are
    /// read from the machine. The arithmetic is `transport`'s.
    fn feedback(&mut self) {
        let Some(window) = self.window.as_ref() else {
            return;
        };
        let motor = self
            .system
            .bus()
            .cassette()
            .is_some_and(to7_core::Cassette::motor);
        let progress = self
            .system
            .bus()
            .cassette()
            .filter(|_| motor)
            .map(|cassette| {
                transport::percent(
                    cassette.position_cycles(),
                    cassette.tape().duration_cycles(),
                )
            });

        let title = transport::title(self.deck.label(), progress);
        if title != self.title {
            window.set_title(&title);
            self.title = title;
        }

        if motor != self.waiting {
            // Back to the crosshair: the mouse is the light pen.
            window.set_cursor(if motor {
                winit::window::CursorIcon::Wait
            } else {
                winit::window::CursorIcon::Crosshair
            });
            self.waiting = motor;
        }

        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Some(bar) = self.menu.as_mut() {
            bar.refresh(transport::items(
                self.deck.is_loaded(),
                motor,
                self.deck.is_recording(),
            ));
            bar.refresh_slots(self.occupied);
            bar.refresh_cartridge(self.cartridge.is_some());
            let speaker = self.speaker.as_ref();
            bar.refresh_sound(speaker.is_some_and(|s| !s.muted()), speaker.is_some());
        }
    }

    /// A host key going down or coming up.
    ///
    /// Repeats are dropped.
    fn key(&mut self, host: Host, event: &KeyEvent) {
        if event.repeat {
            return;
        }
        let Some(mapping) = keymap::lookup(host) else {
            return;
        };
        let held = mapping.shift == Modifier::Held;

        if event.state == ElementState::Pressed {
            // The shift the *character* needs, asserted before the key that
            // carries it. See `keymap`.
            self.system.bus_mut().set_key(to7_core::Key::Shift, held);
            self.system.bus_mut().set_key(mapping.key, true);
        } else {
            self.system.bus_mut().set_key(mapping.key, false);
            if held {
                self.system.bus_mut().set_key(to7_core::Key::Shift, false);
            }
        }
    }

    /// Tells the machine where the light pen is pointing.
    ///
    /// The window's placement undoes its own scaling and letterboxing, and the
    /// machine gets a pixel of the picture or nothing.
    ///
    /// The window is asked for its size rather than the cached `surface`,
    /// because a cursor event can arrive before the first draw has recorded
    /// one.
    fn aim_the_pen(&mut self) {
        let at = self.window.as_ref().and_then(|window| {
            let (x, y) = self.cursor?;
            let size = window.inner_size();
            scale::fit(size.width, size.height).frame_pixel(x as i32, y as i32)
        });
        let contact = self.contact;
        self.system.bus_mut().set_light_pen(at, contact);
    }

    /// Lifts the pen off the screen entirely.
    ///
    /// Called when the cursor leaves the window or the window loses the focus.
    fn put_the_pen_down(&mut self) {
        self.cursor = None;
        self.contact = false;
        self.aim_the_pen();
    }

    /// Lets go of everything.
    ///
    /// Called when the window loses the focus or the command modifier goes
    /// down.
    fn release_everything(&mut self) {
        for entry in to7_core::keyboard::KEYS {
            self.system.bus_mut().set_key(entry.key, false);
        }
    }

    /// Builds the machine again, from the same ROMs and the same cartridge.
    ///
    /// A cold start, **including rewinding the tape**; see
    /// `docs/to7-desktop.md`.
    fn reset(&mut self) {
        // Lifting the head writes out the burst under it. The deck's own head
        // stays down, so `fit` arms the new machine again.
        self.system.bus_mut().set_cassette_recording(false);
        self.deck.take_back(self.system.bus());
        self.system = System::new(build(&self.roms, self.cartridge.as_ref(), &self.deck));
        self.stopped = false;
        self.listen();
        self.aim_the_pen();
    }

    /// Does what a key or a menu entry asked for.
    fn run(&mut self, command: Command) {
        match command {
            Command::Reset => self.reset(),
            Command::Mute => self.toggle_sound(),
            Command::Fullscreen => self.toggle_fullscreen(),
            Command::Screenshot => self.screenshot(),
            Command::About => self.show_about(),
            Command::SaveState(slot) => self.save_state(slot),
            Command::LoadState(slot) => self.load_state(slot),
            Command::Record => self.toggle_recording(),
            Command::Rewind => self.rewind_cassette(),
            Command::BlankTape => self.blank_tape(),
            Command::Eject => self.eject_cassette(),
            Command::SaveCassette => self.save_cassette(),
            Command::EjectCartridge => self.swap_cartridge(None),
        }
    }

    /// Turns the sound off, or back on. Nothing to do without a sound card.
    fn toggle_sound(&mut self) {
        if let Some(speaker) = &mut self.speaker {
            speaker.set_muted(!speaker.muted());
        }
    }

    /// Freezes the machine into `slot` of this configuration.
    ///
    /// The tape's name goes along with the snapshot; the tape itself is in the
    /// snapshot. Writing a slot that holds something replaces it, and a failed
    /// write leaves the old one there.
    fn save_state(&mut self, slot: Slot) {
        let path = match self.shelf.path(slot) {
            Ok(path) => path,
            Err(e) => {
                self.complain("No save state was written", &e.to_string());
                return;
            }
        };
        let state = SaveState {
            tape_label: self.deck.label().map(String::from),
            snapshot: self.system.snapshot(),
        };
        match savestate::save(&path, &state) {
            Ok(()) => {
                eprintln!(
                    "saved slot {} of {} to {}",
                    slot.number(),
                    self.shelf.configuration(),
                    path.display()
                );
                self.osd.show(osd::saved(slot), Instant::now());
                self.occupied = self.shelf.occupied();
            }
            Err(e) => self.complain("No save state was written", &e.to_string()),
        }
    }

    /// Puts the machine back as `slot` of this configuration froze it.
    ///
    /// Rebuilt from **this session's** ROMs and cartridge, never from anything
    /// in the file: `System::restore` checks them against the snapshot's
    /// fingerprint and refuses a mismatch. Whatever goes wrong, the running
    /// machine is left exactly as it was.
    ///
    /// The deck takes on the snapshot's tape, and the pen is aimed where the
    /// mouse is now. Keys are left as the snapshot has them.
    fn load_state(&mut self, slot: Slot) {
        let path = match self.shelf.path(slot) {
            Ok(path) => path,
            Err(e) => {
                self.complain("No save state was loaded", &e.to_string());
                return;
            }
        };
        if !path.is_file() {
            eprintln!(
                "slot {} of {} is empty",
                slot.number(),
                self.shelf.configuration()
            );
            self.osd.show(osd::empty(slot), Instant::now());
            self.occupied = self.shelf.occupied();
            return;
        }
        let state = match savestate::load(&path) {
            Ok(state) => state,
            Err(e) => {
                self.complain("That save state cannot be loaded", &e.to_string());
                return;
            }
        };
        let restored = System::restore(
            &self.roms.monitor,
            &self.roms.mc6846,
            self.cartridge.as_ref().map(to7_files::Image::cartridge),
            state.snapshot,
        );
        match restored {
            Ok(system) => {
                self.system = system;
                let tape = self.system.bus().cassette().map(|c| c.tape().clone());
                self.listen();
                self.deck.adopt(tape, state.tape_label);
                self.stopped = false;
                self.aim_the_pen();
                eprintln!(
                    "loaded slot {} of {} from {}",
                    slot.number(),
                    self.shelf.configuration(),
                    path.display()
                );
                self.osd.show(osd::loaded(slot), Instant::now());
                self.feedback();
            }
            Err(e) => self.complain(
                "That save state cannot be loaded",
                &format!("{}: {e}", path.display()),
            ),
        }
    }

    /// Says that something went wrong: on stderr, and in a dialog where there
    /// is one.
    ///
    /// The dialog is modal, so the clock is re-origined afterwards.
    #[cfg_attr(
        not(any(target_os = "macos", target_os = "windows")),
        allow(clippy::unused_self)
    )]
    fn complain(&mut self, title: &str, message: &str) {
        eprintln!("{message}");
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title(title)
                .set_description(message)
                .show();
            self.start = Instant::now();
            self.frame = 0;
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let _ = title;
    }

    /// Writes the frame as a PNG in the screenshot directory, which is made
    /// if it is not there yet.
    ///
    /// The same file the tools produce, from the same encoder. A failure goes
    /// through `complain`.
    fn screenshot(&mut self) {
        const TITLE: &str = "No screenshot was written";
        let Some(dir) = self.screenshot_dir.clone() else {
            self.complain(TITLE, &NoScreenshotDir.to_string());
            return;
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.complain(TITLE, &format!("{}: {e}", dir.display()));
            return;
        }
        let path = stamped_path(&dir, "png");
        let png = to7_files::screenshot::png(&self.system.bus().frame());
        match std::fs::write(&path, png) {
            Ok(()) => {
                eprintln!("wrote {}", path.display());
                self.osd.show(osd::screenshot(), Instant::now());
                if let Some(notifier) = self.notifier {
                    notifier.screenshot(&path);
                }
            }
            Err(e) => self.complain(TITLE, &format!("{}: {e}", path.display())),
        }
    }

    /// Says what this program is.
    ///
    /// In a dialog where there is one, and on stdout where there is not, in
    /// the words of [`to7_desktop::about::TEXT`]. The dialog is modal, so the
    /// clock is re-origined on the way out.
    fn show_about(&mut self) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Info)
            .set_title(to7_desktop::about::heading())
            .set_description(to7_desktop::about::TEXT)
            .show();

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        println!("{}", to7_desktop::about::TEXT);

        self.start = Instant::now();
        self.frame = 0;
    }

    /// Borderless fullscreen, on and off.
    fn toggle_fullscreen(&self) {
        if let Some(window) = self.window.as_ref() {
            let full = window.fullscreen().is_none();
            window.set_fullscreen(full.then_some(Fullscreen::Borderless(None)));
        }
    }

    /// Puts the machine's current frame on the window.
    fn draw(&mut self) {
        let (Some(window), Some(pixels)) = (self.window.as_ref(), self.pixels.as_mut()) else {
            return;
        };
        // Physical pixels, not logical ones.
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            // A minimised window is zero by zero on some platforms.
            return;
        }

        if (size.width, size.height) != self.surface {
            if pixels.resize_surface(size.width, size.height).is_err()
                || pixels.resize_buffer(size.width, size.height).is_err()
            {
                return;
            }
            self.surface = (size.width, size.height);
        }

        scale::present(
            &self.system.bus().frame(),
            size.width,
            size.height,
            pixels.frame_mut(),
        );
        if let Some(text) = self.osd.current(Instant::now()) {
            osd::draw(text, size.width, size.height, pixels.frame_mut());
        }
        if let Err(e) = pixels.render() {
            eprintln!("the frame could not be drawn: {e}");
        }
    }
}

impl ApplicationHandler for Emulator {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        // The requested size is *logical*; the factor the picture is drawn at
        // is computed from the physical surface, in `draw`.
        let size = LogicalSize::new(
            to7_core::WIDTH as u32 * self.scale,
            to7_core::HEIGHT as u32 * self.scale,
        );
        let attributes = Window::default_attributes()
            .with_title(&self.title)
            .with_cursor(winit::window::CursorIcon::Crosshair)
            .with_inner_size(size);
        // The small icon at the left of the title bar: the resource `build.rs`
        // compiles in, ID 1. A build without it gets the generic icon.
        #[cfg(target_os = "windows")]
        let attributes = {
            use winit::platform::windows::IconExtWindows;
            attributes.with_window_icon(winit::window::Icon::from_resource(1, None).ok())
        };

        let window = match event_loop.create_window(attributes) {
            Ok(window) => Arc::new(window),
            Err(e) => {
                eprintln!("no window: {e}");
                event_loop.exit();
                return;
            }
        };

        let physical = window.inner_size();
        let surface = SurfaceTexture::new(physical.width, physical.height, window.clone());
        match Pixels::new(physical.width.max(1), physical.height.max(1), surface) {
            Ok(pixels) => {
                self.surface = (physical.width, physical.height);
                self.pixels = Some(pixels);
            }
            Err(e) => {
                eprintln!("no surface to draw on: {e}");
                event_loop.exit();
                return;
            }
        }
        // Before the bar goes up, so that `View` is built without `Show Tab
        // Bar` and `Show All Tabs`.
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::ActiveEventLoopExtMacOS;
            event_loop.set_allows_automatic_window_tabbing(false);
        }
        // After the window exists: on macOS the bar belongs to `NSApp`.
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Some(bar) = self.menu.as_ref() {
            bar.attach(&window);
        }
        self.window = Some(window);

        // The clock starts when there is something to show.
        self.start = Instant::now();
        self.frame = 0;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            // Drawing here keeps the picture right while the window is being
            // resized, when the platform may deliver nothing else.
            WindowEvent::RedrawRequested | WindowEvent::Resized(_) => self.draw(),
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                if for_the_frontend(self.modifiers) {
                    self.release_everything();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if for_the_frontend(self.modifiers) => {
                // A shortcut, or nothing. The machine hears none of it.
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && let PhysicalKey::Code(code) = event.physical_key
                    && let Some(command) = shortcut(code, self.modifiers)
                {
                    self.run(command);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let Some(host) = host(&event.logical_key) else {
                    return;
                };
                match command(host) {
                    // On the way down only.
                    Some(command) if event.state == ElementState::Pressed && !event.repeat => {
                        self.run(command);
                    }
                    Some(_) => {}
                    None => self.key(host, &event),
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some((position.x, position.y));
                self.aim_the_pen();
            }
            WindowEvent::CursorLeft { .. } => self.put_the_pen_down(),
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => {
                self.contact = state == ElementState::Pressed;
                self.aim_the_pen();
            }
            WindowEvent::Focused(false) => {
                self.release_everything();
                self.put_the_pen_down();
            }
            _ => {}
        }
    }

    /// The pacing, and the only place the loop decides to wait. The arithmetic
    /// is in `pace`; what is here is the split between handing time back to
    /// the host and holding on to it.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Before the pacing, so that a re-origined clock applies to the frame
        // this call goes on to run.
        self.serve_the_menu(event_loop);

        match pace::pace(self.start.elapsed(), self.frame) {
            Pace::Run => self.run_frame(),
            Pace::Behind { resume, dropped } => {
                self.frame = resume;
                self.dropped += dropped;
            }
            Pace::Wait(remaining) => {
                let (sleep, _) = pace::split(remaining);
                if sleep.is_zero() {
                    // Inside the spin margin: spin out the rest.
                    let due = pace::due(self.frame);
                    while self.start.elapsed() < due {
                        std::hint::spin_loop();
                    }
                    self.run_frame();
                } else {
                    // Everything above the margin goes back to the host.
                    event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + sleep));
                    return;
                }
            }
        }
        event_loop.set_control_flow(ControlFlow::Poll);
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if self.dropped > 0 {
            eprintln!(
                "{} of {} frames were dropped to keep up with the clock.",
                self.dropped,
                self.frame + self.dropped
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every key held back from the machine actually does something: a key on
    /// `keymap::RESERVED` missing from `command` would be dead.
    #[test]
    fn every_reserved_key_does_something() {
        for reserved in keymap::RESERVED {
            assert!(
                command(Host::Named(reserved)).is_some(),
                "{reserved:?} is held back from the machine and does nothing"
            );
        }
    }

    /// Every command has a key.
    #[test]
    fn every_command_is_reachable() {
        let bare: Vec<Command> = keymap::RESERVED
            .into_iter()
            .filter_map(|named| command(Host::Named(named)))
            .collect();
        let mut combos: Vec<Command> = Vec::new();
        for code in [
            KeyCode::KeyU,
            KeyCode::KeyF,
            KeyCode::KeyS,
            KeyCode::KeyA,
            KeyCode::KeyR,
            KeyCode::KeyB,
            KeyCode::KeyN,
            KeyCode::KeyE,
            KeyCode::KeyK,
            KeyCode::KeyC,
        ]
        .into_iter()
        .chain(DIGITS)
        {
            for modifiers in [COMMAND_MODIFIER, COMMAND_MODIFIER | SAVE_MODIFIER] {
                combos.extend(shortcut(code, modifiers));
            }
        }

        let mut wanted = vec![
            Command::Reset,
            Command::Mute,
            Command::Fullscreen,
            Command::Screenshot,
            Command::About,
            // The deck.
            Command::Record,
            Command::Rewind,
            Command::BlankTape,
            Command::Eject,
            Command::SaveCassette,
            Command::EjectCartridge,
        ];
        wanted.extend(
            Slot::all().flat_map(|slot| [Command::SaveState(slot), Command::LoadState(slot)]),
        );
        for wanted in wanted {
            assert!(
                bare.contains(&wanted) || combos.contains(&wanted),
                "{wanted:?} cannot be reached from any key"
            );
        }
    }

    /// The digit row, in order.
    const DIGITS: [KeyCode; 9] = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];

    /// Each digit is its own slot: it loads it, and saves to it with the save
    /// modifier added.
    #[test]
    fn a_digit_loads_its_own_slot_and_saves_to_it_with_the_save_modifier() {
        for (code, number) in DIGITS.into_iter().zip(1..) {
            let slot = Slot::new(number).expect("a slot");
            assert_eq!(
                shortcut(code, COMMAND_MODIFIER),
                Some(Command::LoadState(slot))
            );
            assert_eq!(
                shortcut(code, COMMAND_MODIFIER | SAVE_MODIFIER),
                Some(Command::SaveState(slot))
            );
        }
        assert_eq!(
            shortcut(KeyCode::Digit0, COMMAND_MODIFIER),
            None,
            "no slot 0"
        );
    }

    /// Shift changes nothing about a slot key.
    #[test]
    fn no_slot_shortcut_depends_on_shift() {
        assert!(!SAVE_MODIFIER.contains(ModifiersState::SHIFT));
        for code in DIGITS {
            for modifiers in [COMMAND_MODIFIER, COMMAND_MODIFIER | SAVE_MODIFIER] {
                assert_eq!(
                    shortcut(code, modifiers | ModifiersState::SHIFT),
                    shortcut(code, modifiers),
                    "{code:?}"
                );
            }
        }
    }

    /// The command modifier takes the whole key for the frontend, whatever is
    /// held with it, while the save modifier alone takes nothing away from the
    /// machine.
    #[test]
    fn a_slot_shortcut_never_reaches_the_machine_as_a_digit() {
        for modifiers in [
            COMMAND_MODIFIER,
            COMMAND_MODIFIER | SAVE_MODIFIER,
            COMMAND_MODIFIER | ModifiersState::SHIFT,
        ] {
            assert!(for_the_frontend(modifiers), "{modifiers:?}");
        }
        assert!(!for_the_frontend(SAVE_MODIFIER));
        assert!(!for_the_frontend(ModifiersState::empty()));
        // The digits really are machine keys.
        assert!(keymap::lookup(Host::Char('1')).is_some());
    }

    /// And nothing else is a command: a key that both typed a character and
    /// ran a command would do both.
    #[test]
    fn no_machine_key_is_also_a_command() {
        for mapping in keymap::MAPPINGS {
            assert_eq!(
                command(mapping.host),
                None,
                "{:?} is both a machine key and a command",
                mapping.host
            );
        }
    }
}
