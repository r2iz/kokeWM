// SPDX-License-Identifier: GPL-3.0-or-later
//! A cast of the app on a private PipeWire, and its consumers. The clock runs faster than they do.

use super::*;
use crate::app::clock::pinned::Pin;

/// What the clock moves on by in each turn, which takes a millisecond.
const TURN: Duration = Duration::from_millis(8);

/// What its consumers accept.
pub(super) fn accepts() -> StreamOffer {
    StreamOffer {
        width: 1280,
        height: 800,
        sizes: None,
        max_fps: 60,
        formats: vec![FormatOffer {
            fourcc: XRGB8888,
            modifiers: Vec::new(),
        }],
        cursor: false,
    }
}

/// A cast of a monitor, and its consumers here.
pub(super) struct Cast {
    // Dropped before the connection they are on.
    pub(super) readers: Vec<Reader>,
    reader_pw: PipeWire,
    pub(super) fixture: Fixture,
    pub(super) drawer: FakeCaptureDrawer,
    clock: Pin,
    pub(super) node: u32,
    /// The monitor shows something new in each turn, and not only as the cast wakes it.
    pub(super) moving: bool,
    /// The consumers here do something in one turn of so many.
    pub(super) reads_every: usize,
    turns: usize,
    /// How often the outputs were woken for the cast.
    pub(super) wakes: usize,
    pipewire: PrivatePipeWire,
    pub(super) sandbox: Sandbox,
}

impl Cast {
    pub(super) fn new(test: &str, readers: usize) -> Self {
        let sandbox = sandbox(test);
        let pipewire = PrivatePipeWire::start(&sandbox).expect("a PipeWire");
        let remote = PipeWireRemote::new(sandbox.pipewire_remote()).unwrap();
        let config = client_config(&pipewire);
        let clock = Pin::at(MonotonicClock.now());
        let mut fixture = Fixture::new().expect("a fixture");
        let streams = PipeWireStreams::new(remote.clone(), config.clone());
        fixture.state_mut().serve_casts(Box::new(streams));
        let (answer, reply) = Reply::channel();
        let request = CastRequest {
            id: CastId::from_raw(1),
            source: CastSource::Monitor {
                connector: "fixture-1".into(),
                instance: 0,
            },
            cursor: CursorMode::Hidden,
        };
        fixture.state_mut().start_cast(request, answer);
        let started = thread::spawn(move || reply.wait_blocking(TIMEOUT));
        let reader_pw = PipeWire::connect(&remote, &config).expect("a connection");
        let mut cast = Self {
            readers: Vec::new(),
            reader_pw,
            fixture,
            drawer: FakeCaptureDrawer::new(),
            clock,
            node: 0,
            moving: true,
            reads_every: 1,
            turns: 0,
            wakes: 0,
            pipewire,
            sandbox,
        };
        cast.until("it started", |_| started.is_finished());
        let CastStarted { node } = started.join().expect("it waits").expect("started");
        cast.node = node;
        for _ in 0..readers {
            let reader = Reader::new(&cast.reader_pw, "kokewm-test-reader", &accepts(), false);
            cast.readers.push(reader.expect("a reader"));
        }
        cast.until("they are placed", |cast| {
            let placed = |r: &Reader| r.node().is_some() && r.knows_port_of(node);
            cast.readers.iter().all(placed)
        });
        for reader in &mut cast.readers {
            reader.link(node).expect("a link");
        }
        cast
    }

    /// Where its PipeWire is, for a consumer elsewhere.
    pub(super) fn address(&self) -> (PipeWireRemote, ClientConfig) {
        let remote = PipeWireRemote::new(self.sandbox.pipewire_remote()).unwrap();
        (remote, client_config(&self.pipewire))
    }

    /// An iteration: the monitor draws if it shows something new or the cast wakes it.
    pub(super) fn turn(&mut self) {
        let now = MonotonicClock.now();
        self.clock.set(now.checked_add(TURN).expect("a time"));
        self.fixture.state_mut().dispatch_casts();
        let now = MonotonicClock.now();
        let due = self.fixture.state().capture_deadline();
        if due.is_some_and(|due| due <= now) {
            self.fixture.state_mut().capture_deadline_passed();
        }
        let redraw = self.fixture.state_mut().take_redraw();
        let woken = redraw.iteration_damage().is_some();
        self.wakes += usize::from(woken);
        if self.moving || woken {
            let id = self.fixture.output_id();
            self.drawer.frame(EncodeDamage::Full);
            let captures = self.fixture.state_mut().scene_for(id).captures;
            self.drawer.draw(captures);
            self.drawer.complete();
        }
        self.fixture.state_mut().refresh_published();
        self.turns += 1;
        if self.turns.is_multiple_of(self.reads_every) {
            self.reader_pw.dispatch().expect("the readers' dispatch");
        }
        thread::sleep(Duration::from_millis(1));
    }

    #[track_caller]
    pub(super) fn until(&mut self, what: &str, mut is: impl FnMut(&mut Self) -> bool) {
        for _ in 0..TIMEOUT.as_millis() {
            if is(self) {
                return;
            }
            self.turn();
        }
        panic!("not yet: {what}");
    }

    /// `time` passes.
    pub(super) fn wait(&mut self, time: Duration) {
        for _ in 0..time.as_millis() / TURN.as_millis() {
            self.turn();
        }
    }

    /// The consumer `reader` gets `frames` more; returns how long that took.
    #[track_caller]
    pub(super) fn flows(&mut self, reader: usize, frames: usize) -> Duration {
        let start = MonotonicClock.now();
        self.readers[reader].take_frames();
        let mut got = 0;
        self.until("frames flow", |cast| {
            got += cast.readers[reader].take_frames().len();
            got >= frames
        });
        MonotonicClock.now().saturating_duration_since(start)
    }

    /// Whether the cast has no free buffer.
    pub(super) fn waits(&self) -> bool {
        let casts = &self.fixture.state().screencast.casts;
        casts[0].sink.stall_deadline().is_some()
    }

    /// Whether the cast runs still.
    pub(super) fn runs(&self) -> bool {
        self.fixture.census().count(SCREENCAST_CASTS) == 1
    }
}
