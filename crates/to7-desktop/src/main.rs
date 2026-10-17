//! The window and the event pump, and nothing else.
//!
//! Everything with an opinion in it — the scaling, the pacing, the key
//! mapping — is in the library beside this file, where it is tested without a
//! display. What is left here is the part that cannot be: create a window,
//! hand it a buffer, and turn the event loop's callbacks into calls on the
//! machine.
//!
//! Read `README.md` in this directory for how to run it.

// A release build for Windows is a GUI program. Without this it is a console
// one, and every double-click opens a terminal window beside the emulator.
// Debug builds keep the console, so `cargo run` still shows the diagnostics
// where they are read.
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
// words. That is what makes the box legal on Linux, where there is neither a
// menu nor a dialog to open one: whatever the menu offers has to be reachable
// from the command line and the keyboard on every platform, and this is the
// command line's half of it. The box and this print the same paragraph
// because `about` holds one — see that module, including why what goes here
// is `BODY` and what goes in the dialog is `TEXT`.
//
// `name` is given because `clap` would otherwise use `CARGO_PKG_NAME`, which
// is the *package* — `to7-desktop` — and the thing somebody typed is called
// `rusto770`. It fixes the usage line as well as the version's first word.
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

/// How big the window starts.
///
/// 4x is 1280 x 800: big enough to read on a normal display without filling
/// it, and small enough to leave room for the window it sits in. 3x is
/// noticeably cramped; 5x is most of a laptop screen.
const DEFAULT_SCALE: u32 = 4;

/// Attaches the standard streams to the console the program was started from.
///
/// A GUI-subsystem executable has none, so `--version`, `--help` and the
/// diagnostics would vanish when it is run from a terminal. With no parent
/// console, as after a double-click, the call fails and nothing is attached,
/// which is what is wanted.
///
/// This is the second `unsafe` call in the workspace, after the menu's
/// `init_for_hwnd`, and `CLAUDE.md` asks for such a call to be discussed. Its
/// argument is a process id (`ATTACH_PARENT_PROCESS`), not a pointer or a
/// handle, so the call cannot touch memory it does not own.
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
    // `Poll` rather than `Wait`: the machine has somewhere to be every 19.968
    // ms whether or not anything happened, so the loop asks to be called back
    // and `about_to_wait` decides how long to give the host in between.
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

/// What is on a tape, and what is wrong with it.
///
/// One function because there are now two ways a tape arrives — the
/// `--cassette` flag and the menu — and a defect worth saying at start-up is
/// worth saying at an insertion too.
///
/// The names go on stdout because they are information: a tape has no
/// directory, so the names on it are the only way to know what to ask for —
/// `LOAD` takes the next program and `LOAD"NAME"` hunts for one. The defects
/// go on stderr with everything else in this file that is a complaint. Neither
/// stops anything: a dump's defects are tolerated, and said. See
/// `to7_files::k7`.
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
    // Not a defect: a commercial tape is a loader in blocks and then the game
    // in a format of its own. Said because it explains why the names above
    // are not the whole tape.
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

/// A machine with the ROMs and whatever is in the slot and the reader.
///
/// One function because the reset key needs to do exactly what the start-up
/// did; two copies of this is how a reset comes to differ from a cold start.
///
/// The tape comes through `Deck::fit` rather than being inserted here, because
/// a tape can also arrive while the machine is already running and the two
/// paths must not be able to disagree. See [`to7_desktop::transport::Deck`].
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
    /// On `Escape`, because that is where the TO7/70's own RESET button is:
    /// large, and at the top left. See [`keymap::RESERVED`].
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
/// Only the reset is here, because only the reset costs the machine a key.
/// Takes a [`Host`] rather than a `winit` key so that it and
/// [`keymap::RESERVED`] can be checked against each other — see
/// `every_reserved_key_does_something`. A key reserved from the machine and
/// then not given a command would simply do nothing, which is the sort of
/// mistake that survives a long time.
const fn command(host: Host) -> Option<Command> {
    match host {
        Host::Named(Named::Escape) => Some(Command::Reset),
        _ => None,
    }
}

/// The modifier that turns a key into one of the frontend's own.
///
/// The command key on a Mac, the Windows key elsewhere. The TO7/70 has no
/// counterpart to it — its modifiers are shift and `CONTROL` — so nothing is
/// taken away from the machine by claiming it, which is why only the reset
/// needs a key of its own.
///
/// It replaces the function keys, which were the obvious choice and were
/// wrong: macOS binds F11 to Show Desktop and F12 to Notification Centre
/// before an application ever sees them, and F1 to F4 to brightness and
/// Mission Control. A shortcut the window system eats is a shortcut that does
/// not exist.
const COMMAND_MODIFIER: ModifiersState = ModifiersState::SUPER;

/// Whether a key pressed with `modifiers` down is the frontend's rather than
/// the machine's.
///
/// All of it, whatever else is held: this is what stops `Cmd`+`1` loading a
/// slot *and* typing a `1`, since the digits the slots are on are the
/// machine's digits too.
const fn for_the_frontend(modifiers: ModifiersState) -> bool {
    modifiers.contains(COMMAND_MODIFIER)
}

