//! Reading a `.k7` cassette image.
//!
//! A `.k7` file is not a recording. It is, in MAME's words, "the stream of
//! bytes returned by the BIOS cassette routine" — the tape already
//! demodulated and de-framed, which is why every Thomson emulator can trade
//! them. Turning that stream back into a signal is [`to7_core::cassette`]'s
//! job; this module's job is to say what the stream *is*, and to refuse one
//! that is broken.
//!
//! # The block, and the ROM that reads it
//!
//! ```text
//! $FF $FF ... $01 $3C <type> <size> <size bytes of data> <checksum>
//! ```
//!
//! The type is `$00` for the block that names a program, `$01` for a block of
//! its data and `$FF` for the one that ends it. MAME's `to7_k7_load` in
//! `src/lib/formats/thom_cas.cpp` reads exactly that, and reads `size + 1`
//! bytes after the header — the data, and then the checksum.
//!
//! **The checksum rule is not MAME's**, because MAME does not check it on a
//! TO7 at all: its loader is deliberately laxist. It was read out of the
//! program that really does check it, BASIC 1.0's block reader at `$3AA7`,
//! disassembled from `basic.m7`:
//!
//! ```text
//! 3ABE: BSR  $3AEE      ; read a byte
//! 3AC0: CMPA #$3C       ; the second marker byte, after a run of $FF and an $01
//! 3AC4: BSR  $3AEE      ; the type
//! 3AC9: BSR  $3AEE      ; the size
//! 3ACE: TFR  A,B        ; B counts the data bytes
//! 3AD0: ADDA $62A9      ; the running sum starts at type + size
//! 3AD8: BSR  $3AEE      ; each data byte
//! 3ADC: ADDA ,S         ; added to the sum
//! 3AE3: BSR  $3AEE      ; the checksum byte
//! 3AE5: SUBA ,S         ; must equal the sum
//! 3AE7: BNE  $3B1A      ; or it is an I/O error
//! ```
//!
//! So **the checksum is the low byte of `type + size + every data byte`**, and
//! it is compared for equality rather than summing to zero — which is the
//! MO5's rule, and the one it would have been tempting to carry over from
//! MAME's `mo5_k5_load`. The two are not the same and this machine uses the
//! one above.
//!
//! # The start block carries the name, and that is the whole directory
//!
//! There is no catalogue on a tape and no way to seek: `CLOAD"NAME"` and
//! `SKIPF"NAME"` read block after block and compare each start block's name
//! with the one asked for. So a parser that returned a flat byte stream would
//! leave nothing to compare against, and [`K7::programs`] exists for that.
//!
//! The layout is the one MAME's loader reads out of a type `$00` block, at
//! the offsets it uses — `memcpy(name, block+4, 8)`, `memcpy(name+9,
//! block+12, 3)`, `t = block[15]`, `u = block[16]`, where `block+4` is the
//! first byte of the data:
//!
//! | data offset | what |
//! |---|---|
//! | 0-7 | the name, eight characters, space-padded |
//! | 8-10 | the extension, three characters |
//! | 11 | the type: `$00` BASIC, `$01` data, `$02` binary |
//! | 12 | the mode: `$00` for a program `SAVE` writes tokenised |
//! | 13-19 | seven more bytes, zero in a tokenised BASIC program |
//!
//! **The block is twenty bytes long**, not the thirteen the named fields
//! fill: that is what BASIC 1.0's `SAVE` writes, read off a recording of it.
//! The same recording settles the mode byte, which MAME's loader labels the
//! other way round: a tokenised program, the ordinary `SAVE"NAME"`, carries
//! `$00`. What the other values mean is not established here, and nothing
//! in this module interprets them.
//!
//! # What is tolerated, and what is not
//!
//! A `.k7` is a dump of a tape, and dumps of real tapes carry the tape's
//! defects. What a real reader would ride over is tolerated, and counted:
//!
//! * **Bytes before the first filler byte or block** are skipped: a dump can
//!   start part-way through whatever preceded the leader. [`K7::leading`]
//!   says how many.
//! * **A filler byte is any byte with at least five bits set** — MAME's rule.
//!   A leader read with a bit wrong still reads as leader; the block marker
//!   `$01` has one bit set and is never taken for filler. On the tape every
//!   filler byte is a true `$FF` again, which is what BASIC's reader needs:
//!   it waits for five consecutive ones. [`K7::irregular_filler`] counts the
//!   filler bytes that were not `$FF` in the file.
//! * **A checksum that does not match is not an error.** The block goes on
//!   the tape exactly as the file has it, checksum byte included, and it is
//!   the machine's own reader that decides — BASIC reports `?IO Error` for
//!   it, as it would for the same tape on the real machine. [`Block::is_intact`]
//!   says which blocks those are.
//!
//! * **A last program with no end block** is kept: a dump can stop part-way
//!   through a program, and the programs before it are whole.
//!   [`File::ended`] says which file that is.
//!
//! What cannot be read as blocks at all is still an error, naming its
//! offset: a marker that is not `$01 $3C`, an unknown block type, a block
//! cut short, and a file with no block.
//!
//! **Trailing bytes after the last end block are tolerated**, because
//! cassette dumps really are careless about them — an image is the end of a
//! tape and a tape has whatever was on it before. They are counted, not
//! interpreted, and [`K7::trailing`] reports how many.

