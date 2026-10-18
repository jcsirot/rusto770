//! The memory map, and the one bit that moves it.
//!
//! Source: MAME's `to770_map` in `src/mame/thomson/thomson.cpp`.
//!
//! ```text
//! $0000-$3FFF  cartridge ROM, 4 x 16 KB banks   (nothing plugged in: $39)
//! $4000-$5FFF  video window, one of two 8 KB pages
//! $6000-$9FFF  16 KB of base RAM, never banked
//! $A000-$DFFF  banked RAM, 6 x 16 KB
//! $E000-$E7BF  extension ROM                    (nothing plugged in)
//! $E7C0-$E7C7  MC6846
//! $E7C8-$E7CB  the system PIA: keyboard, RAM bank
//! $E7CC-$E7CF  the game PIA: joysticks and sound
//! $E7D0-$E7FF  the extension's I/O (not built) and the gate array
//! $E800-$EFFF  the MC6846's own 2 KB ROM
//! $F000-$FFFF  the 4 KB monitor ROM
//! ```
//!
//! # The video window
//!
//! There are 16 KB of video RAM and an 8 KB window onto it: the *forme* page
//! (which pixels are lit) and the *couleur* page. One is visible at a time, and
//! reads and writes follow the same page.
//!
//! Bit 0 of the MC6846's port chooses: bit 0 set selects the page at offset
//! `$0000`, bit 0 clear the one at `$2000` (MAME's `thom_set_mode_point`). After
//! reset the second page is shown.
//!
//! # The two PIAs
//!
//! Both PIAs' register-select lines are crossed, so the four registers are not in
//! the datasheet's order:
//!
//! ```text
//! $E7C8  PRA / DDRA      $E7CA  CRA
//! $E7C9  PRB / DDRB      $E7CB  CRB
//! ```
//!
//! The mapping is MAME's `read_alt`, and [`REGISTERS`] pins it.
//!
//! # Unbuilt peripherals
//!
//! The extension I/O is not built: reads of what is not built return zero and
//! writes are dropped.
//!
//! Everything that moves without the CPU asking, the beam counters at
//! `$E7E4-$E7E7`, the 50 Hz signal on the system PIA's `CA1`, the MC6846's timer,
//! the light pen, the cassette and the speaker, advances through
//! [`Machine::tick`]. `$E7E4-$E7E7` is the one block in the map that takes a
//! write: bit 0 of the first register arms the pen. See [`crate::lightpen`].
//!
//! The design notes are in `docs/to7-core.md`.

use m6809::{Bus, Cpu};

use crate::cartridge::Cartridge;
use crate::cassette::{Cassette, Tape};
use crate::clock::Clocked;
use crate::frame::{CYCLES_PER_FRAME, Point, Timing};
use crate::keyboard::{Key, Keyboard};
use crate::lightpen::LightPen;
use crate::mc6846::Mc6846;
use crate::pia::{Pia, Pins, Reg};
use crate::snapshot::{Fingerprint, Snapshot, SnapshotError};
use crate::sound::{self, Sound};
use crate::video::{self, Frame};

/// The monitor ROM's size, `$F000-$FFFF`.
pub const MONITOR_LEN: usize = 0x1000;

/// The MC6846's internal ROM, `$E800-$EFFF`.
pub const MC6846_ROM_LEN: usize = 0x0800;

/// One video page. Two of them make the video RAM.
const VIDEO_PAGE_LEN: usize = 0x2000;

/// The RAM, laid out as MAME's 128 KB `ram` device: 16 KB of video RAM, then
/// 16 KB of base RAM, then 6 banks of 16 KB.
const VRAM: usize = 0x0_0000;
const BASE_RAM: usize = 0x0_4000;
const BANKED_RAM: usize = 0x0_8000;
const RAM_LEN: usize = 0x2_0000;

/// One banked RAM window.
const BANK_LEN: usize = 0x4000;

/// How many banks sit behind that window.
const RAM_BANKS: usize = 6;

const _: () = assert!(BANKED_RAM + RAM_BANKS * BANK_LEN == RAM_LEN);

/// What the RAM holds at power-on.
///
/// Every mapped RAM address of a freshly started MAME `to770` reads `$FF`. The
/// monitor reads RAM it has never written: it tests `$60FE` for the warm-boot
/// marker `$A55A`.
const RAM_AT_POWER_ON: u8 = 0xFF;

/// What the cartridge window reads with no cartridge inserted.
///
/// `$39` (`RTS`), MAME's `ROM_FILL(0x00000, 0x10000, 0x39)`.
const NO_CARTRIDGE: u8 = 0x39;

/// What an address nobody drives reads as.
///
/// Zero, as MAME returns for `$E000-$E7BF`.
const UNMAPPED: u8 = 0x00;

/// What a peripheral that is not built reads as.
///
/// A placeholder for a chip that exists but is not built; kept apart from
/// [`UNMAPPED`], which is a bus with nothing on it.
const UNBUILT: u8 = 0x00;

/// The four PIA registers in the order the TO7/70's address lines put them.
///
/// MAME's `read_alt`/`write_alt` swap the two select bits:
/// `read(((offset << 1) & 0x02) | ((offset >> 1) & 0x01))`.
pub const REGISTERS: [Reg; 4] = [Reg::DataA, Reg::DataB, Reg::ControlA, Reg::ControlB];

/// What the system PIA's port B reads on its input pins.
///
/// Nothing drives them; undriven port B pins read zero, as in MAME.
const SYS_PORT_B_INPUT: u8 = 0x00;

