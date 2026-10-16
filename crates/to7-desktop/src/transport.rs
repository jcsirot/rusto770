//! The cassette deck, as the host sees it.
//!
//! Everything here is arithmetic or bookkeeping about *the frontend's* copy of
//! a tape: which `.k7` is loaded, how far the head has got through it, what
//! the window should be called, and which menu entries make sense. None of it
//! is machine behaviour — the motor, the head and the demodulator are
//! [`to7_core::cassette`]'s and are only ever *read* from here.
//!
//! It lives in the library rather than in `main.rs` for the reason the crate
//! docs give: this is the part that can be tested without a window, and a file
//! dialog and a native menu are the part that cannot.
//!
//! # What the progress actually measures
//!
//! [`percent`] is **how much of the tape has run past the head**, and that is
//! not the same thing as how much of a program has loaded. The motor also
//! turns over the synchronisation leaders between blocks, and over every other
//! file on the tape that `LOAD` skips on its way to the one it was asked for.
//! On a tape carrying three programs, finishing the first leaves the fraction
//! around a third. Nothing in [`to7_core::cassette::Cassette`] says which
//! program the head is under, and inventing a tracker there to make this
//! prettier is a different milestone's decision — so the number is reported
//! for what it is, and [`title`] labels it `tape` rather than `loading`.

use std::fmt::Write as _;

use to7_core::Machine;
use to7_core::cassette::Tape;
use to7_files::K7;

/// The window's name with nothing in the reader.
pub const TITLE: &str = "rusto770 – TO7/70 Emulator";

/// How much of the tape has run past the head, in whole percent.
///
/// Integer arithmetic all the way, and deliberately: a tape is tens of
/// millions of cycles long, which is past the 24 bits of an `f32`'s mantissa,
/// so the obvious `position as f32 / duration as f32` would lose digits on
/// exactly the tapes this is for. Rounded to the nearest percent rather than
/// truncated, so a head one cycle short of the end reads 100 and not 99.
///
/// An empty tape is 0 rather than a division by zero, and a head at or past the
/// end is 100: `position_cycles` and `duration_cycles` each round down
/// separately, so the two can cross without the tape having run out.
#[must_use]
pub const fn percent(position_cycles: u64, duration_cycles: u64) -> u8 {
    if duration_cycles == 0 {
        return 0;
    }
    if position_cycles >= duration_cycles {
        return 100;
    }
    // `position` is below `duration` here, and a tape long enough for
    // `duration * 100` to overflow a `u64` would last six million years.
    ((position_cycles * 100 + duration_cycles / 2) / duration_cycles) as u8
}

/// What to call the window.
///
/// `name` is what [`Deck::label`] found, and `progress` is [`percent`] only
/// while the motor is turning — a stopped deck says what is in it and nothing
/// more, because a percentage frozen at 37 % looks like a machine that has
/// hung.
#[must_use]
pub fn title(name: Option<&str>, progress: Option<u8>) -> String {
    let mut title = String::from(TITLE);
    match (name, progress) {
        (None, None) => return title,
        (Some(name), _) => {
            title.push_str(" — ");
            title.push_str(name);
        }
        // A tape is turning and its name is not known: see `Deck::label`.
        (None, Some(_)) => title.push_str(" — cassette"),
    }
    if let Some(percent) = progress {
        // `tape`, not `loading`: see the module docs for the difference.
        // Into the title itself rather than through a second `String`;
        // writing to a `String` cannot fail.
        let _ = write!(title, " — tape {percent} %");
    }
    title
}