use std::fmt;

use to7_core::Tape;

/// The two bytes that start a block.
///
/// Both MAME's loader and BASIC's reader agree: a run of `$FF`, then `$01`,
/// then `$3C`.
pub const MARKER: [u8; 2] = [0x01, 0x3C];

/// What separates blocks on the tape.
pub const FILLER: u8 = 0xFF;

/// How many filler bytes BASIC's `SAVE` writes in front of each block: ten,
/// in both recordings of it. Twice the five its reader needs.
pub const SAVE_FILLER: usize = 10;

/// How many one-bits of tape go before and after a block that begins or ends
/// a program.
///
/// `K7_FILL_1(1000)`, which MAME's loader emits around type `$00` and type
/// `$FF` blocks and nowhere else. Its comment says why: the motor is cut off
/// between files, and a long run of ones is what lets the reader find the
/// rhythm again when it starts.
pub const SYNC_BITS: usize = 1000;

/// The three block types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `$00`: names a program. Its data is [`Program`].
    Start,
    /// `$01`: a chunk of the program itself.
    Data,
    /// `$FF`: the end of a program.
    End,
}

impl Kind {
    /// The byte on the tape.
    #[must_use]
    pub const fn byte(self) -> u8 {
        match self {
            Self::Start => 0x00,
            Self::Data => 0x01,
            Self::End => 0xFF,
        }
    }

    /// The type this byte denotes, or `None` for the ones MAME's loader
    /// refuses along with it.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0x00 => Some(Self::Start),
            0x01 => Some(Self::Data),
            0xFF => Some(Self::End),
            _ => None,
        }
    }
}

/// One block, as it sits in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    /// The data bytes, `size` of them. The checksum is not among them.
    pub data: Vec<u8>,
    /// The checksum byte that followed them, as the file has it. See
    /// [`Block::is_intact`].
    pub checksum: u8,
    /// How many filler bytes preceded this block in the file. Each goes on
    /// the tape as a `$FF`, whatever the file had.
    ///
    /// Kept because the tape needs them back: MAME's loader re-emits exactly
    /// the filler it skipped, so a tape built from a file is the tape the
    /// file came from.
    pub filler: usize,
    /// Where the block's marker was in the file. For messages.
    pub offset: usize,
}

impl Block {
    /// Whether the checksum byte is the one the contents call for.
    ///
    /// A block that is not intact is still read and still goes on the tape:
    /// see the module documentation.
    #[must_use]
    pub fn is_intact(&self) -> bool {
        self.checksum == self.expected_checksum()
    }

    /// The checksum the block's contents call for.
    ///
    /// BASIC's `$3AD0`: the sum starts at type plus size, and every data byte
    /// is added to it.
    #[must_use]
    pub fn expected_checksum(&self) -> u8 {
        self.data.iter().fold(
            self.kind.byte().wrapping_add(self.data.len() as u8),
            |sum, &byte| sum.wrapping_add(byte),
        )
    }

    /// The block's bytes as the tape carries them: the marker, the type, the
    /// size, the data and the checksum.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.data.len() + 5);
        bytes.extend_from_slice(&MARKER);
        bytes.push(self.kind.byte());
        bytes.push(self.data.len() as u8);
        bytes.extend_from_slice(&self.data);
        bytes.push(self.checksum);
        bytes
    }
}

