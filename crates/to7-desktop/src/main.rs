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
use to7_desktop::pace::{self, Pace};
use to7_desktop::scale;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

/// A TO7/70, in a window.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Options {
    /// The MAME romset zip holding the monitor and the MC6846's ROM.
    ///
    /// The ROMs are not redistributable and are not in this repository. See
    /// this crate's `README.md`.
    romset: PathBuf,

    /// A `.m7` cartridge image to put in the slot.
    #[arg(long, value_name = "IMAGE")]
    cartridge: Option<PathBuf>,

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

    let machine = Machine::with_cartridge(
        &roms.monitor,
        &roms.mc6846,
        cartridge.as_ref().map(to7_files::Image::cartridge),
    );

    let event_loop = EventLoop::new()?;
    // `Poll` rather than `Wait`: the machine has somewhere to be every 19.968
    // ms whether or not anything happened, so the loop asks to be called back
    // and `about_to_wait` decides how long to give the host in between.
    event_loop.set_control_flow(ControlFlow::Poll);
    event_loop.run_app(&mut Emulator::new(machine, options.scale))?;
    Ok(())
}

/// The machine, the window it is shown in, and where the loop has got to.
struct Emulator {
    system: System<Machine>,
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
}

impl std::fmt::Debug for Emulator {
    /// By hand because neither `Pixels` nor `Window` derives it, and the
    /// workspace warns on a missing one.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Emulator")
            .field("frame", &self.frame)
            .field("dropped", &self.dropped)
            .field("stopped", &self.stopped)
            .finish_non_exhaustive()
    }
}

impl Emulator {
    fn new(machine: Machine, scale: u32) -> Self {
        Self {
            system: System::new(machine),
            window: None,
            pixels: None,
            scale,
            start: Instant::now(),
            surface: (0, 0),
            frame: 0,
            dropped: 0,
            stopped: false,
        }
    }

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
            .with_title("TO7/70")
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
            _ => {}
        }
    }

    /// The pacing, and the only place the loop decides to wait.
    ///
    /// `winit` calls this whenever it has run out of events. The arithmetic is
    /// in `pace`; what is here is the split between handing time back to the
    /// host and holding on to it.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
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
