//! The window and the event pump, and nothing else.
//!
//! Everything with an opinion in it — the scaling, the pacing, the key
//! mapping — is in the library beside this file, where it is tested without a
//! display. What is left here is the part that cannot be: create a window,
//! hand it a buffer, and turn the event loop's callbacks into calls on the
//! machine.
//!
//! Read `README.md` in this directory for how to run it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use clap::Parser;
use pixels::{Pixels, SurfaceTexture};
use to7_core::{Machine, System};
use to7_desktop::keymap::{self, Host, Modifier, Named};
use to7_desktop::pace::{self, Pace};
use to7_desktop::scale;
use to7_desktop::transport::{self, Deck};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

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
    /// The MAME romset zip holding the monitor and the MC6846's ROM.
    ///
    /// The ROMs are not redistributable and are not in this repository. See
    /// this crate's `README.md`.
    romset: PathBuf,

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

    /// The starting scale factor. The window is resizable and refits itself
    /// whatever this is.
    #[arg(long, default_value_t = DEFAULT_SCALE, value_parser = clap::value_parser!(u32).range(1..=16))]
    scale: u32,
}

/// How big the window starts.
///
/// 4x is 1280 x 800: big enough to read on a normal display without filling
/// it, and small enough to leave room for the window it sits in. 3x is
/// noticeably cramped; 5x is most of a laptop screen.
const DEFAULT_SCALE: u32 = 4;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::parse();

    let roms = to7_files::romset::load(&options.romset)?;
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

    let event_loop = EventLoop::new()?;
    // `Poll` rather than `Wait`: the machine has somewhere to be every 19.968
    // ms whether or not anything happened, so the loop asks to be called back
    // and `about_to_wait` decides how long to give the host in between.
    event_loop.set_control_flow(ControlFlow::Poll);
    event_loop.run_app(&mut Emulator::new(
        roms,
        cartridge,
        Deck::new(cassette),
        options.scale,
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
/// `CLOAD` takes the next program and `CLOAD"NAME"` hunts for one. The defects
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
    /// Borderless fullscreen, on and off.
    Fullscreen,
    /// Write the frame as the same PNG the tools produce.
    Screenshot,
    /// Say what this program is, and which version of it this is.
    About,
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

/// What a key held with [`COMMAND_MODIFIER`] does.
///
/// Matched on where the key **is** rather than on what it produces. A
/// character is a meaning and belongs to the layout; a shortcut is a place on
/// the keyboard, and holding a modifier changes what a key produces on most
/// layouts anyway — on a French Mac the letter under `S` stops being `s` the
/// moment a modifier is down.
const fn shortcut(code: KeyCode) -> Option<Command> {
    match code {
        KeyCode::KeyF => Some(Command::Fullscreen),
        KeyCode::KeyS => Some(Command::Screenshot),
        // Where a Mac keeps Select All, which this window has nothing to do
        // with: there is no text in it and nothing to select. The About box is
        // on a key at all — rather than in the menu alone — because Linux has
        // no menu, and a frontend where a feature exists on two platforms out
        // of three is a frontend with two behaviours to remember.
        KeyCode::KeyA => Some(Command::About),
        _ => None,
    }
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
    use to7_desktop::transport::Items;

    /// What a click on the menu asked for.
    ///
    /// Three, because only three do anything. `Play` is the mode the deck is
    /// always in and `Record` is disabled, so neither can ask for a change.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Action {
        /// Choose a `.k7` and put it in.
        Insert,
        /// Take out what is in there.
        Eject,
        /// Say what this program is.
        About,
    }

    /// The menu bar, and the items whose state has to be kept up.
    pub struct Bar {
        /// The bar itself. Kept because dropping it drops the menu off the
        /// window, and because `attach` needs it: on macOS it is what the
        /// application bar *is*.
        root: Menu,
        about: MenuItem,
        insert: MenuItem,
        eject: MenuItem,
        play: CheckMenuItem,
        record: CheckMenuItem,
        /// What was last pushed to the items, so that fifty frames a second do
        /// not become fifty rounds of `set_enabled` a second.
        shown: Option<Items>,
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
        pub fn new() -> Option<Self> {
            // Ours rather than `PredefinedMenuItem::about`, which would open
            // the host's own panel and would be reachable from nowhere but
            // this menu. The keyboard has to reach the same box on every
            // platform — Linux has no menu at all — so the box is the
            // frontend's and this entry only asks for it. See
            // `Emulator::show_about`.
            let about = MenuItem::new(format!("About {}", to7_desktop::about::NAME), true, None);
            let insert = MenuItem::new("Insert Cassette…", true, None);
            let eject = MenuItem::new("Eject Cassette", false, None);
            // Checked and enabled: playing is the only thing this deck does.
            let play = CheckMenuItem::new("Play", false, true, None);
            // Disabled, and labelled so that the greying explains itself
            // rather than looking like a bug. It is wired to nothing at all —
            // writing a tape is its own milestone.
            let record = CheckMenuItem::new("Record (needs SAVE support)", false, false, None);

            // No accelerators anywhere in here. The frontend's shortcuts are
            // `command` and `shortcut` in the parent module and they are not
            // being touched; a second place where keys are bound is a second
            // place to check before adding one.
            let cassette = Submenu::new("Cassette", true);
            cassette
                .append_items(&[
                    &insert,
                    &eject,
                    &PredefinedMenuItem::separator(),
                    &play,
                    &record,
                ])
                .ok()?;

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
                eject,
                play,
                record,
                shown: None,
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
                if let Ok(handle) = window.window_handle() {
                    if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                        let _ = self.root.init_for_hwnd(isize::from(win32.hwnd));
                    }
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
            self.eject.set_enabled(items.eject);
            self.play.set_enabled(items.play);
            self.record.set_enabled(items.record);
            self.shown = Some(items);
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
            if id == self.insert.id() {
                return Some(Action::Insert);
            }
            if id == self.eject.id() {
                return Some(Action::Eject);
            }
            if id == self.play.id() {
                // A check item toggles itself when clicked, and Play is not a
                // thing that can be turned off: put the tick back.
                self.play.set_checked(true);
            }
            None
        }
    }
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
        scale: u32,
    ) -> Self {
        Self {
            system: System::new(build(&roms, cartridge.as_ref(), &deck)),
            roms,
            cartridge,
            deck,
            window: None,
            pixels: None,
            scale,
            start: Instant::now(),
            modifiers: ModifiersState::empty(),
            surface: (0, 0),
            frame: 0,
            dropped: 0,
            stopped: false,
            cursor: None,
            contact: false,
            title: String::from(transport::TITLE),
            waiting: false,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            menu: menu::Bar::new(),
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
                self.deck.insert(k7);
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

    /// Takes the tape out, of the deck and of the machine at once.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn eject_cassette(&mut self) {
        self.deck.eject();
        self.deck.fit(self.system.bus_mut());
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
    fn serve_the_menu(&mut self) {
        let Some(action) = self.menu.as_ref().and_then(menu::Bar::poll) else {
            return;
        };
        match action {
            menu::Action::Insert => self.choose_cassette(),
            menu::Action::Eject => self.eject_cassette(),
            menu::Action::About => self.show_about(),
        }
        self.start = Instant::now();
        self.frame = 0;
        // The machine has a different tape in it, or none: say so at once
        // rather than at the next frame.
        self.feedback();
    }

    /// Nothing to serve where there is no menu. See the [`menu`] module.
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    #[allow(clippy::unused_self)]
    const fn serve_the_menu(&mut self) {}

    /// Runs one frame's worth of cycles, then draws what came out.
    ///
    /// The cycle budget is the machine's own frame, and the loop overshoots it
    /// by at most one instruction: a step cannot be interrupted part-way, and
    /// truncating one would be a lie about what the CPU did. The overshoot is
    /// not carried forward, because the pacing measures wall time rather than
    /// cycles — an instruction's worth of slack is far below the resolution
    /// anything here can hold anyway.
    fn run_frame(&mut self) {
        if !self.stopped {
            let mut spent = 0u32;
            while spent < pace::CYCLES_PER_FRAME {
                match self.system.step() {
                    Ok(step) => spent += u32::from(step.cycles),
                    Err(trap) => {
                        eprintln!("the CPU trapped at ${:04X}: {trap:?}", self.system.cpu().pc);
                        eprintln!("the machine has stopped; the window stays up.");
                        self.stopped = true;
                        break;
                    }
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
            bar.refresh(transport::items(self.deck.is_loaded(), motor));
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
        self.system = System::new(build(&self.roms, self.cartridge.as_ref(), &self.deck));
        // The new machine knows nothing about the pen, and the cursor has not
        // moved: tell it where the pen is rather than wait for the next move.
        self.aim_the_pen();
    }

    /// Writes the frame as a PNG beside wherever the program was run.
    ///
    /// The same file the tools produce, from the same encoder: that is what
    /// turns "I saw something odd" into something the comparison machinery can
    /// pick up, and it is why the encoder is in `to7-files` rather than in
    /// either caller.
    fn screenshot(&self) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());

        let mut path = PathBuf::from(format!("to7-{stamp}.png"));
        // A second screenshot inside the same second must not overwrite the
        // first.
        for suffix in 2..100 {
            if !path.exists() {
                break;
            }
            path = PathBuf::from(format!("to7-{stamp}-{suffix}.png"));
        }

        let png = to7_files::screenshot::png(&self.system.bus().frame());
        match std::fs::write(&path, png) {
            Ok(()) => eprintln!("wrote {}", path.display()),
            Err(e) => eprintln!("{}: {e}", path.display()),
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
            window.set_fullscreen(full.then(|| Fullscreen::Borderless(None)));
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
                if self.modifiers.contains(COMMAND_MODIFIER) {
                    self.release_everything();
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if self.modifiers.contains(COMMAND_MODIFIER) =>
            {
                // A shortcut, or nothing. The machine hears none of it: the
                // TO7/70 has no key like this modifier, so a character typed
                // with it down was not meant for the machine.
                if event.state == ElementState::Pressed && !event.repeat {
                    if let PhysicalKey::Code(code) = event.physical_key {
                        match shortcut(code) {
                            Some(Command::Fullscreen) => self.toggle_fullscreen(),
                            Some(Command::Screenshot) => self.screenshot(),
                            Some(Command::About) => self.show_about(),
                            Some(Command::Reset) | None => {}
                        }
                    }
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
                        match command {
                            Command::Reset => self.reset(),
                            Command::Fullscreen => self.toggle_fullscreen(),
                            Command::Screenshot => self.screenshot(),
                            Command::About => self.show_about(),
                        }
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
        self.serve_the_menu();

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
        let combos: Vec<Command> = [KeyCode::KeyF, KeyCode::KeyS, KeyCode::KeyA]
            .into_iter()
            .filter_map(shortcut)
            .collect();

        for wanted in [
            Command::Reset,
            Command::Fullscreen,
            Command::Screenshot,
            Command::About,
        ] {
            assert!(
                bare.contains(&wanted) || combos.contains(&wanted),
                "{wanted:?} cannot be reached from any key"
            );
        }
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