/// The MC6846 port bit the light pen's button drives.
///
/// `to7_timer_port_in`: `lightpen = (m_io_lightpen_button->read() & 1) ? 2 : 0`.
const PEN_BUTTON: u8 = 0x02;

/// The MC6846 port bit the cassette reader drives.
///
/// MAME's `to7_timer_port_in`: `cass = to7_get_cassette() ? 0x80 : 0`. It
/// carries the demodulated bit (see [`crate::cassette`]). With nothing in the
/// reader it is clear; with a tape in and the motor off it is set.
const CASSETTE_INPUT: u8 = 0x80;

/// What the game PIA reads with nothing plugged in.
///
/// Port A is the joystick directions, active low, so idle is all ones. Port B
/// is the buttons, active low except bits 0-1 and 4-5, which are active high:
/// `$CC`.
const IDLE_JOYSTICK: Pins = Pins { a: 0xFF, b: 0xCC };

/// The TO7/70 around the CPU.
///
/// It owns the memory and the peripherals and speaks to the CPU through
/// [`Bus`]. The ROMs arrive as bytes.
pub struct Machine {
    /// Video, base and banked RAM in one allocation.
    ram: Box<[u8]>,
    monitor: Box<[u8; MONITOR_LEN]>,
    mc6846_rom: Box<[u8; MC6846_ROM_LEN]>,
    mc6846: Mc6846,
    /// Where the beam is. It starts at [`crate::frame::MAME_PHASE`]; see
    /// [`Machine::tick`].
    timing: Timing,
    /// Keyboard, cassette, the RAM bank — and the `FIRQ` line.
    sys_pia: Pia,
    /// Which keys are down, set through [`Machine::set_key`].
    keyboard: Keyboard,
    /// Where the light pen points, set through [`Machine::set_light_pen`].
    light_pen: LightPen,
    /// Joysticks, connected to nothing, and the sound's 6-bit DAC on port B
    /// — and the `IRQ` line.
    game_pia: Pia,
    /// Which video page the window at `$4000-$5FFF` shows: `0` or
    /// [`VIDEO_PAGE_LEN`].
    video_page: usize,
    /// What is in the slot, if anything.
    cartridge: Option<Cartridge>,
    /// The bank the window shows, as latched: the low two bits of the address
    /// of a write to `$0000-$1FFF` or a read of `$0000-$0003`. Kept unreduced
    /// and reduced modulo the cartridge's bank count at every use; it latches
    /// with no cartridge too.
    cart_bank: u8,
    /// Which of the six RAM banks answers at `$A000-$DFFF`.
    ///
    /// Chosen by the system PIA's `DDRB`; see [`Machine::follow_the_bank_select`].
    ram_bank: usize,
    /// What is in the cassette reader, put there by
    /// [`Machine::insert_cassette`].
    cassette: Option<Cassette>,
    /// The speaker. `None` until [`Machine::enable_sound`].
    sound: Option<Sound>,
}

impl core::fmt::Debug for Machine {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Machine")
            .field("mc6846", &self.mc6846)
            .field("timing", &self.timing)
            .field("sys_pia", &self.sys_pia)
            .field("keyboard", &self.keyboard)
            .field("light_pen", &self.light_pen)
            .field("game_pia", &self.game_pia)
            .field("video_page", &self.video_page)
            .field("cartridge", &self.cartridge)
            .field("cart_bank", &self.cart_bank)
            .field("ram_bank", &self.ram_bank)
            .field("cassette", &self.cassette)
            .field("sound", &self.sound)
            .finish_non_exhaustive()
    }
}

impl Machine {
    /// A machine at power-on with both ROMs in place and an empty slot.
    #[must_use]
    pub fn new(monitor: &[u8; MONITOR_LEN], mc6846_rom: &[u8; MC6846_ROM_LEN]) -> Self {
        Self::with_cartridge(monitor, mc6846_rom, None)
    }

    /// The same machine with something in the cartridge slot.
    ///
    /// The slot is fixed at construction, like the ROMs, because that is what
    /// a machine is: MAME loads the image before the CPU is let go, and the
    /// monitor decides on the very first bytes it reads whether there is a
    /// cartridge to hand over to. Inserting one into a running machine would
    /// be a different question, and not one anything asks yet.
    #[must_use]
    pub fn with_cartridge(
        monitor: &[u8; MONITOR_LEN],
        mc6846_rom: &[u8; MC6846_ROM_LEN],
        cartridge: Option<Cartridge>,
    ) -> Self {
        let mut machine = Self {
            ram: vec![RAM_AT_POWER_ON; RAM_LEN].into_boxed_slice(),
            monitor: Box::new(*monitor),
            mc6846_rom: Box::new(*mc6846_rom),
            mc6846: Mc6846::new(),
            timing: Timing::at(crate::frame::MAME_PHASE),
            sys_pia: Pia::new(),
            keyboard: Keyboard::new(),
            light_pen: LightPen::new(),
            game_pia: Pia::new(),
            video_page: 0,
            cartridge,
            cart_bank: 0,
            ram_bank: 0,
            cassette: None,
            sound: None,
        };
        machine.follow_the_port();
        machine
    }

    /// What the slot holds, if anything.
    #[must_use]
    pub const fn cartridge(&self) -> Option<&Cartridge> {
        self.cartridge.as_ref()
    }