/// Which entries of the `Cassette` menu are usable, and what the two check
/// marks show.
///
/// A plain value rather than anything `muda` knows about, so the rule can be
/// checked without a menu — or a window, or a display.
///
/// Six of the fields are menu entries and the seventh, `recording`, is state:
/// the deck ticks `Record` or `Play`, never both. It travels with the rest so
/// that the window system is only told when something has actually changed.
///
/// `clippy::struct_excessive_bools` dislikes this on principle and is wrong
/// here: these are independent menu entries, not a configuration record, and
/// folding them into an enum would mean inventing states the menu does not
/// have. That five of them currently carry the same expression is a fact
/// about a tape deck — nothing opens while it turns — and not a redundancy.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Items {
    /// Choosing a `.k7` to put in.
    pub insert: bool,
    /// Putting a fresh blank tape in, to record on.
    pub blank: bool,
    /// Taking out what is in there.
    pub eject: bool,
    /// Playing.
    pub play: bool,
    /// Putting the recording head down, or lifting it.
    pub record: bool,
    /// Winding back to the start.
    pub rewind: bool,
    /// Writing what is on the tape out as a `.k7`.
    pub save: bool,
    /// Whether the head is down: which of the two boxes is ticked.
    pub recording: bool,
}

/// What [`Items`] should be, given what is in the deck, what the motor is
/// doing, and whether the head is down.
///
/// **Nothing is touched while the motor turns.** Neither the machine nor
/// `to7-core` would mind — [`Machine::insert_cassette`] says outright that it
/// can be called at any time — but a tape pulled out mid-`LOAD` gives BASIC a
/// reader that goes quiet in the middle of a block, and the error it then
/// reports is about the tape rather than about the person who pulled it. The
/// door of a running deck does not open; this is that. It covers `Record` too:
/// lifting the head mid-`SAVE` would cut the file short.
#[must_use]
pub const fn items(loaded: bool, motor: bool, recording: bool) -> Items {
    let idle = !motor;
    Items {
        insert: idle,
        blank: idle,
        eject: loaded && idle,
        play: loaded && idle,
        record: loaded && idle,
        rewind: loaded && idle,
        save: loaded && idle,
        recording,
    }
}

/// The frontend's half of the cassette reader.
///
/// It holds the tape for the same reason `main` used to hold it in a field: a
/// reset here is a cold start, and a cold start builds a fresh [`Machine`]
/// that has to be given the tape again. Keeping the two in step is the whole
/// job — a deck that let the machine and the host disagree about what was
/// loaded would revert to the start-up tape at the next reset, which is
/// exactly the bug this type exists to make impossible.
///
/// It holds the **signal**, a [`Tape`], rather than the parsed `.k7`, because
/// a tape can now arrive from a save state as well as from a file, and a save
/// state carries the bits and no blocks. See [`Deck::adopt`].
///
/// And it holds **whether the recording head is down**, for the same reason
/// again: REC is a button on the deck, and a reset of the computer does not
/// pop it. A frontend that read the head off the machine instead would have
/// nowhere to read it from between the old machine being dropped and the new
/// one being built.
///
/// Recording gives the bug this type exists to prevent a second door, and
/// [`Deck::take_back`] is what closes it: once a `SAVE` has run, the tape that
/// grew is the machine's, and the host's copy is the older of the two.
#[derive(Debug, Clone, Default)]
pub struct Deck {
    tape: Option<Tape>,
    label: Option<String>,
    /// Whether the recording head is down. Held here and not read off the
    /// machine because a reset builds a new machine: REC is a button on the
    /// deck, and a reset of the computer does not pop it.
    recording: bool,
}

impl Deck {
    /// A deck with `tape` in it, or empty.
    #[must_use]
    pub fn new(tape: Option<&K7>) -> Self {
        let label = tape.and_then(Self::name_of);
        Self {
            tape: tape.map(K7::tape),
            label,
            // A tape put in at start-up is one to listen to: nothing is armed
            // without the gesture that arms it.
            recording: false,
        }
    }

    /// Puts a tape in, replacing whatever was there.
    pub fn insert(&mut self, tape: &K7) {
        self.label = Self::name_of(tape);
        self.tape = Some(tape.tape());
        self.recording = false;
    }