/// The modifier that, added to [`COMMAND_MODIFIER`], makes a digit save its
/// slot instead of loading it.
///
/// `Option` on a Mac, `Alt` elsewhere — **not shift**, which is what saving
/// was first going to be on. macOS takes `Cmd`+`Shift`+`3`, `4` and `5` for
/// its screenshots before an application ever sees them, so three slots out of
/// nine could not have been saved from the keyboard: the same wall the
/// function keys ran into.
const SAVE_MODIFIER: ModifiersState = ModifiersState::ALT;

/// What a key held with [`COMMAND_MODIFIER`] does, given everything else that
/// is held.
///
/// Matched on where the key **is** rather than on what it produces. A
/// character is a meaning and belongs to the layout; a shortcut is a place on
/// the keyboard, and holding a modifier changes what a key produces on most
/// layouts anyway — on a French Mac the letter under `S` stops being `s` the
/// moment a modifier is down, and the digit row gives `&é"'` without shift.
const fn shortcut(code: KeyCode, modifiers: ModifiersState) -> Option<Command> {
    match code {
        // `U` for mUte: `S` is the screenshot, and `M` is where macOS
        // minimises a window before an application ever sees it.
        KeyCode::KeyU => Some(Command::Mute),
        KeyCode::KeyF => Some(Command::Fullscreen),
        KeyCode::KeyS => Some(Command::Screenshot),
        // Where a Mac keeps Select All, which this window has nothing to do
        // with: there is no text in it and nothing to select. The About box is
        // on a key at all — rather than in the menu alone — because Linux has
        // no menu, and a frontend where a feature exists on two platforms out
        // of three is a frontend with two behaviours to remember.
        KeyCode::KeyA => Some(Command::About),
        // The deck, on its initials: Record, Blank, Eject, and `K` for the
        // `.k7` it writes. Rewind is on `B` because it goes *back* — `W` is where
        // macOS closes a window, and a shortcut the window system eats is a
        // shortcut that does not exist. The same wall the function keys ran
        // into; `H`, `M` and `Q` are behind it too.
        KeyCode::KeyR => Some(Command::Record),
        KeyCode::KeyB => Some(Command::Rewind),
        KeyCode::KeyN => Some(Command::BlankTape),
        KeyCode::KeyE => Some(Command::Eject),
        KeyCode::KeyK => Some(Command::SaveCassette),
        // `C` for cartridge, beside the deck's `E` for eject. Only the way
        // *out* is on a key: putting one in needs a file dialog, which Linux
        // has none of, and `--cartridge` is its way in there — the deck's
        // `Insert` is in the same position.
        KeyCode::KeyC => Some(Command::EjectCartridge),
        _ => match slot_of(code) {
            Some(slot) if modifiers.contains(SAVE_MODIFIER) => Some(Command::SaveState(slot)),
            Some(slot) => Some(Command::LoadState(slot)),
            None => None,
        },
    }
}