    /// What the cartridge window shows at `addr`, whoever is asking.
    ///
    /// No side effect: the bank the read at `$0000-$0003` selects is latched
    /// by [`Bus::read`] and nowhere else, so [`Machine::peek`] can share this.
    fn cartridge_byte(&self, addr: u16) -> u8 {
        self.cartridge
            .as_ref()
            .map_or(NO_CARTRIDGE, |cart| cart.read(self.cart_bank, addr))
    }

    /// The MC6846, to look at.
    #[must_use]
    pub const fn mc6846(&self) -> &Mc6846 {
        &self.mc6846
    }

    /// Where the beam is. [`Machine::tick`] drives it.
    #[must_use]
    pub const fn timing(&self) -> &Timing {
        &self.timing
    }

    /// Presses or releases a key.
    ///
    /// The matrix carries a level rather than an event, so this is idempotent
    /// and a key stays down until released. Keys are named; only
    /// [`crate::keyboard`] knows the matrix.
    pub fn set_key(&mut self, key: Key, pressed: bool) {
        self.keyboard.set(key, pressed);
    }

    /// Which keys are down.
    #[must_use]
    pub const fn keyboard(&self) -> &Keyboard {
        &self.keyboard
    }

    /// Points the light pen at a pixel of the picture, or at nothing.
    ///
    /// `None` is a pen aimed at the border, off the screen, or put down; it
    /// never pulses. The caller hands over a [`Point`] of the frame.
    pub const fn set_light_pen(&mut self, at: Option<Point>, contact: bool) {
        self.light_pen.aim(at, contact);
    }

    /// The light pen.
    #[must_use]
    pub const fn light_pen(&self) -> &LightPen {
        &self.light_pen
    }

    /// Puts a tape in the reader, rewound to its first bit.
    ///
    /// The caller builds the [`Tape`] (see `to7-files`' `k7` module). It can
    /// be done at any time. The head does not move until the motor starts.
    pub fn insert_cassette(&mut self, tape: Tape) {
        self.cassette = Some(Cassette::new(tape));
    }

    /// Puts the recording head down on the tape in the reader, or lifts it.
    ///
    /// Nothing is written to the tape unless the head is down.
    pub fn set_cassette_recording(&mut self, on: bool) {
        if let Some(cassette) = &mut self.cassette {
            cassette.set_recording(on);
        }
    }

    /// Winds the tape in the reader back to its start, if there is one.
    pub fn rewind_cassette(&mut self) {
        if let Some(cassette) = &mut self.cassette {
            cassette.rewind();
        }
    }

    /// Takes the tape back out. The pin then reads 0, an empty reader.
    pub fn eject_cassette(&mut self) {
        self.cassette = None;
    }

    /// What is in the reader.
    #[must_use]
    pub const fn cassette(&self) -> Option<&Cassette> {
        self.cassette.as_ref()
    }