    /// Takes on the tape a loaded save state put in the machine's reader, and
    /// the name it was saved under.
    ///
    /// Without this, loading a save state taken with another tape would leave
    /// the deck holding the old one, and the next reset would put *that* back:
    /// the bug this type exists to prevent, arriving by a new door. The name
    /// goes only with a tape — an empty reader has nothing to be called.
    pub fn adopt(&mut self, tape: Option<Tape>, label: Option<String>) {
        self.label = tape.as_ref().and(label);
        self.tape = tape;
    }

    /// Takes the tape out.
    pub fn eject(&mut self) {
        self.tape = None;
        self.label = None;
        self.recording = false;
    }

    /// Whether there is a tape in the reader.
    #[must_use]
    pub const fn is_loaded(&self) -> bool {
        self.tape.is_some()
    }

    /// What to call what is in there, if anything can be said honestly.
    #[must_use]
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// The name to show for a tape.
    ///
    /// The first program's, and **only** for a tape carrying exactly one: a
    /// tape with three programs on it has no single name, and nothing in
    /// `to7-core` says which of the three the head is currently under. Showing
    /// the first one's name for all three would be a guess dressed up as a
    /// fact. So: one program, one name; more than one, no name at all.
    fn name_of(tape: &K7) -> Option<String> {
        let programs = tape.programs();
        match programs.as_slice() {
            [only] => Some(format!("{}.{}", only.name, only.extension)),
            _ => None,
        }
    }

    pub fn fit(&self, machine: &mut Machine) {
        match &self.tape {
            Some(tape) => machine.insert_cassette(tape.clone()),
            None => machine.eject_cassette(),
        }
        // After the tape, never before: an empty reader has no head to put
        // down.
        machine.set_cassette_recording(self.recording);
    }

    /// Puts a fresh blank tape in, to record on.
    ///
    /// The tape a `SAVE` needs when there is nothing to load first, and the
    /// one thing a file dialog cannot offer. It has no name: nothing is on it.
    pub fn blank(&mut self) {
        self.label = None;
        self.tape = Some(Tape::new());
        self.recording = false;
    }

    /// Puts the recording head down, or lifts it.
    pub const fn set_recording(&mut self, on: bool) {
        self.recording = on;
    }

    /// Whether the recording head is down.
    #[must_use]
    pub const fn is_recording(&self) -> bool {
        self.recording
    }

    /// Takes back the tape as the machine now has it.
    ///
    /// The machine's tape is the one that grew: a `SAVE` writes on it, not on
    /// this copy. Without this, the next reset would build a machine from the
    /// host's stale tape and the recording would be gone — the very bug this
    /// type exists to prevent, arriving through a door it did not have before.
    ///
    /// The name is left alone: what a recorded tape should be called is a
    /// question for whoever can parse it, and this type cannot.
    pub fn take_back(&mut self, machine: &Machine) {
        if let Some(cassette) = machine.cassette() {
            self.tape = Some(cassette.tape().clone());
        }
    }
}

/// The `.k7` a tape holds, ready to be written to disk.
///
/// `None` when there is no block on it at all: a tape nobody has recorded on,
/// or one holding a leader and nothing else. Saving that would write a file
/// BASIC could never load, and doing it silently is worse than refusing.
#[must_use]
pub fn image_of(tape: &Tape) -> Option<Vec<u8>> {
    let recorded = to7_files::k7::tape_bytes(tape);
    to7_files::k7::trimmed_to_first_block(&recorded.bytes).map(<[u8]>::to_vec)
}

