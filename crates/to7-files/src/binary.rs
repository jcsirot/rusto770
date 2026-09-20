//! Writing a binary file to a `.k7`, as `SAVEM"NAME",start,end,exec` would.

/// The file type a start block gives a binary file. `LOADM` refuses any
/// other with `?FM Error`.
pub const BINARY_FILE: u8 = 0x02;

/// The `.k7` that `SAVEM` writes for `data` loaded at `start` and run from
/// `exec`.
#[must_use]
pub fn save(name: &str, start: u16, data: &[u8], exec: u16) -> Vec<u8> {
    use crate::k7::{self, Kind};

    let mut blocks = vec![(
        Kind::Start,
        k7::start_block_data(name, "BIN", BINARY_FILE, 0x00),
    )];
    blocks.extend(
        binary_blocks(data, start, exec)
            .into_iter()
            .map(|data| (Kind::Data, data)),
    );
    blocks.push((Kind::End, Vec::new()));

    let mut image = Vec::new();
    for (kind, data) in blocks {
        image.extend([k7::FILLER; k7::SAVE_FILLER]);
        image.extend(k7::block_bytes(kind, &data));
    }
    image
}

/// The data blocks that carry a binary file, as `SAVEM` writes them.
///
/// The stream is one segment and an end record:
///
/// ```text
/// $00  length (2)  start (2)  data…     a segment
/// $FF  $00 $00     exec (2)             no more segments; run from `exec`
/// ```
///
/// Two-byte fields go most significant byte first. Read out of BASIC 1.0's
/// `SAVEM`, at `$2D68` in the cartridge, and checked against its `LOADM`, at
/// `$2F8A`, which reads a mark, a length and an address for as long as the
/// mark is `$00`. `SAVEM` only ever writes one segment, and so does this.
///
/// # Panics
///
/// If `data` is 64 KB or more, which the length field cannot hold and the
/// address space could not take anyway.
#[must_use]
fn binary_blocks(data: &[u8], start: u16, exec: u16) -> Vec<Vec<u8>> {
    let len = u16::try_from(data.len()).expect("some data shorter than 64 KB");
    let mut stream = vec![0x00];
    stream.extend(len.to_be_bytes());
    stream.extend(start.to_be_bytes());
    stream.extend_from_slice(data);
    stream.extend([0xFF, 0x00, 0x00]);
    stream.extend(exec.to_be_bytes());
    crate::k7::chunk_stream(&stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k7::{self, Kind};

    #[test]
    fn the_start_block_names_a_binary_file() {
        let image = save("SCREEN", 0x8000, &[0x12, 0x34, 0x56], 0x8001);
        let tape = k7::parse(&image).unwrap();

        let program = &tape.programs()[0];
        assert_eq!(program.name, "SCREEN");
        assert_eq!(program.extension, "BIN");
        assert_eq!(program.file_type, 0x02, "LOADM refuses any other type");
        assert_eq!(program.mode, 0x00, "LOADM refuses any other mode");
    }

    #[test]
    fn the_stream_is_one_segment_then_the_exec_address() {
        let image = save("SCREEN", 0x8000, &[0x12, 0x34, 0x56], 0x8001);
        let tape = k7::parse(&image).unwrap();

        assert_eq!(
            tape.files()[0].data,
            [
                0x00, // a segment follows
                0x00, 0x03, // three bytes of it
                0x80, 0x00, // loaded at $8000
                0x12, 0x34, 0x56, // the bytes
                0xFF, // no more segments
                0x00, 0x00, // always zero
                0x80, 0x01, // run from $8001
            ]
        );
    }

    #[test]
    fn two_byte_fields_go_most_significant_byte_first() {
        let data = vec![0xAA; 0x0102];
        let image = save("SCREEN", 0x1234, &data, 0x5678);
        let stream = &k7::parse(&image).unwrap().files()[0].data;

        assert_eq!(stream[1..3], [0x01, 0x02], "the length");
        assert_eq!(stream[3..5], [0x12, 0x34], "the load address");
        assert_eq!(stream[stream.len() - 2..], [0x56, 0x78], "the exec address");
    }

    #[test]
    fn a_long_stream_is_cut_into_full_blocks_and_a_shorter_last_one() {
        let data = vec![0xAA; 16_000];
        let image = save("SCREEN", 0x8000, &data, 0x8000);
        let tape = k7::parse(&image).unwrap();

        let sizes: Vec<usize> = tape
            .blocks
            .iter()
            .filter(|block| block.kind == Kind::Data)
            .map(|block| block.data.len())
            .collect();
        let (last, full) = sizes.split_last().unwrap();

        assert!(
            full.iter().all(|&size| size == k7::MAX_BLOCK_DATA),
            "{sizes:?}"
        );
        assert!(*last <= k7::MAX_BLOCK_DATA, "{sizes:?}");
        assert_eq!(sizes.iter().sum::<usize>(), 5 + 16_000 + 5);
    }

    #[test]
    fn the_tape_is_whole_as_basic_would_read_it() {
        let data = vec![0xAA; 16_000];
        let image = save("SCREEN", 0x8000, &data, 0x8000);
        let tape = k7::parse(&image).unwrap();

        assert!(tape.damaged().is_empty(), "every checksum matches");
        assert_eq!(tape.files().len(), 1);
        assert!(tape.files()[0].ended, "the file has its end block");
        assert_eq!(tape.blocks.first().unwrap().kind, Kind::Start);
        assert_eq!(tape.blocks.last().unwrap().kind, Kind::End);
        for block in &tape.blocks {
            assert_eq!(block.filler, k7::SAVE_FILLER, "at {}", block.offset);
        }
    }
}