/// How long a start block's name and extension are.
const NAME_LEN: usize = 8;
const EXTENSION_LEN: usize = 3;
/// The offsets of the type and mode bytes within a start block's data.
const TYPE_OFFSET: usize = NAME_LEN + EXTENSION_LEN;
const MODE_OFFSET: usize = TYPE_OFFSET + 1;

/// What a start block says about the program that follows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// Eight characters, space-padded on the tape and trimmed here.
    pub name: String,
    /// Three characters, trimmed the same way.
    pub extension: String,
    /// `$00` BASIC, `$01` data, `$02` binary. Kept as the byte: a tape may
    /// carry anything, and this is not the place to refuse it.
    pub file_type: u8,
    /// `$00` for a tokenised program, which is what `SAVE"NAME"` writes.
    /// Kept as the byte, like the type; no other value is interpreted.
    pub mode: u8,
}

impl Program {
    /// Reads one out of a start block's data, if it is long enough to hold
    /// one.
    fn from_data(data: &[u8]) -> Option<Self> {
        if data.len() <= MODE_OFFSET {
            return None;
        }
        Some(Self {
            name: text(&data[..NAME_LEN]),
            extension: text(&data[NAME_LEN..TYPE_OFFSET]),
            file_type: data[TYPE_OFFSET],
            mode: data[MODE_OFFSET],
        })
    }
}

/// A field of a start block as text.
///
/// Anything outside printable ASCII becomes `?`, which is what MAME's loader
/// does before printing a name, and trailing spaces go: a name is eight
/// characters on the tape and rarely eight characters long.
fn text(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| {
            if (0x20..0x7F).contains(&b) {
                b as char
            } else {
                '?'
            }
        })
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// One file on a tape: its start block's description, and its data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub program: Program,
    /// The data blocks' contents, joined in order.
    pub data: Vec<u8>,
    /// The offsets of the file's blocks — start, data and end — whose
    /// checksum does not match their contents. BASIC would refuse to load
    /// the file; its data may hold errors.
    pub damaged: Vec<usize>,
    /// Whether the file's end block was read. Only the last file on a tape
    /// can lack one, when the dump stops part-way through it.
    pub ended: bool,
}

/// Everything a `.k7` file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct K7 {
    /// The blocks, in the order the tape carries them.
    pub blocks: Vec<Block>,
    /// How many bytes came before the first filler byte or block, and were
    /// skipped.
    pub leading: usize,
    /// How many filler bytes were not `$FF`, and were taken for filler.
    pub irregular_filler: usize,
    /// How many bytes were left over after the last end block.
    pub trailing: usize,
}

impl K7 {
    /// What each start block names, in tape order.
    ///
    /// This is what a named `LOAD` has to search: there is no directory on a
    /// tape, so the names *are* the catalogue, and their order is the order
    /// the reader will meet them in.
    #[must_use]
    pub fn programs(&self) -> Vec<Program> {
        self.blocks
            .iter()
            .filter(|b| b.kind == Kind::Start)
            .filter_map(|b| Program::from_data(&b.data))
            .collect()
    }

    /// The blocks whose checksum does not match their contents.
    #[must_use]
    pub fn damaged(&self) -> Vec<&Block> {
        self.blocks.iter().filter(|b| !b.is_intact()).collect()
    }

    /// Each file on the tape: what its start block says, and the data of
    /// every data block up to its end block, joined back into the one stream
    /// the writer cut into blocks.
    ///
    /// A data block with no start block before it belongs to no file and is
    /// left out; a file whose end block is missing keeps what was read of it.
    #[must_use]
    pub fn files(&self) -> Vec<File> {
        let mut files = Vec::new();
        let mut open: Option<File> = None;
        for block in &self.blocks {
            match block.kind {
                Kind::Start => {
                    files.extend(open.take());
                    open = Program::from_data(&block.data).map(|program| File {
                        program,
                        data: Vec::new(),
                        damaged: Vec::new(),
                        ended: false,
                    });
                }
                Kind::Data => {
                    if let Some(file) = &mut open {
                        file.data.extend_from_slice(&block.data);
                    }
                }
                Kind::End => {}
            }
            if let Some(file) = &mut open {
                if !block.is_intact() {
                    file.damaged.push(block.offset);
                }
            }
            if block.kind == Kind::End {
                if let Some(file) = &mut open {
                    file.ended = true;
                }
                files.extend(open.take());
            }
        }
        files.extend(open);
        files
    }