/// What to call the file a tape is written to, from the tape itself.
///
/// The name of the one program on it — `HI` for a tape holding `HI.BAS` — and
/// `None` for a tape holding several or none. The same rule and the same
/// reason as [`Deck::label`]: a tape with three programs has no single name,
/// and offering the first one's would be a guess dressed up as a fact.
///
/// The extension is not carried over. What is saved is a `.k7`, whatever the
/// program inside calls itself.
#[must_use]
pub fn name_of_image(image: &[u8]) -> Option<String> {
    let k7 = to7_files::k7::parse(image).ok()?;
    match k7.programs().as_slice() {
        [only] => Some(only.name.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Building a `K7` the way the parser would, without a file.
    fn tape_of(names: &[&str]) -> K7 {
        let mut bytes = vec![0xFFu8; 8];
        for name in names {
            let start = to7_files::k7::start_block_data(name, "BAS", 0, 0);
            bytes.extend(to7_files::k7::block_bytes(
                to7_files::k7::Kind::Start,
                &start,
            ));
            bytes.extend(to7_files::k7::block_bytes(to7_files::k7::Kind::End, &[]));
            bytes.extend([0xFF; 8]);
        }
        to7_files::k7::parse(&bytes).expect("a tape built from legal blocks parses")
    }

    #[test]
    fn an_empty_tape_is_no_progress_rather_than_a_division_by_zero() {
        assert_eq!(percent(0, 0), 0);
        // A head that somehow moved on a tape of no length is still 0/0.
        assert_eq!(percent(99, 0), 0);
    }

    #[test]
    fn a_head_at_or_past_the_end_is_exactly_a_hundred() {
        // Exactly at the end, and past it: `position_cycles` and
        // `duration_cycles` round down separately, so the two do cross.
        assert_eq!(percent(1000, 1000), 100);
        assert_eq!(percent(1001, 1000), 100);
        assert_eq!(percent(u64::MAX, 1000), 100);
    }

    #[test]
    fn the_percentage_is_the_position_over_the_duration() {
        assert_eq!(percent(0, 1000), 0);
        assert_eq!(percent(250, 1000), 25);
        assert_eq!(percent(999, 1000), 100, "rounded, not truncated");
        assert_eq!(percent(994, 1000), 99);
    }

    /// The whole reason this is integer arithmetic: a real tape is tens of
    /// millions of cycles long, which is past an `f32`'s 24-bit mantissa.
    #[test]
    fn a_tape_too_long_for_a_float_still_counts_exactly() {
        // 900 baud, eleven bits a byte, so ~82 cycles a bit: a ten-minute
        // tape is around 600 million cycles.
        let duration = 600_000_001u64;
        assert_eq!(percent(0, duration), 0);
        assert_eq!(percent(duration / 2, duration), 50);
        assert_eq!(percent(duration - 1, duration), 100);
    }

    #[test]
    fn a_stopped_empty_deck_leaves_the_title_alone() {
        assert_eq!(title(None, None), TITLE);
    }

    #[test]
    fn a_stopped_deck_names_its_tape_and_shows_no_percentage() {
        let shown = title(Some("HELLO.BAS"), None);
        assert!(shown.contains("HELLO.BAS"), "{shown}");
        assert!(
            !shown.contains('%'),
            "a stopped tape has no progress: {shown}"
        );
    }

    #[test]
    fn a_turning_tape_shows_its_percentage() {
        assert!(title(Some("HELLO.BAS"), Some(43)).ends_with("tape 43 %"));
        assert!(title(Some("HELLO.BAS"), Some(0)).ends_with("tape 0 %"));
        assert!(title(Some("HELLO.BAS"), Some(100)).ends_with("tape 100 %"));
    }

    #[test]
    fn a_turning_tape_with_no_name_still_says_there_is_one() {
        let shown = title(None, Some(50));
        assert!(shown.contains("cassette"), "{shown}");
        assert!(shown.ends_with("tape 50 %"), "{shown}");
    }

    #[test]
    fn an_empty_deck_can_only_be_filled() {
        let state = items(false, false, false);
        assert!(state.insert);
        assert!(state.blank, "a blank tape needs no tape to be there first");
        assert!(!state.eject, "there is nothing to take out");
        assert!(!state.play, "there is nothing to play");
        assert!(!state.record, "there is nothing to record on");
        assert!(!state.rewind, "there is nothing to wind back");
        assert!(!state.save, "there is nothing to write out");
    }

    #[test]
    fn everything_is_offered_to_a_loaded_deck_that_is_not_turning() {
        let state = items(true, false, false);
        assert!(state.insert);
        assert!(state.blank);
        assert!(state.eject);
        assert!(state.play);
        assert!(state.record);
        assert!(state.rewind);
        assert!(state.save);
    }

    /// The door of a running deck does not open, and that now covers `Record`:
    /// lifting the head mid-`SAVE` would cut the file short.
    #[test]
    fn a_turning_deck_does_not_open() {
        for loaded in [false, true] {
            for recording in [false, true] {
                let state = items(loaded, true, recording);
                let at = format!("loaded = {loaded}, recording = {recording}");
                assert!(!state.insert, "{at}");
                assert!(!state.blank, "{at}");
                assert!(!state.eject, "{at}");
                assert!(!state.play, "{at}");
                assert!(!state.record, "{at}");
                assert!(!state.rewind, "{at}");
                assert!(!state.save, "{at}");
            }
        }
    }

    /// `recording` is state and not an entry: it says which of the two boxes
    /// is ticked, whatever the entries around it are usable.
    #[test]
    fn the_ticked_box_follows_the_head_and_nothing_else() {
        for loaded in [false, true] {
            for motor in [false, true] {
                for recording in [false, true] {
                    assert_eq!(
                        items(loaded, motor, recording).recording,
                        recording,
                        "loaded = {loaded}, motor = {motor}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_tape_with_one_program_is_named_after_it() {
        let deck = Deck::new(Some(&tape_of(&["HELLO"])));
        assert_eq!(deck.label(), Some("HELLO.BAS"));
    }

    #[test]
    fn a_tape_with_several_programs_is_not_named_at_all() {
        // Rather than the first one's name, which would be a guess about
        // where the head is. See `Deck::name_of`.
        let deck = Deck::new(Some(&tape_of(&["ONE", "TWO"])));
        assert_eq!(deck.label(), None);
        assert!(deck.is_loaded());
    }

    #[test]
    fn an_ejected_deck_forgets_the_name_with_the_tape() {
        let mut deck = Deck::new(Some(&tape_of(&["HELLO"])));
        deck.eject();
        assert!(!deck.is_loaded());
        assert_eq!(deck.label(), None);
    }

    #[test]
    fn inserting_replaces_the_tape_and_its_name() {
        let mut deck = Deck::new(Some(&tape_of(&["FIRST"])));
        deck.insert(&tape_of(&["SECOND"]));
        assert_eq!(deck.label(), Some("SECOND.BAS"));
    }

    /// The length of what is actually in the reader, to tell two tapes apart
    /// without a name.
    fn in_the_reader(machine: &Machine) -> Option<u64> {
        Some(machine.cassette()?.tape().duration_cycles())
    }

    /// Zeroed ROMs: nothing here runs a single instruction, and the reader
    /// does not care what the monitor says.
    fn bare_machine() -> Machine {
        Machine::new(
            &[0x00; to7_core::MONITOR_LEN],
            &[0x00; to7_core::MC6846_ROM_LEN],
        )
    }

    #[test]
    fn fitting_an_empty_deck_empties_the_reader() {
        let mut machine = bare_machine();
        Deck::new(Some(&tape_of(&["HELLO"]))).fit(&mut machine);
        assert!(in_the_reader(&machine).is_some());

        Deck::new(None).fit(&mut machine);
        assert!(
            in_the_reader(&machine).is_none(),
            "an empty deck must take the tape out, not leave the old one in"
        );
    }

    /// The bug this whole type exists to prevent: the machine gets the new
    /// tape and the host keeps the old one, so the next reset silently puts
    /// the start-up tape back.
    #[test]
    fn a_tape_swapped_mid_run_survives_the_reset_that_follows() {
        let first = tape_of(&["FIRST"]);
        let second = tape_of(&["SECOND", "THIRD"]);
        assert_ne!(
            first.tape().duration_cycles(),
            second.tape().duration_cycles(),
            "the two tapes must be distinguishable for this test to mean anything"
        );

        let mut deck = Deck::new(Some(&first));
        let mut machine = bare_machine();
        deck.fit(&mut machine);
        assert_eq!(
            in_the_reader(&machine),
            Some(first.tape().duration_cycles())
        );

        // The swap, mid-run: one call, on the machine that is already there.
        deck.insert(&second);
        deck.fit(&mut machine);
        assert_eq!(
            in_the_reader(&machine),
            Some(second.tape().duration_cycles())
        );

        // The reset, which is a cold start: a brand new machine, fitted from
        // the same deck.
        let mut restarted = bare_machine();
        deck.fit(&mut restarted);
        assert_eq!(
            in_the_reader(&restarted),
            Some(second.tape().duration_cycles()),
            "the reset went back to the tape the machine started with"
        );
    }

    /// A save state puts its own tape in the reader, part-way through. The
    /// deck takes it on, so the next reset puts back *that* tape — rewound,
    /// because a reset is a cold start — and not the one the deck held before.
    #[test]
    fn a_tape_adopted_from_a_save_state_is_the_one_a_reset_puts_back() {
        let saved = tape_of(&["SAVED", "TWICE"]).tape();
        let mut deck = Deck::new(Some(&tape_of(&["BEFORE"])));
        deck.adopt(Some(saved.clone()), Some(String::from("SAVED.BAS")));
        assert_eq!(deck.label(), Some("SAVED.BAS"));

        let mut restarted = bare_machine();
        deck.fit(&mut restarted);
        let cassette = restarted.cassette().expect("a tape");
        assert_eq!(cassette.tape(), &saved);
        assert_eq!(cassette.position_cycles(), 0, "rewound");
    }

    #[test]
    fn adopting_an_empty_reader_empties_the_deck_and_drops_the_name() {
        let mut deck = Deck::new(Some(&tape_of(&["BEFORE"])));
        deck.adopt(None, Some(String::from("STALE.BAS")));
        assert!(!deck.is_loaded());
        assert_eq!(deck.label(), None);
    }

    #[test]
    fn a_tape_ejected_mid_run_stays_ejected_across_a_reset() {
        let mut deck = Deck::new(Some(&tape_of(&["HELLO"])));
        deck.eject();

        let mut restarted = bare_machine();
        deck.fit(&mut restarted);
        assert!(in_the_reader(&restarted).is_none());
    }

    /// A blank tape is a tape, and it has nothing on it and no name.
    #[test]
    fn a_blank_tape_is_loaded_nameless_and_empty() {
        let mut deck = Deck::new(Some(&tape_of(&["HELLO"])));
        deck.blank();
        assert!(deck.is_loaded());
        assert_eq!(deck.label(), None, "nothing is on it to name it after");

        let mut machine = bare_machine();
        deck.fit(&mut machine);
        assert!(
            machine.cassette().expect("a tape").tape().is_empty(),
            "a blank tape must reach the reader empty"
        );
    }

    /// One does not change tapes holding the record button down, and putting a
    /// tape one meant to keep into a deck that is still armed is how a
    /// recording gets written over.
    #[test]
    fn changing_the_tape_lifts_the_recording_head() {
        let mut deck = Deck::new(Some(&tape_of(&["FIRST"])));
        for lift in [
            Deck::eject,
            |deck: &mut Deck| deck.insert(&tape_of(&["SECOND"])),
            Deck::blank,
        ] {
            deck.set_recording(true);
            lift(&mut deck);
            assert!(!deck.is_recording());
        }
    }

    /// The head is the deck's button, not the computer's: a reset of the
    /// machine does not pop it.
    #[test]
    fn a_head_that_is_down_is_still_down_after_a_reset() {
        let mut deck = Deck::new(Some(&tape_of(&["HELLO"])));
        deck.set_recording(true);

        let mut restarted = bare_machine();
        deck.fit(&mut restarted);
        assert!(
            restarted
                .cassette()
                .is_some_and(to7_core::Cassette::is_recording),
            "the reader came back with no head down"
        );
    }

    /// The other half of the bug this type exists to prevent, arriving through
    /// the door recording opened: the machine's tape is the one a `SAVE` grew,
    /// and the deck has to take it back or the next reset puts its own stale
    /// copy in.
    ///
    /// The machine's tape is set here rather than recorded: what makes the two
    /// differ in a running emulator is the monitor writing to `CTO`, which is
    /// `to7-core`'s business and is tested there. This half is the
    /// bookkeeping.
    #[test]
    fn taking_the_tape_back_keeps_what_the_machine_has() {
        let recorded = tape_of(&["RECORDED", "TWICE"]).tape();
        let mut deck = Deck::new(Some(&tape_of(&["BEFORE"])));
        let mut machine = bare_machine();
        deck.fit(&mut machine);

        // What a `SAVE` leaves behind: a tape in the machine that the host's
        // copy knows nothing about.
        machine.insert_cassette(recorded.clone());
        deck.take_back(&machine);

        let mut restarted = bare_machine();
        deck.fit(&mut restarted);
        assert_eq!(
            restarted.cassette().expect("a tape").tape(),
            &recorded,
            "the reset put the host's stale tape back and lost the recording"
        );
    }

    /// Nothing to take back from an empty reader, and in particular not an
    /// empty tape: a deck whose tape was ejected from under it keeps what it
    /// has rather than forgetting it.
    #[test]
    fn taking_back_from_an_empty_reader_changes_nothing() {
        let mut deck = Deck::new(Some(&tape_of(&["HELLO"])));
        let machine = bare_machine();
        deck.take_back(&machine);
        assert_eq!(deck.label(), Some("HELLO.BAS"));
        assert!(deck.is_loaded());
    }

    /// A tape nobody has recorded on has no file to write, and neither has
    /// one carrying a leader and nothing else: both would be a `.k7` BASIC
    /// could never load, and writing one silently is worse than refusing.
    #[test]
    fn a_tape_with_no_block_on_it_has_no_image_to_save() {
        assert_eq!(image_of(&Tape::new()), None, "a blank tape");

        let mut leader = Tape::new();
        leader.push_sync(1000);
        assert_eq!(image_of(&leader), None, "a leader and nothing after it");

        let mut filler = Tape::new();
        filler.push_sync(1000);
        filler.push_bytes(&[to7_files::k7::FILLER; 20]);
        assert_eq!(image_of(&filler), None, "filler alone is not a block");
    }

    /// The bits of a tape, read back as the file they carry: the blocks come
    /// out, the leader does not, and what comes out is an image the parser
    /// takes and finds the program in.
    #[test]
    fn the_image_of_a_tape_is_the_k7_it_carries() {
        let written = tape_of(&["HELLO"]);
        let image = image_of(&written.tape()).expect("a block is on there");

        assert_eq!(
            image[..2],
            [to7_files::k7::FILLER; 2],
            "the file starts at the filler in front of the first block"
        );

        let read = to7_files::k7::parse(&image).expect("a legal image comes back");
        assert!(read.damaged().is_empty(), "a checksum does not match");
        let programs = read.programs();
        assert_eq!(programs.len(), 1);
        assert_eq!(programs[0].name, "HELLO");
        assert_eq!(
            read.blocks.len(),
            written.blocks.len(),
            "a block was lost or invented on the way through the tape"
        );
    }

    /// A tape with one program is named after it; one with several or none is
    /// not named at all, the same rule `Deck::label` follows.
    #[test]
    fn a_saved_tape_is_named_after_the_one_program_on_it() {
        let one = image_of(&tape_of(&["HELLO"]).tape()).expect("a block");
        assert_eq!(name_of_image(&one).as_deref(), Some("HELLO"));

        let several = image_of(&tape_of(&["ONE", "TWO"]).tape()).expect("a block");
        assert_eq!(name_of_image(&several), None, "three names, no name");

        assert_eq!(name_of_image(&[]), None, "nothing is not a tape");
    }
}