    /// Which ROMs and which cartridge this machine was built with, as a save
    /// state names them.
    #[must_use]
    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::of(&self.monitor, &self.mc6846_rom, self.cartridge.as_ref())
    }

    /// Everything that changes while the machine runs, beside `cpu`.
    ///
    /// The video page is not taken: see [`Machine::apply`].
    pub(crate) fn capture(&self, cpu: &Cpu) -> Snapshot {
        Snapshot {
            fingerprint: self.fingerprint(),
            cpu: *cpu,
            ram: self.ram.to_vec(),
            mc6846: self.mc6846,
            timing: self.timing,
            sys_pia: self.sys_pia,
            keyboard: self.keyboard,
            light_pen: self.light_pen,
            game_pia: self.game_pia,
            cart_bank: self.cart_bank,
            ram_bank: self.ram_bank as u8,
            cassette: self.cassette.clone(),
        }
    }

    /// Puts this machine in the state `snapshot` describes, and hands back the
    /// CPU that goes with it.
    ///
    /// Everything is checked before anything is written, so a refusal leaves
    /// the machine as it was built.
    ///
    /// The video page is recomputed from the MC6846's port
    /// ([`Machine::follow_the_port`]).
    pub(crate) fn apply(&mut self, snapshot: Snapshot) -> Result<Cpu, SnapshotError> {
        self.fingerprint().admits(&snapshot.fingerprint)?;
        if snapshot.ram.len() != RAM_LEN {
            return Err(SnapshotError::Inconsistent {
                what: "the RAM is not the machine's 128 KB",
            });
        }
        if usize::from(snapshot.ram_bank) >= RAM_BANKS {
            return Err(SnapshotError::Inconsistent {
                what: "a RAM bank the machine does not have",
            });
        }

        let Snapshot {
            fingerprint: _,
            cpu,
            ram,
            mc6846,
            timing,
            sys_pia,
            keyboard,
            light_pen,
            game_pia,
            cart_bank,
            ram_bank,
            cassette,
        } = snapshot;
        self.ram = ram.into_boxed_slice();
        self.mc6846 = mc6846;
        self.timing = timing;
        self.sys_pia = sys_pia;
        self.keyboard = keyboard;
        self.light_pen = light_pen;
        self.game_pia = game_pia;
        self.cart_bank = cart_bank;
        self.ram_bank = usize::from(ram_bank);
        self.cassette = cassette;
        self.follow_the_port();
        Ok(cpu)
    }

    /// What the outside world drives on the MC6846's port pins.
    ///
    /// Two bits, as in MAME's `to7_timer_port_in`: the light pen's button and
    /// the cassette reader's demodulated output.
    fn mc6846_pins(&self) -> u8 {
        let mut pins = 0;
        if self.light_pen.contact() {
            pins |= PEN_BUTTON;
        }
        if self.cassette.as_ref().is_some_and(Cassette::level) {
            pins |= CASSETTE_INPUT;
        }
        pins
    }

    /// What the gate array answers about the beam — or about the pen, if the
    /// pen is armed.
    ///
    /// Source: `to770_video_device::gatearray_r`, which picks with
    /// `m_lightpen`.
    fn gate_array(&self, addr: u16) -> u8 {
        if self.light_pen.armed() {
            self.light_pen.position().gatearray(addr)
        } else {
            self.timing.position().gatearray(addr)
        }
    }

    /// What the keyboard matrix is driving onto the system PIA's port A.
    ///
    /// Port B's three low bits select a row, inverted ([`Keyboard::row`]).
    const fn keyboard_row(&self) -> u8 {
        self.keyboard.row(self.sys_pia.output_b())
    }

    /// What each PIA sees on its pins right now.
    const fn sys_pins(&self) -> Pins {
        Pins {
            a: self.keyboard_row(),
            b: SYS_PORT_B_INPUT,
        }
    }

    /// Points `$A000-$DFFF` at the bank the system PIA selects.
    ///
    /// The select is the complement of port B's direction register (MAME's
    /// `port_b_z_mask()`, `~ddr_b`), decoded over its top five bits. `$F8`, or
    /// any code the table does not name, leaves the bank alone.
    fn follow_the_bank_select(&mut self) {
        let select = !self.sys_pia.ddr_b() & 0xF8;
        let bank = match select {
            0xF0 => 0,
            0xE8 => 1,
            0x18 => 2,
            0x98 => 3,
            0x58 => 4,
            0xD8 => 5,
            // $F8 is "none selected"; an unknown code leaves the bank alone.
            _ => return,
        };
        self.ram_bank = bank;
    }

    /// Reads an address **without any of the side effects a read has**.
    ///
    /// For inspection. Reading a PIA data register through [`Bus::read`]
    /// clears that half's interrupt flags, and reading `$0000-$0003` with a
    /// cartridge in the slot selects a bank; this does neither.
    #[must_use]
    pub fn peek(&self, addr: u16) -> u8 {
        if let Some(index) = self.ram_index(addr) {
            return self.ram[index];
        }
        match addr {
            0x0000..=0x3FFF => self.cartridge_byte(addr),
            0xE000..=0xE7BF => UNMAPPED,
            0xE7C0..=0xE7C7 => self.mc6846.peek(addr & 7, self.mc6846_pins()),
            0xE7C8..=0xE7CB => self
                .sys_pia
                .peek(REGISTERS[(addr & 3) as usize], self.sys_pins()),
            0xE7CC..=0xE7CF => self
                .game_pia
                .peek(REGISTERS[(addr & 3) as usize], IDLE_JOYSTICK),
            // The gate array's four beam registers — or the light pen's, if
            // it is armed. The rest of the block is the extension's I/O,
            // which is not built.
            0xE7E4..=0xE7E7 => self.gate_array(addr),
            0xE7D0..=0xE7FF => UNBUILT,
            0xE800..=0xEFFF => self.mc6846_rom[addr as usize - 0xE800],
            0xF000..=0xFFFF => self.monitor[addr as usize - 0xF000],
            _ => unreachable!("every address is either RAM or matched here"),
        }
    }

    /// All 16 KB of video RAM: the *forme* page, then the *couleur* page.
    ///
    /// The window's selection does not come into it: the screen reads the same
    /// two pages whatever the CPU sees at `$4000-$5FFF`.
    #[must_use]
    pub fn video_ram(&self) -> &[u8] {
        &self.ram[VRAM..VRAM + 2 * VIDEO_PAGE_LEN]
    }

    /// The picture the two pages currently describe.
    ///
    /// Computed from memory when asked; nothing is buffered.
    #[must_use]
    pub fn frame(&self) -> Frame {
        let (forme, couleur) = self.video_ram().split_at(VIDEO_PAGE_LEN);
        Frame::from_pages(
            forme,
            couleur,
            video::border_index(self.mc6846.port_output()),
        )
    }

    /// Points the video window at the page the port's bit 0 selects.
    ///
    /// Called after every write to the chip. Bit 0 set means offset zero
    /// (`m_thom_mode_point = (!point) * 0x2000`).
    fn follow_the_port(&mut self) {
        self.video_page = if self.mc6846.port_output() & 1 == 0 {
            VIDEO_PAGE_LEN
        } else {
            0
        };
    }

    /// Where an address inside a RAM window lands in [`Machine::ram`], or
    /// `None` if it is not RAM.
    const fn ram_index(&self, addr: u16) -> Option<usize> {
        match addr {
            0x4000..=0x5FFF => Some(VRAM + self.video_page + (addr as usize - 0x4000)),
            0x6000..=0x9FFF => Some(BASE_RAM + (addr as usize - 0x6000)),
            0xA000..=0xDFFF => {
                Some(BANKED_RAM + self.ram_bank * BANK_LEN + (addr as usize - 0xA000))
            }
            _ => None,
        }
    }

    /// Starts producing samples at `rate` per second, for a frontend to take
    /// with [`Machine::drain_sound`].
    ///
    /// The speaker starts at the level the pins are at. A save state does not
    /// carry it: call this again on a machine built by [`System::restore`].
    ///
    /// [`System::restore`]: crate::System::restore
    pub fn enable_sound(&mut self, rate: u32) {
        let mut sound = Sound::new(rate);
        sound.advance(0, self.speaker_level());
        self.sound = Some(sound);
    }

    /// What the speaker hears right now: the buzzer on the MC6846's `CP2`
    /// and the DAC on the game PIA's port B, as their pins drive them.
    fn speaker_level(&self) -> u8 {
        sound::level(self.mc6846.cp2(), self.game_pia.output_b())
    }

    /// The samples finished since the last call, oldest first — none at all
    /// unless [`Machine::enable_sound`] was called.
    pub fn drain_sound(&mut self) -> impl Iterator<Item = f32> + '_ {
        self.sound.iter_mut().flat_map(Sound::drain)
    }
}

