//! The bus as seen by the CPU.

/// What the 6809 can do with the outside world: read and write a byte.
///
/// `read` takes `&mut self`, and that is not an oversight. On a real TO7/70,
/// reading a PIA register acknowledges an interrupt: a read *does* have side
/// effects, and the type ought to say so.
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
}

/// 64 KB of RAM without a single peripheral.
///
/// This is the test bus: it exercises the CPU without knowing anything about
/// the TO7/70. No production code should use it.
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