    /// The tape this file describes.
    ///
    /// The filler policy is MAME's `to7_k7_load`, transcribed: the `$FF`
    /// bytes that separated the blocks in the file go back between them, and
    /// a block that begins or ends a program is wrapped in [`SYNC_BITS`] of
    /// ones on both sides.
    #[must_use]
    pub fn tape(&self) -> Tape {
        let mut tape = Tape::new();
        for block in &self.blocks {
            let wrapped = matches!(block.kind, Kind::Start | Kind::End);
            if wrapped {
                tape.push_sync(SYNC_BITS);
            }
            for _ in 0..block.filler {
                tape.push_byte(FILLER);
            }
            tape.push_bytes(&block.bytes());
            if wrapped {
                tape.push_sync(SYNC_BITS);
            }
        }
        tape
    }
}

/// Why a `.k7` file was refused.
///
/// Every one of these names where in the file it went wrong. The path is not
/// among them: it belongs to whoever opened the file, the same division
/// [`crate::cartridge`] makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum K7Error {
    /// Nothing in the file, or nothing but filler.
    Empty,
    /// The bytes at this offset are not a block header.
    NotABlock { offset: usize, found: [u8; 2] },
    /// A type byte that is none of the three.
    UnknownKind { offset: usize, found: u8 },
    /// The file ends inside a block.
    Truncated {
        offset: usize,
        wanted: usize,
        found: usize,
    },
}

impl fmt::Display for K7Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "no blocks: an empty cassette image"),
            Self::NotABlock { offset, found } => write!(
                f,
                "offset ${offset:04X}: expected the block marker $01 $3C, found ${:02X} ${:02X}",
                found[0], found[1]
            ),
            Self::UnknownKind { offset, found } => write!(
                f,
                "offset ${offset:04X}: ${found:02X} is not a block type ($00 start, $01 data, $FF end)"
            ),
            Self::Truncated {
                offset,
                wanted,
                found,
            } => write!(
                f,
                "offset ${offset:04X}: the block wants {wanted} bytes and the file has {found} left"
            ),
        }
    }
}

impl std::error::Error for K7Error {}

/// One block's bytes, checksum and all.
///
/// The inverse of what [`parse`] checks, and it exists so that a synthetic
/// image — the only kind this repository may hold — is built from the format
/// rather than typed out in hex. The checksum arithmetic is written here once
/// and read back there once, in opposite directions.
///
/// # Panics
///
/// If `data` is longer than 255 bytes: the size field is one byte, and a
/// longer block would be written with a size that lies about it.
#[must_use]
pub fn block_bytes(kind: Kind, data: &[u8]) -> Vec<u8> {
    assert!(
        data.len() <= MAX_BLOCK_DATA,
        "a block holds at most 255 bytes of data, not {}",
        data.len()
    );
    let mut bytes = Vec::with_capacity(data.len() + 5);
    bytes.extend_from_slice(&MARKER);
    bytes.push(kind.byte());
    bytes.push(data.len() as u8);
    bytes.extend_from_slice(data);
    bytes.push(
        data.iter()
            .fold(kind.byte().wrapping_add(data.len() as u8), |sum, &b| {
                sum.wrapping_add(b)
            }),
    );
    bytes
}

/// How many data bytes a start block carries: the named fields, then seven
/// bytes that are zero in a tokenised BASIC program. BASIC 1.0's `SAVE`
/// writes twenty.
pub const START_BLOCK_LEN: usize = 20;

/// A start block's data, as `SAVE` lays it out: the name and extension
/// padded to their field widths, the type, the mode, and zeros to
/// [`START_BLOCK_LEN`].
///
/// A name longer than its field is cut to it, because that is what the tape
/// does — there is nowhere for the ninth character to go.
#[must_use]
pub fn start_block_data(name: &str, extension: &str, file_type: u8, mode: u8) -> Vec<u8> {
    let mut data = format!("{name:<NAME_LEN$.NAME_LEN$}{extension:<EXTENSION_LEN$.EXTENSION_LEN$}")
        .into_bytes();
    data.push(file_type);
    data.push(mode);
    data.resize(START_BLOCK_LEN, 0x00);
    data
}

/// The most data a block can carry: its size field is one byte.
pub const MAX_BLOCK_DATA: usize = 255;