impl Bus for Machine {
    /// Reads, side effects and all.
    ///
    /// Only the PIAs and the cartridge window have any. [`Machine::peek`] is
    /// the same decode without them.
    fn read(&mut self, addr: u16) -> u8 {
        match addr {
            // A read of `$0000-$0003` selects a bank, and returns the byte of the
            // bank showing before it. An empty slot never switches.
            0x0000..=0x0003 if self.cartridge.is_some() => {
                let byte = self.cartridge_byte(addr);
                self.cart_bank = (addr & 3) as u8;
                byte
            }
            // Reading the counter acknowledges the timer's flag, if a read of
            // the status armed it.
            0xE7C0..=0xE7C7 => {
                let pins = self.mc6846_pins();
                self.mc6846.read(addr & 7, pins)
            }
            0xE7C8..=0xE7CB => {
                let pins = self.sys_pins();
                self.sys_pia.read(REGISTERS[(addr & 3) as usize], pins)
            }
            0xE7CC..=0xE7CF => self
                .game_pia
                .read(REGISTERS[(addr & 3) as usize], IDLE_JOYSTICK),
            _ => self.peek(addr),
        }
    }

    // Each arm is one region; several drop the write.
    #[allow(clippy::match_same_arms)]
    fn write(&mut self, addr: u16, value: u8) {
        if let Some(index) = self.ram_index(addr) {
            self.ram[index] = value;
            return;
        }
        match addr {
            // A write to the low half of the cartridge window selects a bank:
            // the address's low two bits.
            0x0000..=0x1FFF => self.cart_bank = (addr & 3) as u8,
            // The upper half of the window drops writes.
            0x2000..=0x3FFF => {}
            0xE7C0..=0xE7C7 => {
                self.mc6846.write(addr & 7, value);
                self.follow_the_port();
            }
            0xE7C8..=0xE7CB => {
                self.sys_pia.write(REGISTERS[(addr & 3) as usize], value);
                // The RAM bank hangs off DDRB, so any write to this chip may
                // have moved $A000-$DFFF.
                self.follow_the_bank_select();
            }
            0xE7CC..=0xE7CF => self.game_pia.write(REGISTERS[(addr & 3) as usize], value),
            // `gatearray_w`: offset zero, bit 0 arms the pen. The other three
            // registers are read-only.
            0xE7E4 => self.light_pen.arm(value),
            0xE7E5..=0xE7E7 => {}
            // ROM, unmapped space and unbuilt peripherals drop writes.
            _ => {}
        }
    }

    /// The system PIA drives `FIRQ`, and the game PIA and the MC6846 drive
    /// `IRQ`.
    ///
    /// Both lines are levels computed from the flags the chips hold (MAME's
    /// `to7_base`: `mainfirq` and `mainirq`).
    fn firq(&self) -> bool {
        self.sys_pia.irq()
    }

    fn irq(&self) -> bool {
        self.game_pia.irq() || self.mc6846.irq()
    }
}