/// The slot a key of the digit row names, if it is one. The keypad is not
/// included: plenty of keyboards have none, and a shortcut that exists on some
/// of them is a shortcut to remember twice.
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
/// The library does not depend on `winit` — the mapping is testable without a
/// window system, and this is the seam that keeps it that way. It is a
/// translation and nothing more: every decision about what a key *means* is in
/// `keymap`.
fn host(key: &Key) -> Option<Host> {
    match key {
        // A `Character` can be more than one `char` — a dead key resolving to
        // a combining sequence, for instance. The Thomson has no such key, so
        // anything longer than one is not one of ours.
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
/// It lives in the binary rather than in the library for the reason the crate
/// docs give: a native menu is not unit-testable, and the part of it that
/// *is* — which entries are usable, and when — is
/// [`to7_desktop::transport::items`], which this module only obeys.
///
/// # Not on Linux
///
/// `muda` attaches a menu to a GTK window and a `winit` window is not one, so
/// the dependency is gated to macOS and Windows in `Cargo.toml`, and so is
/// this module. Everything the menu offers stays reachable elsewhere on every
/// platform: `--cassette` puts a tape in at start-up, and no keyboard shortcut
/// changed.
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod menu {
    use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
    use to7_desktop::states::{self, SLOTS};
    use to7_desktop::transport::Items;
    use to7_files::savestate::Slot;

    /// What a click on the menu asked for.
    ///
    /// Every entry does something now: `Play` and `Record` are the two states
    /// of one head, so clicking either says where it should be.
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
        /// has an entry for it; a Mac's `View` menu gets `Enter Full Screen`
        /// from `AppKit` itself, which does the same thing.
        #[cfg(target_os = "windows")]
        Fullscreen,
        /// Write the picture out as a PNG, as `Cmd`+`S` does.
        Screenshot,
        /// Leave, as closing the window does. Only Windows has an entry for
        /// it; the Mac's `Quit` is the host's own.
        #[cfg(target_os = "windows")]
        Quit,
        /// Freeze the machine into a slot.
        SaveState(Slot),
        /// Put the machine back as a slot froze it.
        LoadState(Slot),
    }

    /// The menu bar, and the items whose state has to be kept up.
    pub struct Bar {
        /// The bar itself. Kept because dropping it drops the menu off the
        /// window, and because `attach` needs it: on macOS it is what the
        /// application bar *is*.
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
        /// `View` → `Fullscreen`, as `Cmd`+`F` does. Windows only, for the
        /// reason given on [`Action::Fullscreen`].
        #[cfg(target_os = "windows")]
        fullscreen: MenuItem,
        /// `View` → `Take Screenshot`, as `Cmd`+`S` does.
        screenshot: MenuItem,
        /// `Machine` → `Sound`: ticked while the sound plays, greyed when
        /// there is no sound card to play it on.
        sound: CheckMenuItem,
        /// `File` → `Exit`, which only Windows has: a Mac's application menu
        /// carries a predefined Quit of its own.
        #[cfg(target_os = "windows")]
        quit: MenuItem,
        /// `Machine` → `Save State` → one entry per slot, always usable.
        save: [MenuItem; SLOTS],
        /// `Machine` → `Load State` → one entry per slot, usable when the slot
        /// holds something.
        load: [MenuItem; SLOTS],
        /// What was last pushed to the items, so that fifty frames a second do
        /// not become fifty rounds of `set_enabled` a second.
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
        /// By hand: nothing in `muda` derives it and the workspace warns on a
        /// missing one.
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Bar")
                .field("shown", &self.shown)
                .finish_non_exhaustive()
        }
    }

    impl Bar {
        /// Builds the bar. `None` if the platform refused any part of it, which
        /// is not fatal: the window and every keyboard shortcut work without a
        /// menu.
        ///
        /// Long because it is a list: every item is built, then every submenu
        /// is filled, in the order the bar shows them. Cutting it into helpers
        /// would only scatter that order.
        #[allow(clippy::too_many_lines)]
        pub fn new() -> Option<Self> {
            // Ours rather than `PredefinedMenuItem::about`, which would open
            // the host's own panel and would be reachable from nowhere but
            // this menu. The keyboard has to reach the same box on every
            // platform — Linux has no menu at all — so the box is the
            // frontend's and this entry only asks for it. See
            // `Emulator::show_about`.
            let about = MenuItem::new(format!("About {}", to7_desktop::about::NAME), true, None);
            let reset = MenuItem::new("Reset Machine", true, None);
            // An ellipsis, because this one does ask for a file. Both of them
            // start the machine again: a cartridge is not something a real
            // TO7/70 is meant to have changed under a running program, and a
            // frontend is not where that gets modelled.
            let insert_cartridge = MenuItem::new("Insert Cartridge…", true, None);
            // Greyed until `refresh_cartridge` says there is one.
            let eject_cartridge = MenuItem::new("Eject Cartridge", false, None);
            #[cfg(target_os = "windows")]
            let fullscreen = MenuItem::new("Fullscreen", true, None);
            // No ellipsis, as for `Save Cassette`: it writes a named file
            // without asking. See `Emulator::screenshot`.
            let screenshot = MenuItem::new("Take Screenshot", true, None);
            // Ticked and usable to begin with; `refresh_sound` puts the truth
            // over both from the first frame on.
            let sound = CheckMenuItem::new("Sound", true, true, None);
            let insert = MenuItem::new("Insert Cassette…", true, None);
            let blank = MenuItem::new("New Blank Tape", true, None);
            let eject = MenuItem::new("Eject Cassette", false, None);
            // No ellipsis: an ellipsis promises a dialog, and this writes a
            // named file beside the program the way `Screenshot` does. See
            // `Emulator::save_cassette`.
            let save_cassette = MenuItem::new("Save Cassette", false, None);
            // The two states of one head. `Play` starts ticked because an
            // unarmed deck plays; `refresh` keeps exactly one of the two
            // ticked from then on.
            let play = CheckMenuItem::new("Play", false, true, None);
            let record = CheckMenuItem::new("Record", false, false, None);
            let rewind = MenuItem::new("Rewind", false, None);

            // No accelerators anywhere in here. The frontend's shortcuts are
            // `command` and `shortcut` in the parent module and they are not
            // being touched; a second place where keys are bound is a second
            // place to check before adding one.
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

            // Named by number and nothing else. What is *in* a slot is not
            // known without reading nine files, and the configuration it
            // belongs to is the running one: the slots of any other are not
            // offered at all.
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

            // Reached here as well as from the keyboard (`Cmd`+`F` and
            // `Cmd`+`S`, see `shortcut`). No tick on `Fullscreen`: the window
            // system is what knows whether it is. A Mac has no entry of its
            // own for it, because AppKit adds `Enter Full Screen` to any menu
            // called `View` — after whatever is appended here, which is why
            // the separator comes before `Fullscreen` and not after it: on a
            // Mac it sets the system's entry apart in the same place.
            let view = Submenu::new("View", true);
            view.append(&screenshot).ok()?;
            view.append(&PredefinedMenuItem::separator()).ok()?;
            #[cfg(target_os = "windows")]
            view.append(&fullscreen).ok()?;

            let root = Menu::new();
            // On macOS the **first** submenu is the application menu, whatever
            // it is called — so without one here, `Cassette` would become it
            // and its entries would sit under the application's own name. It
            // also carries the Quit that a Mac application is expected to
            // have.
            #[cfg(target_os = "macos")]
            {
                let app = Submenu::new(to7_desktop::about::NAME, true);
                app.append_items(&[
                    // First in the application menu, which is where a Mac
                    // keeps it.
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
            // Windows has no application menu, so the About goes where a
            // Windows program keeps it: last, under `Help`.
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
        /// be done once `NSApp` exists — which is why this is called from
        /// `resumed` and not from [`Bar::new`].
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
                    // The only `unsafe` in the workspace: see this crate's
                    // `Cargo.toml`.
                    #[allow(unsafe_code)]
                    let _ = unsafe { self.root.init_for_hwnd(isize::from(win32.hwnd)) };
                }
            }
        }

        /// Makes the items agree with `items`.
        ///
        /// The rule itself is `transport::items`, which is tested; this is the
        /// half that pushes it into the window system.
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
            // Exactly one of the two is ticked, and it is the deck that says
            // which: a click on either has already toggled its own box, and
            // this is what puts the truth back over that guess.
            self.play.set_checked(!items.recording);
            self.record.set_checked(items.recording);
            self.shown = Some(items);
        }

        /// Greys every `Load State` entry whose slot is empty.
        ///
        /// The rule is `states::Shelf::occupied`, which is tested; this pushes
        /// it into the window system.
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
        ///
        /// The tick is put back from the speaker every time, as `refresh`
        /// does for `Record`: a click toggles the box by itself before the
        /// emulator has done anything, and `Cmd`+`U` changes the sound without
        /// going through the menu at all.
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

        /// What was clicked since the last look, if anything.
        ///
        /// `muda` delivers on a channel of its own rather than through
        /// `winit`'s, so the loop has to read both. This read is **not
        /// blocking**: one `try_recv` per frame, which bounds the delay
        /// between a click and its effect at one frame — 20 ms — and costs the
        /// pacing nothing, because the loop is already being called back every
        /// frame and this happens before any of the arithmetic in `pace`.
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

/// A free name in `dir` for a file with nothing of its own to be called
/// after: the second the machine is in, so that two of them are two files.
fn stamped_path(dir: &Path, extension: &str) -> PathBuf {
    let since_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    files::free_path(dir, &files::stamped_stem(since_epoch), extension)
}

/// The machine, the window it is shown in, and where the loop has got to.
struct Emulator {
    system: System<Machine>,
    /// Kept so the reset key can build the machine again. Nothing else reads
    /// them once it has started.
    roms: to7_files::Roms,
    cartridge: Option<to7_files::Image>,
    /// The tape, kept for the same reason and rewound by the same key: a
    /// reset here is a cold start, and a cold start has the cassette at its
    /// first bit. A real RESET button would leave the tape where it was, and
    /// this frontend does not pretend to be one — see [`Emulator::reset`].
    ///
    /// Unlike the ROMs and the cartridge it is also written to while the
    /// machine runs, when a tape is swapped. Everything about keeping it and
    /// the machine in step is [`Deck`]'s.
    deck: Deck,
    /// Where this configuration's save state slots are kept, and what they
    /// are called.
    shelf: Shelf,
    /// Which of those slots hold something.
    ///
    /// Looked up at start-up and after every save rather than every frame:
    /// nine file-system calls fifty times a second buy nothing a greyed menu
    /// entry needs, and loading a slot emptied behind the program's back says
    /// so anyway.
    occupied: [bool; states::SLOTS],
    /// Set once the event loop has come up. `winit` will not create a window
    /// before that, and on some platforms may tear one down and ask again.
    window: Option<Arc<Window>>,
    /// Where the picture goes. Its buffer is the window's own size, in
    /// physical pixels: `scale.rs` does the scaling, and `pixels` carries the
    /// result to the GPU. See this crate's `Cargo.toml` for why it is not the
    /// other way round.
    pixels: Option<Pixels<'static>>,
    /// The starting scale factor, for the window's initial size only. After
    /// that the window's own size decides, through `scale::fit`.
    scale: u32,
    /// When frame 0 was due. Every deadline is measured from here — see
    /// `pace`.
    start: Instant,
    /// What the host's modifier keys are doing. Only [`COMMAND_MODIFIER`] is
    /// read; shift reaches the machine through the key table, not through
    /// this.
    modifiers: ModifiersState,
    /// The surface size the buffer was last sized for. Resizing it is not
    /// free, and a window that has not changed size does not need it.
    surface: (u32, u32),
    /// The frame the loop is about to run.
    frame: u64,
    /// How many cycles the last frame's final instruction ran past its end,
    /// which the next frame counts as already spent. See `pace::run_frame`.
    carry: u32,
    /// How many frames have been given up to a host that fell behind. Counted
    /// rather than ignored: a frontend that silently drops frames is one
    /// nobody can tell is running slowly.
    dropped: u64,
    /// Set once the CPU has trapped. The machine stops; the window stays up
    /// showing the last frame, so whatever is on the screen can still be read.
    stopped: bool,
    /// Where the cursor is, in physical pixels of the surface, or `None` once
    /// it has left the window.
    ///
    /// The mouse **is** the light pen: where it is over the picture is where
    /// the pen points. Kept here because the two halves of that arrive in
    /// separate events — a move and a button — and the machine wants both at
    /// once.
    cursor: Option<(f64, f64)>,
    /// Whether the left button is down, which is the pen in contact.
    contact: bool,
    /// The title the window is currently wearing.
    ///
    /// Cached because the title is recomputed every frame and only changes
    /// when the percentage does: `set_title` is a call into the window system
    /// fifty times a second otherwise, and on some platforms a title reset to
    /// the same string still makes the bar flicker.
    title: String,
    /// Whether the cursor is currently the waiting one. Cached for the same
    /// reason as [`Emulator::title`].
    waiting: bool,
    /// The native menu bar, where there is one. `None` on Linux, and also on
    /// the other two if the platform refused to build it — a missing menu
    /// costs nothing that the keyboard and `--cassette` do not still provide.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    menu: Option<menu::Bar>,
    /// The sound card, if there is one to play on. `None` when it could not be
    /// opened: the machine runs silent rather than not at all.
    speaker: Option<speaker::Speaker>,
    /// The confirmation on screen, if one is still up. See `osd`.
    osd: Osd,
    /// Where screenshots go, or `None` when there is nowhere. See `files`.
    screenshot_dir: Option<PathBuf>,
    /// The host's notifications, where it has any. See `notify`.
    notifier: Option<notify::Notifier>,
}

impl std::fmt::Debug for Emulator {
    /// By hand because neither `Pixels` nor `Window` derives it, and the
    /// workspace warns on a missing one.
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
        // Said once, at start-up, so that which configuration the slots
        // belong to is on the terminal before any of them is used.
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
    /// WASAPI kills a stream when the default device changes; see `speaker`.
    /// The old speaker goes first, so that its device is released before the
    /// new one is opened. The new device may run at another rate, so the
    /// machine is asked again, through `listen`, and the sound stays off if it
    /// was off. If no device will open, the reason is said and the machine
    /// runs silent, as it would have from the start.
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

    /// Asks the machine for samples at the sound card's rate, if there is a card.
    ///
    /// Every machine starts silent, and this frontend builds a new one at three
    /// places — start-up, a reset, a loaded save state — so all three come
    /// through here.
    fn listen(&mut self) {
        if let Some(speaker) = &self.speaker {
            self.system.bus_mut().enable_sound(speaker.rate());
        }
    }

    /// Puts a tape in, from a file chosen in the host's own dialog.
    ///
    /// The same two steps `main` takes for `--cassette`, and the same
    /// `report`: a defect worth a line at start-up is worth one here. What it
    /// adds is that a file the parser refuses gets said **in a dialog** — a
    /// click that does nothing visible, with the reason on a terminal that may
    /// not be on screen, is a click that looks like a bug in the emulator.
    ///
    /// Cancelling changes nothing. `rfd` says so by returning `None`, which is
    /// the whole of the distinction between "chose nothing" and "chose a file".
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
    /// The same loader `--cartridge` uses, so the same refusals — an image
    /// that is not a legal cartridge size is turned away, and the file's name
    /// is not looked at — and, as for a tape, they are said in a dialog.
    /// Cancelling changes nothing.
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
    /// A reset, not a hot swap: the slot is decoded as part of the memory map
    /// and nothing here knows what a cartridge pulled under a running
    /// program does. The tape goes through the same `take_back` and `fit` as
    /// for any reset, so it is rewound and a recording in progress is not
    /// lost.
    ///
    /// **The save state slots change with it.** They belong to a
    /// configuration, which names the cartridge, so the shelf is rebuilt: the
    /// slots on offer are those of the new pair and none of the old one's.
    /// Nothing of the old pair is lost; its files are where they were.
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
    ///
    /// On a key as well as in the menu, because Linux has no menu: putting a
    /// tape in can wait for the command line, but a tape that can never come
    /// out is a reader that is full until the program is quit.
    fn eject_cassette(&mut self) {
        if self.deck_items().eject {
            self.deck.eject();
            self.deck.fit(self.system.bus_mut());
        }
    }

    /// The deck's rules, asked rather than assumed.
    ///
    /// The menu greys what must not be touched; a shortcut has nothing to
    /// grey, so it asks the same question before acting. One rule,
    /// `transport::items`, and not a second copy of it here — a `Cmd`+`R`
    /// mid-`SAVE` would cut the file short exactly as the menu entry would.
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
    /// Not through `Deck::fit`, which re-inserts the tape and would rewind it
    /// on the way: the head goes down on the tape where it stands.
    ///
    /// Lifting writes out the burst under the head, and that is the moment the
    /// machine's tape stops being the deck's — hence the `take_back`, without
    /// which a reset would put the host's older copy in. See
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

    /// Lifts the head: a deck that plays is a deck that is not recording.
    fn stop_recording(&mut self) {
        if self.deck_items().play && self.deck.is_recording() {
            self.set_recording(false);
        }
    }

    /// Winds the tape back to its start.
    ///
    /// The only way to hear again what a `SAVE` has just written, since the
    /// head ends up past it. The deck is not told: it holds a tape and no
    /// position, and where the head is has always been the machine's.
    fn rewind_cassette(&mut self) {
        if self.deck_items().rewind {
            self.system.bus_mut().rewind_cassette();
        }
    }

    /// Puts a fresh blank tape in, in the deck and in the machine at once.
    ///
    /// What a `SAVE` needs when there is nothing to load first, and the one
    /// tape a file dialog cannot offer.
    fn blank_tape(&mut self) {
        if self.deck_items().blank {
            self.deck.blank();
            self.deck.fit(self.system.bus_mut());
        }
    }

    /// Writes what is on the tape out as a `.k7`.
    ///
    /// **A tape with no block on it is refused.** `transport::image_of` says
    /// so, and writing a file BASIC could never load would be worse than
    /// saying nothing.
    ///
    /// The name is the caller's where a dialog can ask for one and the tape's
    /// own where none can — see [`Emulator::choose_save_path`]. Either way it
    /// opens on the name of the program the tape carries, because a tape is
    /// not a screenshot: what is on it is the point, and `to7-1788629107.k7`
    /// tells nobody what it holds.
    fn save_cassette(&mut self) {
        if !self.deck_items().save {
            return;
        }
        // Stop before taking the tape out. Lifting the head is what writes the
        // burst under it, and without that the last byte of the file can be
        // short of the stop bit that frames it. The tick on `Record` goes out
        // with it, so nothing here happens behind anybody's back.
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
    /// `None` when the dialog was cancelled, which changes nothing — the same
    /// distinction `Emulator::choose_cassette` draws between choosing nothing
    /// and choosing a file.
    ///
    /// The clock is re-originned before returning, and that is not tidiness:
    /// the dialog is modal and holds the event loop for as long as somebody
    /// takes to pick a name. See `Emulator::serve_the_menu`, which does the
    /// same for the entries it serves — this one needs its own because
    /// `Cmd`+`K` reaches it without going through the menu at all.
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
    /// Linux has neither a menu nor `rfd` here — the same gate, for the same
    /// reason, as the menu itself. So the name is the one the tape suggests
    /// and the path is printed, which is what a screenshot does too.
    ///
    /// It takes `self` and does not use it, and it can never answer `None`,
    /// because the other half of the platform split does both: two shapes for
    /// one call site would be worse than an argument that goes unread and a
    /// refusal that cannot happen on one platform.
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    #[allow(clippy::unused_self, clippy::unnecessary_wraps)]
    fn choose_save_path(&mut self, suggested: &Path) -> Option<PathBuf> {
        Some(suggested.to_path_buf())
    }

    /// Reads whatever the menu has to say, and does it.
    ///
    /// The clock is re-origined afterwards, and that is not tidiness. Both
    /// dialogs are modal and hold the event loop for as long as somebody takes
    /// to find a file — seconds, or minutes. `pace` would then see every
    /// deadline in that gap as missed, drop them all, and report a few
    /// thousand abandoned frames at exit as though the emulator could not keep
    /// up. It kept up perfectly; nobody was asking it to run. Starting the
    /// count again is what `resumed` already does for the time the window
    /// system takes to come up, for the same reason.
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
        // The machine has a different tape in it, or none: say so at once
        // rather than at the next frame.
        self.feedback();
    }

    /// Nothing to serve where there is no menu. See the `menu` module, which
    /// is compiled on macOS and Windows only, so a link to it would dangle here.
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    #[allow(clippy::unused_self)]
    const fn serve_the_menu(&mut self, _event_loop: &ActiveEventLoop) {}

    /// Runs one frame's worth of cycles, then draws what came out.
    ///
    /// The cycle budget is the machine's own frame, and the loop overshoots it
    /// by at most one instruction: a step cannot be interrupted part-way, and
    /// truncating one would be a lie about what the CPU did. **The overshoot
    /// is carried into the next frame.** It used not to be — an instruction's
    /// slack is far below anything the picture can show — but the overshoots
    /// add up, and the sound card counts samples: see `pace::run_frame`.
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
                // Once a second, for `RUSTO770_SOUND_STATS`.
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
    /// Two signals, both additive and neither load-bearing: the cursor becomes
    /// the host's waiting one while the motor turns, and the title carries how
    /// far the tape has got. A `LOAD` at 900 baud takes real seconds and until
    /// now said so only in a console line printed before the window existed.
    ///
    /// Read from the machine rather than tracked here: the motor is the system
    /// PIA's `CA2` and the head is the cassette's own, and a frontend keeping
    /// its own copy of either would be a frontend that could disagree with the
    /// machine about them.
    ///
    /// Once a frame, which is fifty times a second — hence the two caches. The
    /// arithmetic is `transport`'s and tested there; what is here is the pair
    /// of window-system calls it feeds.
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
            // Back to the crosshair rather than to the arrow: the mouse **is**
            // the light pen here, and the window was created with a crosshair
            // for that reason. "The default" for this window is not the
            // platform's default.
            window.set_cursor(if motor {
                winit::window::CursorIcon::Wait
            } else {
                winit::window::CursorIcon::Crosshair
            });
            self.waiting = motor;
        }

        // The same two facts the cursor and the title are built from decide
        // which menu entries make sense. The rule is `transport::items` and is
        // tested there; `Bar::refresh` only obeys it.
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
    /// Repeats are dropped: the host sends them because a text field wants
    /// them, and a key that is already down cannot be pressed again in a
    /// matrix. Passing them on would release the key between repeats and give
    /// the monitor's scan a key that flickers.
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
            // carries it. The host's own shift never reaches the machine
            // except through its own entry: on an AZERTY keyboard `1` is made
            // with shift and the Thomson's `1` is not, so passing the host's
            // shift through would type something else. See `keymap`.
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
    /// Everything this frontend has to say about the pen is here, and it is
    /// two lines of arithmetic it does not do itself: the window's placement
    /// undoes its own scaling and letterboxing, and the machine gets a pixel
    /// of the picture or nothing. What a pen *does* — when it pulses, what the
    /// counter reads, which interrupt it raises — is `to7-core`'s, and none of
    /// it is reachable from here.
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
    /// The cursor leaving the window, or the window losing the focus: in both
    /// cases the host stops saying where the mouse is, and a pen left pointing
    /// at the last place it was seen would keep pulsing there.
    fn put_the_pen_down(&mut self) {
        self.cursor = None;
        self.contact = false;
        self.aim_the_pen();
    }

    /// Lets go of everything.
    ///
    /// The host stops sending key events when the window loses the focus, so a
    /// key held across a window switch would otherwise still be down when it
    /// comes back — and the monitor would be scanning a key nobody is
    /// pressing.
    fn release_everything(&mut self) {
        for entry in to7_core::keyboard::KEYS {
            self.system.bus_mut().set_key(entry.key, false);
        }
    }

    /// Builds the machine again, from the same ROMs and the same cartridge.
    ///
    /// A cold start rather than the TO7/70's own RESET button: what that
    /// button does to RAM has not been measured, and a frontend is not where
    /// that question gets answered. What this does is exactly what starting
    /// the program does, which is a thing with no doubt in it — **including
    /// rewinding the tape**, which a real reset would not do. Same reason:
    /// this is the program starting over, not a button being modelled.
    fn reset(&mut self) {
        // Lifting the head is what writes out the burst under it, and taking
        // the tape back without that would lose a bit or two of a recording in
        // progress. The deck's own head stays down, so `fit` arms the new
        // machine again: REC is a button on the deck, and a reset of the
        // computer does not pop it.
        self.system.bus_mut().set_cassette_recording(false);
        self.deck.take_back(self.system.bus());
        self.system = System::new(build(&self.roms, self.cartridge.as_ref(), &self.deck));
        // A machine that had trapped is a new one now and runs again, as it
        // does after a slot is loaded. Without this a reset, or a cartridge
        // swap, would leave the window up on a frozen frame.
        self.stopped = false;
        self.listen();
        // The new machine knows nothing about the pen, and the cursor has not
        // moved: tell it where the pen is rather than wait for the next move.
        self.aim_the_pen();
    }

    /// Does what a key or a menu entry asked for. One place, so the two
    /// cannot come to mean different things.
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
    /// The tape's name goes along with the snapshot so that loading the slot
    /// can put the same name back on the window; the tape itself is in the
    /// snapshot. Writing a slot that holds something replaces it — the file is
    /// finished before it takes the slot's name, so a failed write leaves the
    /// old one there.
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
    /// fingerprint and refuses a mismatch, which the slot's name should
    /// already have made impossible. Whatever goes wrong, the running machine
    /// is left exactly as it was.
    ///
    /// Two things are then taken from the host rather than from the file. The
    /// deck takes on the snapshot's tape, so a later reset rewinds *that* tape
    /// and not the one the session started with. And the pen is aimed where
    /// the mouse is now, as a reset does: the mouse is live input, and a pen
    /// left where it was when the slot was saved would point somewhere the
    /// cursor is not. Keys are left as the snapshot has them — which, from
    /// this frontend, is all up, since holding the command modifier releases
    /// every key.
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
                // A machine that had trapped is running again: the slot is
                // from before it did.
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
    /// A key press whose only visible effect is a line on a terminal that may
    /// not be on screen looks like a bug in the emulator — `choose_cassette`
    /// makes the same argument. The dialog is modal, so the clock is
    /// re-origined afterwards, for the reason `show_about` gives.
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
    /// The same file the tools produce, from the same encoder: that is what
    /// turns "I saw something odd" into something the comparison machinery can
    /// pick up, and it is why the encoder is in `to7-files` rather than in
    /// either caller.
    ///
    /// A failure goes through `complain`, so it has a dialog where there is
    /// one. It used to be a line on stderr alone, and the commonest failure —
    /// an installed build writing into a directory it cannot write to — was
    /// invisible on exactly the builds that have no terminal.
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
    /// In a dialog where there is one, and on stdout where there is not. Linux
    /// has neither a menu nor `rfd` here — the same gate, for the same reason,
    /// as the menu itself — so the box becomes a paragraph on the terminal.
    /// That is a poorer thing than a window and it is still the same words:
    /// [`to7_desktop::about::TEXT`] is one constant, and `--version` prints it
    /// too.
    ///
    /// The clock is re-origined on the way out, and that is not tidiness. A
    /// message dialog is modal and holds the event loop for as long as
    /// somebody leaves it open; `pace` would then see every deadline in that
    /// gap as missed and report a few thousand abandoned frames at exit as
    /// though the emulator could not keep up. `serve_the_menu` says the same
    /// thing at greater length — this does it here as well because the
    /// keyboard reaches this box without going through the menu at all.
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

    /// Borderless fullscreen, on and off. Borderless rather than exclusive:
    /// nothing here wants to change the display's mode.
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
        // Physical, which is the whole point: on a Retina display a
        // 1280-logical-pixel window has 2560 physical ones, and a factor taken
        // from the logical size would be half what it should be.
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

        // The requested size is *logical*, so the window is the same physical
        // size on a Retina display as on any other — which is what somebody
        // asking for "4x" means by it. The factor the picture is actually
        // drawn at is computed from the physical surface, in `draw`.
        let size = LogicalSize::new(
            to7_core::WIDTH as u32 * self.scale,
            to7_core::HEIGHT as u32 * self.scale,
        );
        let attributes = Window::default_attributes()
            // From `transport`, which is also what `feedback` builds on: a
            // window whose name is written in two places is a window that ends
            // up with two names.
            .with_title(&self.title)
            .with_cursor(winit::window::CursorIcon::Crosshair)
            .with_inner_size(size);
        // The small icon at the left of the title bar. Windows takes the
        // taskbar's from the `.exe` by itself, but a window's own icon is the
        // window's to set, and `winit` sets none unless asked. It is the
        // resource `build.rs` compiles in — ID 1, `winresource`'s default — so
        // there is no second copy of the picture and nothing to decode. A
        // build without it, which is any debug build, gets the generic icon.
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
        // Nothing here has tabs, and AppKit would otherwise put `Show Tab
        // Bar` and `Show All Tabs` in the `View` menu. Before the bar goes
        // up, so that it is built without them.
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::ActiveEventLoopExtMacOS;
            event_loop.set_allows_automatic_window_tabbing(false);
        }
        // After the window exists, because on macOS the bar belongs to
        // `NSApp` and there is no `NSApp` before the event loop has come up.
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Some(bar) = self.menu.as_ref() {
            bar.attach(&window);
        }
        self.window = Some(window);

        // The clock starts when there is something to show, not when the
        // process did: whatever the window system took to come up is not the
        // machine's to make up for.
        self.start = Instant::now();
        self.frame = 0;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            // The picture is redrawn every frame anyway; drawing again here is
            // what keeps it right while the window is being resized, when the
            // platform may hold the loop and deliver nothing else.
            WindowEvent::RedrawRequested | WindowEvent::Resized(_) => self.draw(),
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                // Nothing reaches the machine while the command modifier is
                // down, so anything held when it goes down would stay held.
                if for_the_frontend(self.modifiers) {
                    self.release_everything();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if for_the_frontend(self.modifiers) => {
                // A shortcut, or nothing. The machine hears none of it: the
                // TO7/70 has no key like this modifier, so a character typed
                // with it down was not meant for the machine.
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
                    // On the way down only: a command that fired again on the
                    // way up would reset twice and screenshot twice.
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

    /// The pacing, and the only place the loop decides to wait.
    ///
    /// `winit` calls this whenever it has run out of events. The arithmetic is
    /// in `pace`; what is here is the split between handing time back to the
    /// host and holding on to it.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Before the pacing rather than after it: a click that inserts a tape
        // opens a modal dialog, and `serve_the_menu` re-origins the clock on
        // the way out. Doing it here means the frame this call goes on to run
        // is the first of the new count, and none of `pace`'s arithmetic ever
        // sees the gap.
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
                    // Inside the spin margin. Waiting on the OS to wake us
                    // within two milliseconds is what it is bad at, so the
                    // rest is spun out here, where it lands where the
                    // arithmetic says.
                    let due = pace::due(self.frame);
                    while self.start.elapsed() < due {
                        std::hint::spin_loop();
                    }
                    self.run_frame();
                } else {
                    // Everything above the margin goes back to the host. Being
                    // woken late here is fine and expected: the branch above
                    // is what makes the deadline.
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

    /// Every key held back from the machine actually does something.
    ///
    /// The two lists live apart on purpose — `keymap` owns what the machine
    /// may not have, this file owns what the frontend does instead — and a key
    /// on the first list missing from the second would simply be dead. Nothing
    /// about a dead key announces itself.
    #[test]
    fn every_reserved_key_does_something() {
        for reserved in keymap::RESERVED {
            assert!(
                command(Host::Named(reserved)).is_some(),
                "{reserved:?} is held back from the machine and does nothing"
            );
        }
    }

    /// Every command has a key. Adding a `Command` and forgetting to bind it
    /// leaves a feature that exists in the type and nowhere else.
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
            // The deck. These five matter more than the rest: Linux has no
            // menu, so a key is the only way to reach them there at all.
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

    /// Not shift: `Cmd`+`Shift`+`3`, `4` and `5` are the Mac's screenshots and
    /// never reach the window. Shift changes nothing about a slot key, so no
    /// slot depends on a chord the host may eat.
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

    /// The digits are the machine's keys too. What keeps a slot shortcut from
    /// also typing its digit is that the command modifier takes the whole key
    /// for the frontend, whatever is held with it — while the save modifier
    /// alone takes nothing away from the machine.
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
        // And the digits really are machine keys, which is why that matters.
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