/// The data blocks that carry a tokenised BASIC program, as `SAVE` writes
/// them.
///
/// The program goes on tape as one stream — `$FF`, the program's length most
/// significant byte first, then the program — cut into blocks of
/// [`MAX_BLOCK_DATA`] bytes, the last one shorter. Only the first block has
/// the header; the others continue the stream where the previous one
/// stopped. Read off two recordings of `SAVE`: a 23-byte program in one
/// block of 26, and a 390-byte one in a block of 255 and a block of 138.
///
/// `LOAD` copies the program verbatim to where BASIC keeps it. The links
/// inside a tokenised program are absolute addresses, so `program` must
/// already be laid out for that place.
///
/// It belongs in [`basic`](crate::basic), next to `SAVE`, the way the binary
/// stream lives in [`binary`](crate::binary): it was written here before
/// either existed, and should move there in a change of its own.
///
/// # Panics
///
/// If the program is 64 KB or more, which its length field cannot hold.
#[must_use]
pub fn basic_program_blocks(program: &[u8]) -> Vec<Vec<u8>> {
    let len = u16::try_from(program.len()).expect("a program shorter than 64 KB");
    let mut stream = vec![0xFF];
    stream.extend(len.to_be_bytes());
    stream.extend_from_slice(program);
    chunk_stream(&stream)
}

/// A file's stream cut into the data of the blocks that carry it: pieces of
/// [`MAX_BLOCK_DATA`] bytes, the last one shorter.
///
/// It knows nothing of what the stream holds. What goes into it — a BASIC
/// program's header or a binary file's segments — is the caller's, and a
/// piece may end in the middle of a field: the reader joins the blocks back
/// into the stream before it reads anything out of it.
#[must_use]
pub fn chunk_stream(stream: &[u8]) -> Vec<Vec<u8>> {
    stream.chunks(MAX_BLOCK_DATA).map(<[u8]>::to_vec).collect()
}

/// Whether a byte between blocks is taken for filler: at least five of its
/// bits set, the rule MAME's loader uses.
///
/// A leader read with one or two bits wrong is still leader. The block
/// marker's `$01` has one bit set, so it is never mistaken for one.
#[must_use]
pub const fn is_filler(byte: u8) -> bool {
    byte.count_ones() >= 5
}

/// Whether `bytes` opens with something that claims to be a block.
///
/// Only used to decide where a file stops: after the last end block, bytes
/// that do not claim to be a block are the rest of the tape rather than an
/// error, and bytes that do are the next program.
fn starts_a_block(bytes: &[u8]) -> bool {
    bytes.len() >= 5 && bytes[..2] == MARKER && Kind::from_byte(bytes[2]).is_some()
}

/// Reads a `.k7` image.
///
/// # Errors
///
/// [`K7Error`], which names the offset it stopped at and why. A file is
/// either wholly accepted or refused: nothing here returns the blocks it
/// managed to read before giving up, because a half-read tape is a tape that
/// will fail somewhere unpredictable instead of here.
pub fn parse(bytes: &[u8]) -> Result<K7, K7Error> {
    let mut blocks: Vec<Block> = Vec::new();
    // What comes before the first filler byte or block is not part of the
    // tape.
    let Some(leading) =
        (0..bytes.len()).find(|&i| is_filler(bytes[i]) || starts_a_block(&bytes[i..]))
    else {
        return Err(K7Error::Empty);
    };
    let mut pos = leading;
    let mut irregular_filler = 0;

    loop {
        let filler_start = pos;
        while pos < bytes.len() && is_filler(bytes[pos]) {
            if bytes[pos] != FILLER {
                irregular_filler += 1;
            }
            pos += 1;
        }
        let filler = pos - filler_start;
        if pos >= bytes.len() {
            break;
        }
        // Past the last end block, whatever is left is the rest of the tape
        // and not this file's business — unless it is another block, because
        // a tape with several programs on it is the normal case.
        if blocks.last().is_some_and(|b| b.kind == Kind::End) && !starts_a_block(&bytes[pos..]) {
            break;
        }

        let offset = pos;
        let remaining = bytes.len() - pos;
        if remaining < 4 {
            return Err(K7Error::Truncated {
                offset,
                wanted: 4,
                found: remaining,
            });
        }
        if bytes[pos..pos + 2] != MARKER {
            return Err(K7Error::NotABlock {
                offset,
                found: [bytes[pos], bytes[pos + 1]],
            });
        }
        let Some(kind) = Kind::from_byte(bytes[pos + 2]) else {
            return Err(K7Error::UnknownKind {
                offset,
                found: bytes[pos + 2],
            });
        };
        let size = bytes[pos + 3] as usize;
        // The header, the data, and the checksum byte after it.
        let wanted = 4 + size + 1;
        if remaining < wanted {
            return Err(K7Error::Truncated {
                offset,
                wanted,
                found: remaining,
            });
        }
        let data = bytes[pos + 4..pos + 4 + size].to_vec();
        let checksum = bytes[pos + 4 + size];
        pos += wanted;

        blocks.push(Block {
            kind,
            data,
            checksum,
            filler,
            offset,
        });
    }

    if blocks.is_empty() {
        return Err(K7Error::Empty);
    }
    Ok(K7 {
        blocks,
        leading,
        irregular_filler,
        trailing: bytes.len() - pos,
    })
}

