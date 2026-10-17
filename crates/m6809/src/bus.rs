//! The bus as seen by the CPU.

/// What the 6809 can do with the outside world: read and write a byte, and
/// look at its three interrupt lines.
///
/// `read` takes `&mut self`: a read may have side effects, such as a
/// peripheral register acknowledging an interrupt.
///
/// [`nmi`][Bus::nmi], [`irq`][Bus::irq] and [`firq`][Bus::firq] report the
/// level of each interrupt line at the moment [`Cpu::step`][crate::Cpu::step]
/// samples it. Their defaults report no line asserted.
///
/// See `docs/m6809.md` for the reasoning behind both.
pub trait Bus {
    /// Reads a byte at `addr`.
    fn read(&mut self, addr: u16) -> u8;

    /// Writes `value` at `addr`.
    fn write(&mut self, addr: u16, value: u8);

    /// Reads a big-endian 16-bit word. The 6809 is big-endian everywhere.
    ///
    /// The address increment wraps at 16 bits, like the address counter of the
    /// real CPU: reading a word at `$FFFF` reads `$FFFF` then `$0000`.
    fn read_u16(&mut self, addr: u16) -> u16 {
        let hi = self.read(addr);
        let lo = self.read(addr.wrapping_add(1));
        u16::from_be_bytes([hi, lo])
    }

    /// Writes a big-endian 16-bit word.
    fn write_u16(&mut self, addr: u16, value: u16) {
        let [hi, lo] = value.to_be_bytes();
        self.write(addr, hi);
        self.write(addr.wrapping_add(1), lo);
    }

    /// Whether the `NMI` line is asserted right now.
    ///
    /// `true` means asserted, whatever the polarity of the real pin.
    ///
    /// `NMI` is edge-triggered: the CPU fires on the transition from
    /// unasserted to asserted, not on the level. A source that holds the line
    /// fires once.
    fn nmi(&self) -> bool {
        false
    }

    /// Whether the `IRQ` line is asserted right now.
    ///
    /// Level-triggered: while it is asserted and `I` is clear, the CPU keeps
    /// taking the interrupt. Dropping it is the peripheral's job, usually when
    /// the handler reads one of its registers — which is what
    /// [`Bus::read`]'s `&mut self` is for.
    fn irq(&self) -> bool {
        false
    }

    /// Whether the `FIRQ` line is asserted right now.
    ///
    /// Level-triggered, like [`Bus::irq`], and masked by `F` rather than `I`.
    fn firq(&self) -> bool {
        false
    }
}

/// 64 KB of RAM without a single peripheral.
///
/// A test bus: reads and writes go straight to memory, and no interrupt line
/// is ever asserted.
#[cfg(feature = "std")]
#[derive(Clone)]
pub struct FlatBus {
    mem: Vec<u8>,
}

#[cfg(feature = "std")]
impl core::fmt::Debug for FlatBus {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FlatBus").field("mem", &"[64 KB]").finish()
    }
}

#[cfg(feature = "std")]
impl Default for FlatBus {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "std")]
impl FlatBus {
    /// A 64 KB memory, entirely zeroed.
    #[must_use]
    pub fn new() -> Self {
        Self {
            mem: vec![0; 0x1_0000],
        }
    }

    /// Loads `bytes` starting at `addr`, wrapping at 16 bits.
    pub fn load(&mut self, addr: u16, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            let a = addr.wrapping_add(i as u16);
            self.mem[a as usize] = *b;
        }
    }
}

#[cfg(feature = "std")]
impl Bus for FlatBus {
    fn read(&mut self, addr: u16) -> u8 {
        self.mem[addr as usize]
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.mem[addr as usize] = value;
    }
}
