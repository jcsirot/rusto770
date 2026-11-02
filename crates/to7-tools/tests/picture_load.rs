//! A picture drawn on the real machine, from a tape this crate wrote.
//!
//! Boots the machine with the BASIC
//! cartridge, puts the tape in the reader, types `LOADM`, waits for the tape
//! to go by, types `EXEC` at the loader's address, and then reads video RAM
//! and compares it with the pages the encoder produced.
//!
//! `LOADM` with no name takes the next file on the tape; `EXEC` then runs the
//! loader. The load is about 225 million cycles. Design notes are in
//! `docs/to7-tools.md`.

mod common;

use common::at_the_prompt;
use to7_files::k7;
use to7_tools::img_to_k7;

/// Long enough for the whole tape: the load takes about 225 million cycles,
/// and this leaves room for the leader and the prompt.
const TAPE_CYCLES: u64 = 280_000_000;

/// A picture whose every group of eight pixels differs from its neighbours,
/// so that a page copied to the wrong place, or one byte out, shows.
///
/// The colours are the palette's own, so the encoder reproduces the picture
/// exactly.
fn picture() -> Vec<[u8; 3]> {
    let palette = to7_core::video::palette();
    let mut pixels = Vec::with_capacity(to7_core::video::WIDTH * to7_core::video::HEIGHT);
    for group in 0..to7_core::video::SCANNED_PER_PAGE {
        let foreground = palette[group % 16];
        let background = palette[(group / 7) % 16];
        let pattern = (group * 37) as u8;
        for bit in 0..8 {
            pixels.push(if pattern & (0x80 >> bit) != 0 {
                foreground
            } else {
                background
            });
        }
    }
    pixels
}

/// The payoff: a tape `img-to-k7` wrote, read by `LOADM` and run by `EXEC`,
/// puts the encoder's own two pages in video RAM.
#[test]
fn a_tape_we_wrote_draws_its_picture_on_the_machine() {
    let pages = img_to_k7::encode_picture(&picture());
    let image = img_to_k7::tape("PICTURE", &pages);
    let tape = k7::parse(&image)
        .expect("the tape this test writes is a legal image")
        .tape();

    let Some(mut session) = at_the_prompt(tape) else {
        return;
    };

    // LOADM, with no name: the next file on the tape.
    session.type_text("LOADM\n");
    session.run(TAPE_CYCLES);
    // RAM is $FF at power-on, so this says the tape arrived at all.
    assert_ne!(
        session.system.bus().peek(img_to_k7::LOAD),
        0xFF,
        "nothing was loaded at ${:04X}",
        img_to_k7::LOAD
    );

    // In decimal.
    session.type_text(&format!("EXEC {}\n", img_to_k7::LOAD));
    session.run(5_000_000);

    let video = session.system.bus().video_ram();
    let (forme, couleur) = video.split_at(video.len() / 2);
    assert_eq!(
        &forme[..pages.forme.len()],
        &pages.forme[..],
        "the forme page the loader copied"
    );
    assert_eq!(
        &couleur[..pages.couleur.len()],
        &pages.couleur[..],
        "the couleur page the loader copied"
    );
}