/// Reads a `.k7` image off disk.
///
/// The parsing is [`parse`]'s and the checks are the same; the one thing this
/// adds is that the path is in the message, which is where
/// [`crate::cartridge::Image::load`] puts it too.
///
/// # Errors
///
/// If the file cannot be read, or is not a legal cassette image.
pub fn load(path: &std::path::Path) -> Result<K7, Box<dyn std::error::Error>> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&bytes).map_err(|e| format!("{}: {e}", path.display()).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::{block_bytes as block, start_block_data as named};

    /// Each file gathers its own data blocks, in order, and a tape with two
    /// programs gives two files.
    #[test]
    fn each_file_gathers_its_own_data_blocks() {
        let mut file = program("FIRST", &[0x01, 0x02]);
        // A second data block for the first program, before its end block.
        let end = file.len() - 5;
        let mut extra = vec![FILLER; 4];
        extra.extend(block(Kind::Data, &[0x03]));
        file.splice(end..end, extra);
        file.extend(program("SECOND", &[0x04]));

        let files = parse(&file).expect("well-formed").files();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].program.name, "FIRST");
        assert_eq!(files[0].data, [0x01, 0x02, 0x03]);
        assert_eq!(files[1].program.name, "SECOND");
        assert_eq!(files[1].data, [0x04]);
    }

    /// A short program is one block: the header and the program.
    #[test]
    fn a_short_program_is_one_block_with_its_header() {
        let blocks = basic_program_blocks(&[0xAA; 23]);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0][..3], [0xFF, 0x00, 0x17]);
        assert_eq!(blocks[0].len(), 26);
    }

    /// A long one is the same stream cut into blocks of 255, and only the
    /// first carries the header — the split `SAVE` made of a 390-byte
    /// program.
    #[test]
    fn a_long_program_is_cut_into_blocks_of_255_with_one_header() {
        let program: Vec<u8> = (0..390u32).map(|i| i as u8).collect();
        let blocks = basic_program_blocks(&program);
        assert_eq!(blocks.iter().map(Vec::len).collect::<Vec<_>>(), [255, 138]);
        assert_eq!(blocks[0][..3], [0xFF, 0x01, 0x86]);
        assert_eq!(
            blocks[1][0], program[252],
            "the second block continues the stream"
        );
        assert_eq!(blocks.concat()[3..], program[..]);
    }

    /// One whole program: its start block, one block of data, and its end.
    fn program(name: &str, payload: &[u8]) -> Vec<u8> {
        let mut file = vec![FILLER; 10];
        file.extend(block(Kind::Start, &named(name, "BAS", 0x00, 0xFF)));
        file.extend(vec![FILLER; 4]);
        file.extend(block(Kind::Data, payload));
        file.extend(vec![FILLER; 4]);
        file.extend(block(Kind::End, &[]));
        file
    }

    #[test]
    fn a_well_formed_file_round_trips_to_the_bytes_it_carries() {
        let payload = [0x10, 0x20, 0x30, 0x40];
        let k7 = parse(&program("HELLO", &payload)).expect("a well-formed file");

        assert_eq!(k7.blocks.len(), 3);
        assert_eq!(k7.blocks[0].kind, Kind::Start);
        assert_eq!(k7.blocks[1].kind, Kind::Data);
        assert_eq!(k7.blocks[1].data, payload);
        assert_eq!(k7.blocks[2].kind, Kind::End);
        assert_eq!(k7.trailing, 0);
        // The filler that separated them is kept, because the tape wants it
        // back.
        assert_eq!(k7.blocks[0].filler, 10);
        assert_eq!(k7.blocks[1].filler, 4);
    }

    /// The checksum is BASIC's, not the MO5's: the byte equals the sum of the
    /// type, the size and the data, rather than making the whole block sum to
    /// zero.
    #[test]
    fn the_checksum_is_the_type_plus_the_size_plus_the_data() {
        let data = [0x01, 0x02, 0x03];
        let bytes = block(Kind::Data, &data);
        let parsed = parse(&[bytes.clone(), block(Kind::End, &[])].concat()).expect("well-formed");

        let expected = 0x01u8
            .wrapping_add(3)
            .wrapping_add(0x01)
            .wrapping_add(0x02)
            .wrapping_add(0x03);
        assert_eq!(parsed.blocks[0].checksum, expected);
        assert_eq!(*bytes.last().unwrap(), expected);
    }

    /// A checksum that does not match is reported, not refused: the block is
    /// read, and goes on the tape with the file's own checksum byte, for the
    /// machine's reader to judge.
    #[test]
    fn a_bad_checksum_is_reported_and_kept_for_the_machine_to_judge() {
        let mut file = program("HELLO", &[0x10, 0x20]);
        // The data block's checksum: the end block and its filler follow it.
        let at = file.len() - 5 - 4 - 1;
        file[at] ^= 0xFF;

        let k7 = parse(&file).expect("a damaged block is not an error");
        let damaged = k7.damaged();
        assert_eq!(damaged.len(), 1);
        assert_eq!(damaged[0].kind, Kind::Data);
        assert_eq!(damaged[0].checksum, damaged[0].expected_checksum() ^ 0xFF);
        assert_eq!(k7.files()[0].damaged, [damaged[0].offset]);

        // On the tape the block carries the file's checksum byte, unchanged.
        let bytes = tape_bytes(&k7.tape());
        let block = damaged[0].bytes();
        assert!(
            bytes.windows(block.len()).any(|w| w == block.as_slice()),
            "the damaged block goes on the tape as the file has it"
        );
    }

    /// The bytes a tape carries, read back bit by bit: every framed byte in
    /// order, the synchronisation runs left out.
    fn tape_bytes(tape: &to7_core::Tape) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut i = 0;
        while i < tape.bits() {
            if tape.bit(i) == Some(false) {
                let mut byte = 0u8;
                for bit in 0..8 {
                    if tape.bit(i + 1 + bit) == Some(true) {
                        byte |= 1 << bit;
                    }
                }
                bytes.push(byte);
                i += to7_core::cassette::BITS_PER_BYTE;
            } else {
                i += 1;
            }
        }
        bytes
    }

    /// Bytes before the leader are skipped and counted; a filler byte with a
    /// bit or two wrong is still filler, counted, and goes on the tape as a
    /// true `$FF` — the defects of a real dump, where every run of leader
    /// began with `$DC`.
    #[test]
    fn a_dumps_leading_junk_and_imperfect_filler_are_tolerated_and_counted() {
        let blocks = [
            block(Kind::Start, &named("HELLO", "BAS", 0, 0)),
            block(Kind::Data, &[0x10, 0x20]),
            block(Kind::End, &[]),
        ];
        let mut clean = Vec::new();
        let mut dump = vec![0x12, 0x34];
        for b in &blocks {
            clean.extend([FILLER; 10]);
            clean.extend(b);
            dump.push(0xDC);
            dump.extend([FILLER; 9]);
            dump.extend(b);
        }

        let k7 = parse(&dump).expect("a dump's noise is not an error");
        assert_eq!(k7.leading, 2);
        assert_eq!(k7.irregular_filler, 3);
        assert_eq!(k7.blocks.len(), 3);
        assert!(k7.damaged().is_empty());

        // On the tape, the dump is the clean file: the $DC are $FF again.
        assert_eq!(k7.tape(), parse(&clean).unwrap().tape());
    }

    /// Five bits set is filler; four is not, and neither is the marker.
    #[test]
    fn filler_is_any_byte_with_five_bits_set() {
        assert!(is_filler(0xFF));
        assert!(is_filler(0xDC));
        assert!(is_filler(0x1F));
        assert!(!is_filler(0x0F));
        assert!(!is_filler(MARKER[0]));
        assert!(!is_filler(MARKER[1]));
    }

    #[test]
    fn a_truncated_block_is_refused() {
        let mut file = program("HELLO", &[0x10, 0x20, 0x30]);
        file.truncate(file.len() - 12);

        assert!(matches!(parse(&file), Err(K7Error::Truncated { .. })));
    }

    /// A dump that stops part-way through its last program is read: the
    /// file is there, marked as not ended, and the programs before it whole.
    #[test]
    fn a_last_program_with_no_end_block_is_kept_and_marked() {
        let mut file = program("FIRST", &[0x01]);
        file.extend(vec![FILLER; 8]);
        file.extend(block(Kind::Start, &named("CUT", "BAS", 0, 0)));
        file.extend(block(Kind::Data, &[0x42]));

        let files = parse(&file)
            .expect("a missing end block is not an error")
            .files();
        assert_eq!(files.len(), 2);
        assert!(files[0].ended);
        assert_eq!(files[1].program.name, "CUT");
        assert!(!files[1].ended);
        assert_eq!(files[1].data, [0x42]);
    }

    #[test]
    fn a_block_that_is_not_one_is_refused_by_its_marker_or_its_type() {
        let mut file = program("HELLO", &[0x42]);
        file[10] = 0x02;
        assert!(matches!(parse(&file), Err(K7Error::NotABlock { .. })));

        let mut file = program("HELLO", &[0x42]);
        file[12] = 0x7F;
        assert!(matches!(parse(&file), Err(K7Error::UnknownKind { .. })));
    }

    #[test]
    fn an_empty_file_and_a_file_of_nothing_but_filler_are_both_refused() {
        assert_eq!(parse(&[]), Err(K7Error::Empty));
        assert_eq!(parse(&[FILLER; 32]), Err(K7Error::Empty));
    }

    /// The names are the only catalogue a tape has, and they come back in the
    /// order a reader would meet them.
    #[test]
    fn every_start_block_gives_up_its_name_and_type_in_order() {
        let mut file = program("FIRST", &[0x01]);
        file.extend(program("SECOND", &[0x02]));
        file.extend(program("THIRD", &[0x03]));

        let programs = parse(&file).expect("well-formed").programs();
        let names: Vec<&str> = programs.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["FIRST", "SECOND", "THIRD"]);
        assert!(programs.iter().all(|p| p.extension == "BAS"));
        assert!(
            programs
                .iter()
                .all(|p| p.file_type == 0x00 && p.mode == 0xFF)
        );
    }

    /// A name is eight characters on the tape whatever its length, and the
    /// padding is not part of it.
    #[test]
    fn a_short_name_comes_back_without_its_padding() {
        let mut file = vec![FILLER; 8];
        file.extend(block(Kind::Start, &named("A", "B", 0x02, 0x00)));
        file.extend(block(Kind::End, &[]));

        let programs = parse(&file).expect("well-formed").programs();
        assert_eq!(programs.len(), 1);
        assert_eq!(programs[0].name, "A");
        assert_eq!(programs[0].extension, "B");
        assert_eq!(programs[0].file_type, 0x02);
    }

    /// Trailing junk is what a real dump has and what a real reader never
    /// reaches: the end block came first.
    #[test]
    fn trailing_junk_after_the_last_end_block_is_counted_and_ignored() {
        let mut file = program("HELLO", &[0x42]);
        file.extend([0xFF, 0xFF, 0x00, 0x12, 0x34]);

        let k7 = parse(&file).expect("the junk is past the end");
        assert_eq!(k7.blocks.len(), 3);
        assert_eq!(k7.trailing, 3, "the two fillers are not junk, the rest is");
    }

    /// The tape a file describes: the blocks in order, the filler back where
    /// it was, and a synchronisation run around the two blocks that need one.
    #[test]
    fn the_tape_carries_the_blocks_with_their_filler_and_their_sync_runs() {
        let k7 = parse(&program("HELLO", &[0x42])).expect("well-formed");
        let tape = k7.tape();

        let bytes: usize = k7.blocks.iter().map(|b| b.filler + b.bytes().len()).sum();
        let syncs = 2 * 2 * SYNC_BITS; // the start block and the end block
        assert_eq!(
            tape.bits(),
            bytes * to7_core::cassette::BITS_PER_BYTE + syncs
        );

        // The tape opens with the start block's synchronisation run.
        assert!((0..SYNC_BITS).all(|i| tape.bit(i) == Some(true)));
    }
}