impl Clocked for Machine {
    /// Advances the beam, the timer and the tape by an instruction's cycles,
    /// and records onto the tape if a head is down on it.
    ///
    /// `CA1` is sampled after the advance and handed to the system PIA, which
    /// raises the 50 Hz `FIRQ`; [`Pia::set_ca1`] sets its flag on the
    /// transition only. See [`crate::clock`].
    fn tick(&mut self, cycles: u32) {
        let before = self.timing.cycle();
        self.timing.advance(cycles);
        let after = self.timing.cycle();
        self.sys_pia.set_ca1(self.timing.init_line());

        // The pen's schedule for the frame is fixed from where the pen is at
        // the vertical blank, this clock's origin (`thom_vblank`).
        if cycles >= CYCLES_PER_FRAME || after < before {
            self.light_pen.start_frame();
        }
        // Each pulse is `cb1_w(1)` then `cb1_w(0)`.
        for _ in 0..self.light_pen.advance(before, after) {
            self.sys_pia.set_cb1(true);
            self.sys_pia.set_cb1(false);
        }

        self.mc6846.tick(cycles);

        let level = self.speaker_level();
        if let Some(sound) = &mut self.sound {
            sound.advance(cycles, level);
        }

        // Both cassette lines are read as levels every tick.
        //
        // The motor is the system PIA's `CA2`, inverted as in
        // `to7_set_cassette_motor` (`state ? DISABLED : ENABLED`).
        //
        // `CTO` is the MC6846 timer's output; during a `SAVE` it is the
        // recorded signal. It is sampled after the `tick` above.
        let cto = self.mc6846.cto();
        if let Some(cassette) = &mut self.cassette {
            cassette.set_motor(!self.sys_pia.ca2_line());
            cassette.advance(cycles, cto);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyboard;

    /// A machine with recognisable ROMs and nothing else.
    fn machine() -> Machine {
        let mut monitor = [0x00; MONITOR_LEN];
        monitor[0x0FFE] = 0xF9; // the RESET vector, at $FFFE
        monitor[0x0FFF] = 0x8D;
        monitor[0] = 0x11;
        Machine::new(&monitor, &[0x22; MC6846_ROM_LEN])
    }

    /// Releases the port's reset and marks bit 0 an output, the way the
    /// monitor's boot does.
    fn enable_the_port(m: &mut Machine) {
        m.write(0xE7C1, 0x38);
        m.write(0xE7C2, 0x7D);
    }

    /// The monitor writes both video pages, flipping between them; a machine
    /// with one memory there loses the first set of writes.
    #[test]
    fn the_two_video_pages_keep_their_own_bytes_through_a_flip() {
        let mut m = machine();
        enable_the_port(&mut m);

        m.write(0xE7C3, 0x01); // page at offset $0000
        m.write(0x414C, 0xAA);
        m.write(0xE7C3, 0x00); // the other page
        m.write(0x414C, 0x55);

        assert_eq!(m.read(0x414C), 0x55, "the page selected right now");
        m.write(0xE7C3, 0x01);
        assert_eq!(m.read(0x414C), 0xAA, "and the other one is untouched");
    }

    /// Reads and writes follow the same page. A machine that banked only reads
    /// would pass the test above and still be wrong.
    #[test]
    fn a_write_lands_in_the_page_that_was_selected_when_it_happened() {
        let mut m = machine();
        enable_the_port(&mut m);

        m.write(0xE7C3, 0x00);
        m.write(0x5FFF, 0x12);
        m.write(0xE7C3, 0x01);
        m.write(0x5FFF, 0x34);
        m.write(0xE7C3, 0x00);

        assert_eq!(m.read(0x5FFF), 0x12);
    }

    /// Bit 0 set selects the page at offset zero, and the machine powers on
    /// showing the other one. Both halves of the inversion, pinned.
    #[test]
    fn the_video_page_bit_is_inverted_and_starts_on_the_second_page() {
        let mut m = machine();
        assert_eq!(m.video_page, VIDEO_PAGE_LEN, "power-on shows page two");

        enable_the_port(&mut m);
        m.write(0xE7C3, 0x01);
        assert_eq!(m.video_page, 0, "bit 0 set means offset zero");
        m.write(0xE7C3, 0x00);
        assert_eq!(m.video_page, VIDEO_PAGE_LEN);
    }

    /// With the direction register at zero the pin drives nothing, so writing
    /// the data register moves no memory at all.
    #[test]
    fn the_direction_register_gates_the_video_page() {
        let mut m = machine();
        m.write(0xE7C1, 0x38); // release the reset, leave DDR at zero
        let before = m.video_page;

        m.write(0xE7C3, 0x01);
        assert_eq!(m.video_page, before, "an input pin selects nothing");

        m.write(0xE7C2, 0x01); // now bit 0 is an output
        assert_eq!(m.video_page, 0, "and the value it was holding takes effect");
    }

    #[test]
    fn base_ram_reads_back_what_was_written_and_no_bank_moves_it() {
        let mut m = machine();
        enable_the_port(&mut m);
        m.write(0x6000, 0x11);
        m.write(0x9FFF, 0x22);

        m.write(0xE7C3, 0x01);
        m.write(0x1000, 0x00); // a cartridge bank select, for good measure
        assert_eq!(m.read(0x6000), 0x11);
        assert_eq!(m.read(0x9FFF), 0x22);
    }

    #[test]
    fn the_roms_land_where_the_map_says_and_the_reset_vector_reads_out_of_them() {
        let mut m = machine();
        assert_eq!(m.read(0xF000), 0x11);
        assert_eq!(m.read(0xE800), 0x22);
        assert_eq!(m.read(0xEFFF), 0x22);
        assert_eq!(m.read_u16(0xFFFE), 0xF98D, "the RESET vector");

        m.write(0xF000, 0x99);
        assert_eq!(m.read(0xF000), 0x11, "a ROM is a ROM");
    }

    #[test]
    fn ram_comes_up_holding_what_mames_ram_holds() {
        let mut m = machine();
        assert_eq!(m.read(0x4000), RAM_AT_POWER_ON, "the video window");
        assert_eq!(m.read(0x60FE), RAM_AT_POWER_ON, "the warm-boot marker");
        assert_eq!(m.read(0xDFFF), RAM_AT_POWER_ON, "the banked RAM");
    }

    #[test]
    fn the_unbuilt_peripherals_read_zero_and_swallow_writes() {
        let mut m = machine();
        // $E7E4-$E7E7 is no longer in this list: the gate array's beam
        // registers answer there now, and the rest of the block does not.
        for addr in [0xE000, 0xE7BF, 0xE7D0, 0xE7E3, 0xE7E8, 0xE7FF] {
            m.write(addr, 0x42);
            assert_eq!(m.read(addr), UNMAPPED, "${addr:04X}");
        }
    }

    /// The gate array reports the beam, and the beam moves with the clock.
    ///
    /// With the pen unarmed, which is how the machine comes up: a write to
    /// `$E7E4` is what changes that, and the last stanza checks it does.
    #[test]
    fn the_gate_array_reports_the_beam_and_moves_with_the_clock() {
        let mut m = machine();
        // The machine's clock starts at `MAME_PHASE`, so the top-left of the
        // picture is that much less than a whole border away.
        m.tick(crate::frame::INIT_FALLS - crate::frame::MAME_PHASE);
        assert_eq!(m.read(0xE7E4), 0, "the top-left of the picture, high byte");
        assert_eq!(m.read(0xE7E5), 0, "and its low byte");
        assert_ne!(m.read(0xE7E7) & 0x80, 0, "INIT, in the active area");

        m.tick(crate::frame::CYCLES_PER_LINE);
        let count = (u16::from(m.read(0xE7E4)) << 8) | u16::from(m.read(0xE7E5));
        assert_eq!(count, 320, "one line on");

        m.write(0xE7E4, 0xFF);
        let again = (u16::from(m.read(0xE7E4)) << 8) | u16::from(m.read(0xE7E5));
        assert_eq!(again, 0, "armed, and the pen is aimed at nothing");

        m.write(0xE7E4, 0x00);
        let back = (u16::from(m.read(0xE7E4)) << 8) | u16::from(m.read(0xE7E5));
        assert_eq!(back, 320, "and the beam again");
    }

    /// Banked RAM answers, and answers from bank 0 until something selects
    /// another one.
    #[test]
    fn banked_ram_reads_back_out_of_bank_zero() {
        let mut m = machine();
        m.write(0xA000, 0x77);
        assert_eq!(m.read(0xA000), 0x77);
        assert_eq!(m.ram[BANKED_RAM], 0x77, "bank 0, at the start of the banks");
    }

    // ============================================== the screen

    /// The screen reads the same two pages whichever one the CPU's window
    /// happens to show. A machine that rendered "the visible page" would draw
    /// the couleur page as shapes every time the monitor left bit 0 clear.
    #[test]
    fn the_frame_reads_both_pages_whichever_one_the_window_shows() {
        let mut m = machine();
        enable_the_port(&mut m);

        m.write(0xE7C3, 0x01); // the forme page
        m.write(0x4000, 0xFF);
        m.write(0xE7C3, 0x00); // the couleur page
        m.write(0x4000, 0b1100_1010); // foreground 1, background 2

        let seen_from_the_couleur_page = m.frame();
        m.write(0xE7C3, 0x01);
        let seen_from_the_forme_page = m.frame();

        assert_eq!(
            seen_from_the_couleur_page.pixel(0, 0),
            1,
            "lit, in colour 1"
        );
        assert_eq!(
            seen_from_the_forme_page.pixels(),
            seen_from_the_couleur_page.pixels(),
            "flipping the window moves nothing on the screen"
        );
    }

    /// Sixteen kilobytes, forme page first — the order the video RAM
    /// comparison against MAME is taken in.
    #[test]
    fn video_ram_is_both_pages_with_the_forme_one_first() {
        let mut m = machine();
        enable_the_port(&mut m);

        m.write(0xE7C3, 0x01);
        m.write(0x4000, 0x11);
        m.write(0xE7C3, 0x00);
        m.write(0x4000, 0x22);

        let vram = m.video_ram();
        assert_eq!(vram.len(), 2 * VIDEO_PAGE_LEN);
        assert_eq!(vram[0], 0x11, "the page bit 0 selects when it is set");
        assert_eq!(vram[VIDEO_PAGE_LEN], 0x22);
    }

    /// The border comes off the same port that moves the window, and the two
    /// must not be read as one: bit 0 selects a page, bits 2 and 4-6 colour
    /// the border.
    #[test]
    fn the_border_follows_the_mc6846s_port() {
        let mut m = machine();
        enable_the_port(&mut m);

        assert_eq!(m.frame().border(), 8, "nothing driven: grey");

        m.write(0xE7C3, 0x15); // bits 0, 2 and 4
        assert_eq!(
            m.frame().border(),
            1,
            "bit 4 on, bit 2 clearing the high bit"
        );
        assert_eq!(m.video_page, 0, "and bit 0 still moved the window");
    }

    // ============================================== the two PIAs

    /// The select lines are crossed, so `$E7C9` is port B and not the control
    /// register. Pinned by behaviour: writing a control register and a data
    /// register have different effects.
    #[test]
    fn the_pia_registers_sit_where_the_crossed_select_lines_put_them() {
        let mut m = machine();

        // $E7CA is CRA: setting bit 2 makes $E7C8 the data register.
        m.write(0xE7CA, 0x04);
        m.write(0xE7C8, 0xFF);
        assert_eq!(
            m.read(0xE7C8),
            keyboard::IDLE,
            "$E7C8 is port A, reading the keyboard"
        );
        assert_eq!(m.read(0xE7CA) & 0x3F, 0x04, "$E7CA is CRA");

        // $E7CB is CRB, and $E7C9 is port B's data address — a DDR write while
        // bit 2 is clear, which is what the monitor does with $0F.
        m.write(0xE7C9, 0x0F);
        assert_eq!(m.read(0xE7C9), 0x0F, "$E7C9 answered as DDRB");
        m.write(0xE7CB, 0x04);
        assert_eq!(m.read(0xE7CB) & 0x3F, 0x04, "$E7CB is CRB");
        assert_eq!(m.read(0xE7C9), 0x00, "and now $E7C9 is port B's pins");
    }

    /// Sets the system PIA up the way a keyboard scan needs it: port A an
    /// input on its data address, port B's three low bits outputs on theirs.
    ///
    /// `DDRB` is `$07` and not `$FF` on purpose — the RAM bank select is the
    /// *complement* of the other five bits, so a wider direction register
    /// would move the bank while scanning the keyboard.
    fn ready_to_scan(m: &mut Machine) {
        m.write(0xE7C8, 0x00); // DDRA: port A is all inputs
        m.write(0xE7CA, 0x04); // CRA: select the data register
        m.write(0xE7C9, 0x07); // DDRB: the three row bits are outputs
        m.write(0xE7CB, 0x04); // CRB: select the data register
    }

    /// Port B's three low bits pick a row, inverted, and the row that answers
    /// is the one with the key in it. This is the test that would catch the
    /// inversion transcribed backwards: `1` is in row 2, so it answers
    /// selection 5 and nothing else.
    #[test]
    fn port_b_selects_a_keyboard_row_counting_from_seven() {
        let mut m = machine();
        ready_to_scan(&mut m);
        m.set_key(Key::D1, true);

        m.write(0xE7C9, 0x05);
        assert_eq!(m.sys_pia.output_b() & 7, 5);
        assert_eq!(
            m.read(0xE7C8),
            0x7F,
            "selection 5 is row 2, and `1` is bit 7"
        );

        m.write(0xE7C9, 0x02);
        assert_eq!(
            m.read(0xE7C8),
            keyboard::IDLE,
            "selection 2 is row 5, where nothing is pressed"
        );
    }

    /// A key reaches port A through the PIA, and only through the row it is
    /// in: the whole scan, one selection at a time.
    #[test]
    fn a_pressed_key_reaches_port_a_in_exactly_one_row() {
        let mut m = machine();
        ready_to_scan(&mut m);
        m.set_key(Key::Shift, true);

        for select in 0..8u8 {
            m.write(0xE7C9, select);
            let expected = if select == 7 { 0xFE } else { keyboard::IDLE };
            assert_eq!(m.read(0xE7C8), expected, "selection {select}");
        }

        m.set_key(Key::Shift, false);
        m.write(0xE7C9, 0x07);
        assert_eq!(m.read(0xE7C8), keyboard::IDLE, "and it comes back up");
    }

    /// The bank comes from the *complement* of DDRB, and an unknown code
    /// leaves the previous bank standing.
    #[test]
    fn the_ram_bank_follows_the_complement_of_ddr_b() {
        let mut m = machine();
        assert_eq!(m.ram_bank, 0, "$F8 at reset: none selected, so bank 0");

        for (ddr_b, bank) in [
            (0x0F, 0),
            (0x17, 1),
            (0xE7, 2),
            (0x67, 3),
            (0xA7, 4),
            (0x27, 5),
        ] {
            m.write(0xE7C9, ddr_b);
            assert_eq!(m.ram_bank, bank, "DDRB ${ddr_b:02X}");
        }

        // $F8 means "none selected": bank 5 stays.
        m.write(0xE7C9, 0x07);
        assert_eq!(m.ram_bank, 5, "an unselected code leaves the bank alone");
    }

    /// Six banks of memory, not one aliased six times.
    #[test]
    fn each_ram_bank_keeps_its_own_bytes() {
        let mut m = machine();
        m.write(0xE7C9, 0x0F); // bank 0
        m.write(0xA000, 0x11);
        m.write(0xE7C9, 0x17); // bank 1
        m.write(0xA000, 0x22);

        assert_eq!(m.read(0xA000), 0x22);
        m.write(0xE7C9, 0x0F);
        assert_eq!(m.read(0xA000), 0x11);
    }

    /// The system PIA drives `FIRQ` and the game PIA drives `IRQ`. Backwards
    /// would be a plausible and very expensive mistake.
    #[test]
    fn the_system_pia_drives_firq_and_the_game_pia_drives_irq() {
        let mut m = machine();
        m.write(0xE7CA, 0x07); // CRA: data selected, rising edge, CA1 enabled
        // The frame's rising edge, reached by running the clock rather than by
        // driving the line: it is the wiring that is under test.
        m.tick(crate::frame::INIT_RISES);

        assert!(m.firq(), "the system PIA is on FIRQ");
        assert!(!m.irq(), "and not on IRQ");

        m.read(0xE7C8); // the handler's acknowledgement
        assert!(!m.firq());

        // Nothing on this machine drives the game PIA's CA1 yet, so the edge
        // is put on the pin by hand: what is under test is where the chip's
        // output goes, not what raises it.
        m.write(0xE7CE, 0x07); // the game PIA's CRA, set up the same way
        m.game_pia.set_ca1(false);
        m.game_pia.set_ca1(true);

        assert!(m.irq(), "the game PIA is on IRQ");
        assert!(!m.firq(), "and not on FIRQ");

        m.read(0xE7CC);
        assert!(!m.irq());
    }

    /// Looking at a machine must not change it. Reading `$E7C8` through the
    /// bus clears the flag; peeking at it must not.
    #[test]
    fn peek_reads_a_pia_without_acknowledging_its_interrupt() {
        let mut m = machine();
        m.write(0xE7CA, 0x07);
        m.tick(crate::frame::INIT_RISES);
        assert!(m.firq());

        assert_eq!(m.peek(0xE7C8), keyboard::IDLE);
        assert!(m.firq(), "peeking is not acknowledging");
        assert_ne!(m.peek(0xE7CA) & 0x80, 0, "and the flag is still visible");

        m.read(0xE7C8);
        assert!(!m.firq());
    }

    /// The game PIA answers, and answers what an unplugged port reads.
    #[test]
    fn the_game_pia_reads_an_idle_joystick() {
        let mut m = machine();
        m.write(0xE7CE, 0x04); // CRA
        m.write(0xE7CF, 0x04); // CRB
        assert_eq!(m.read(0xE7CC), IDLE_JOYSTICK.a);
        assert_eq!(m.read(0xE7CD), IDLE_JOYSTICK.b);
    }
}
