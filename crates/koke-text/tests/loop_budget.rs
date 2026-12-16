// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan U3, C-16; M6 P0 (2)): the main loop's share of the text stays within the
//! budget of one 144 Hz loop (ADR-031 decision 18: an eighth of a frame, 868 µs) while the
//! worker shapes and rasterizes: a modelled main loop asks for 10 windows' titles at 2 scales
//! (20 rasters), takes the results within the default budget (16 results or 1 MiB), keeps
//! them in a [`RasterCache`] and copies them into an upload staging buffer in row bands of
//! 1 MiB (U4's upload, M6 P0 8.3). Four scenes: a cold worker (fonts loading while the
//! requests wait), every title changing every 4 loops, the fonts loaded again (a new epoch:
//! everything reshaped), and every window's scale changing.
//!
//! A fifth scene asks for two text shadows' masks of each title besides its glyphs (m8-plan
//! 3.1: a layer a slot). The worker's own time of a mask (the coverage and the mask, as P0-T
//! timed them) is recorded beside P0-T's figures, not asserted (J-6105, J-8465).
//!
//! The loops are measured in the thread's CPU time, the p99 and the longest: what the main
//! loop itself spends. Their wall time is printed for the record, with the loop's own time
//! (the wall time less what the thread waited on a run queue, `/proc/thread-self/schedstat`),
//! but not asserted (J-4655's note, J-4806): on a machine that other processes load, the own
//! time also counts the waits of the main thread that sleeps while the worker, preempted,
//! holds what it needs (a 2-CPU pin with six busy loops put the own p99 at 1.6–2.6 ms with
//! the CPU time at 150–190 µs; on the pin without the load, an own p99 of about 1 ms came from
//! the part after the take, the cache and the staging copy, not the lock of the take;
//! inference: the allocator's and the address space's locks the worker holds as it
//! allocates its rasters). The main loop's wall time is S11's to measure in a session.

mod common;

use std::time::{Duration, Instant};

use koke_geom::Scale120;
use koke_text::{
    RasterCache, RasterCacheLimits, RasterPaint, RasterSpec, ShadowSpec, SlotKey, TextRequest,
    TextStyle, TextWorker, Typesetter, WorkerLimits,
};
use rustix::time::{ClockId, clock_gettime};

use common::{library, title};

/// An eighth of a 144 Hz frame (ADR-031 decision 18; m6-plan 6.4).
const BUDGET: Duration = Duration::from_micros(868);
const PERIOD: Duration = Duration::from_micros(6944);
const WINDOWS: u64 = 10;
const BAND: usize = 1 << 20;

fn thread_cpu() -> Duration {
    let t = clock_gettime(ClockId::ThreadCPUTime);
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

/// How long this thread has waited on a run queue, runnable but not running (the second
/// field of `/proc/thread-self/schedstat`); `None` without schedstat.
fn run_queue_wait() -> Option<Duration> {
    let stat = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    let waited = stat.split_whitespace().nth(1)?.parse().ok()?;
    Some(Duration::from_nanos(waited))
}

/// The modelled main loop: the worker, the CPU raster cache and the upload staging buffer.
struct MainLoop {
    worker: TextWorker,
    cache: RasterCache,
    staging: Vec<u8>,
    scales: [u32; 2],
    /// What each title is asked for at each scale: its glyphs, and its shadows' masks.
    layers: Vec<RasterPaint>,
    round: u64,
    taken: usize,
    wall: Vec<Duration>,
    /// The wall time less the run-queue waits (the wall time without schedstat).
    own: Vec<Duration>,
    cpu: Vec<Duration>,
}

impl MainLoop {
    fn new() -> Self {
        Self {
            worker: TextWorker::spawn(library(), WorkerLimits::default()).expect("a worker"),
            cache: RasterCache::new(RasterCacheLimits::default()),
            staging: Vec::with_capacity(4 * BAND),
            scales: [120, 180],
            layers: vec![RasterPaint::Color([255; 4])],
            round: 0,
            taken: 0,
            wall: Vec::new(),
            own: Vec::new(),
            cpu: Vec::new(),
        }
    }

    /// Asks for every window's title at both scales, each of its layers.
    fn ask_all(&mut self) {
        for window in 0..WINDOWS {
            for (i, wire) in self.scales.into_iter().enumerate() {
                for (layer, &paint) in self.layers.iter().enumerate() {
                    let request = TextRequest {
                        text: format!("端末 {} — ~/git/kokeWM {window}", self.round),
                        style: title(),
                        max_width: 560.0,
                        raster: Some(RasterSpec {
                            scale: Scale120::from_wire(wire).expect("a scale"),
                            paint,
                            subpixel_x: 0,
                        }),
                    };
                    self.worker.request(
                        SlotKey {
                            owner: window,
                            run: (i * self.layers.len() + layer) as u32,
                        },
                        request,
                    );
                }
            }
        }
    }

    /// How many rasters one [`Self::ask_all`] asks for.
    fn asked(&self) -> usize {
        WINDOWS as usize * self.scales.len() * self.layers.len()
    }

    /// One loop: `work` (the scene's requests), the take, the cache and the staging copy.
    #[allow(
        clippy::disallowed_methods,
        reason = "the test measures the loop's wall time; no product time is read"
    )]
    fn tick(&mut self, work: impl FnOnce(&mut Self)) {
        let started = Instant::now();
        let cpu = thread_cpu();
        let queued = run_queue_wait();
        work(self);
        let polled = self.worker.poll();
        self.staging.clear();
        for result in polled.results {
            if let Some((key, raster)) = result.raster {
                let raster = self.cache.insert(key, raster);
                for band in raster.row_bands(BAND) {
                    self.staging.extend_from_slice(band.pixels);
                }
                self.cache.release(&key);
                self.taken += 1;
            }
        }
        let busy = started.elapsed();
        let waited = queued
            .zip(run_queue_wait())
            .map(|(from, to)| to.saturating_sub(from));
        self.cpu.push(thread_cpu() - cpu);
        self.wall.push(busy);
        self.own
            .push(busy.saturating_sub(waited.unwrap_or(Duration::ZERO)));
        std::thread::sleep(PERIOD.saturating_sub(busy));
    }

    /// Ticks with `ask`, then until `count` more rasters than before it came, then `extra`
    /// loops. The count starts before the asking loop: its take may bring a raster already.
    fn ask_and_run(&mut self, ask: impl FnOnce(&mut Self), count: usize, extra: usize) {
        let target = self.taken + count;
        self.tick(ask);
        for _ in 0..2000 {
            if self.taken >= target {
                break;
            }
            self.tick(|_| {});
        }
        assert!(
            self.taken >= target,
            "the rasters came: {} of {target}; {:?}",
            self.taken,
            self.worker.accounts()
        );
        for _ in 0..extra {
            self.tick(|_| {});
        }
    }

    /// Asserts the budget over the loops so far (after `skip` warm-up loops) and prints the
    /// figures.
    fn check(&self, scene: &str, skip: usize) {
        let (cpu_p99, max_cpu) = p99_and_max(&self.cpu[skip..]);
        let (wall_p99, max_wall) = p99_and_max(&self.wall[skip..]);
        let (own_p99, _) = p99_and_max(&self.own[skip..]);
        eprintln!(
            "{scene}: {} loops, {} rasters; cpu p99 {cpu_p99:?}, max {max_cpu:?}; own p99 \
             {own_p99:?}; wall p99 {wall_p99:?}, max {max_wall:?}",
            self.cpu.len() - skip,
            self.taken
        );
        assert!(
            cpu_p99 <= BUDGET,
            "{scene}: the p99 {cpu_p99:?} is over {BUDGET:?}"
        );
        assert!(
            max_cpu <= BUDGET,
            "{scene}: the longest loop {max_cpu:?} is over {BUDGET:?}"
        );
    }

    fn warm(&mut self) -> usize {
        self.ask_and_run(Self::ask_all, self.asked(), 4);
        self.wall.len()
    }
}

/// The p99 and the longest of `loops`.
fn p99_and_max(loops: &[Duration]) -> (Duration, Duration) {
    let mut loops = loops.to_vec();
    loops.sort();
    let last = *loops.last().expect("loops");
    (loops[(loops.len() * 99 / 100).min(loops.len() - 1)], last)
}

#[test]
fn text_worker_keeps_the_loop_within_budget_cold() {
    let mut main = MainLoop::new();
    main.ask_and_run(MainLoop::ask_all, 20, 20);
    main.check("cold", 0);
}

#[test]
fn text_worker_keeps_the_loop_within_budget_every_title() {
    let mut main = MainLoop::new();
    let skip = main.warm();
    for _ in 0..30 {
        main.round += 1;
        main.tick(MainLoop::ask_all);
        for _ in 0..3 {
            main.tick(|_| {});
        }
    }
    main.ask_and_run(|_| {}, 0, 20);
    main.check("every_title", skip);
}

#[test]
fn text_worker_keeps_the_loop_within_budget_fonts_loaded() {
    let mut main = MainLoop::new();
    let skip = main.warm();
    for _ in 0..5 {
        main.ask_and_run(
            |main| {
                main.worker.reload_fonts();
                main.ask_all();
            },
            20,
            10,
        );
    }
    main.check("fonts_loaded", skip);
}

#[test]
fn text_worker_keeps_the_loop_within_budget_scale_change() {
    let mut main = MainLoop::new();
    let skip = main.warm();
    for scales in [[150, 240], [120, 180], [150, 240], [120, 180]] {
        main.scales = scales;
        main.ask_and_run(MainLoop::ask_all, 20, 10);
    }
    main.check("scale_change", skip);
}

/// m8-plan 3.1: with two text shadows of each title (a glow of radius 8 and a drop of radius 3
/// grown by 1), every title changing every 4 loops.
#[test]
fn text_worker_keeps_the_loop_within_budget_with_shadows() {
    let mut main = MainLoop::new();
    main.layers = vec![
        RasterPaint::Color([255; 4]),
        RasterPaint::Shadow(ShadowSpec::new(8.0, 0.0)),
        RasterPaint::Shadow(ShadowSpec::new(3.0, 1.0)),
    ];
    let skip = main.warm();
    for _ in 0..10 {
        main.round += 1;
        main.tick(MainLoop::ask_all);
        for _ in 0..3 {
            main.tick(|_| {});
        }
    }
    main.ask_and_run(|_| {}, 0, 20);
    main.check("with_shadows", skip);
}

/// A P0-T case (docs/research/evidence/m8-p0/P0-T.md, 1): a title of 20 px set past `room`
/// (cut there with an ellipsis), its mask at `wire` of `radius` and `spread`, and P0-T's
/// release medians in µs (the bounded transform's).
struct ShadowCase {
    name: &'static str,
    room: f32,
    wire: u32,
    radius: f32,
    spread: f32,
    p0_median_us: &'static str,
}

const SHADOW_CASES: [ShadowCase; 8] = [
    ShadowCase {
        name: "typical s1 r8 s0",
        room: 900.0,
        wire: 120,
        radius: 8.0,
        spread: 0.0,
        p0_median_us: "275-278",
    },
    ShadowCase {
        name: "typical s1 r8 s2",
        room: 900.0,
        wire: 120,
        radius: 8.0,
        spread: 2.0,
        p0_median_us: "587-595",
    },
    ShadowCase {
        name: "typical s1.5 r8 s2",
        room: 600.0,
        wire: 180,
        radius: 8.0,
        spread: 2.0,
        p0_median_us: "837-853",
    },
    ShadowCase {
        name: "typical s2 r8 s2",
        room: 450.0,
        wire: 240,
        radius: 8.0,
        spread: 2.0,
        p0_median_us: "997-1002",
    },
    ShadowCase {
        name: "outline s1 r0 s2",
        room: 900.0,
        wire: 120,
        radius: 0.0,
        spread: 2.0,
        p0_median_us: "367-370",
    },
    ShadowCase {
        name: "s2 r32 s16",
        room: 450.0,
        wire: 240,
        radius: 32.0,
        spread: 16.0,
        p0_median_us: "2771-2785",
    },
    ShadowCase {
        name: "s2 r64 s0",
        room: 450.0,
        wire: 240,
        radius: 64.0,
        spread: 0.0,
        p0_median_us: "1697-1711",
    },
    ShadowCase {
        name: "s2 r64 s16",
        room: 450.0,
        wire: 240,
        radius: 64.0,
        spread: 16.0,
        p0_median_us: "3807-3868",
    },
];

/// The title P0-T set (the bundled fonts: ASCII, the dash and 端末).
const P0_TITLE: &str =
    "端末 — kokeWM P0-T: The quick brown fox jumps over the lazy dog 0123456789 ";

/// m8-plan 3.1 (recorded, J-6105): the worker's time of a text shadow's mask (the coverage
/// and the mask, as the worker makes it: `Typesetter::raster`), the thread's CPU time over
/// a number of runs, printed beside P0-T's release medians; nothing is asserted but that the
/// masks are made. Meaningful in a release build (`--release`), where P0-T measured.
#[test]
fn text_shadow_masks_worker_time_is_recorded() {
    let runs = if cfg!(debug_assertions) { 3 } else { 300 };
    let mut t = Typesetter::load(&library(), WorkerLimits::default().typesetter);
    let style = TextStyle::new(
        koke_text::FontFamily::SansSerif,
        20.0,
        400,
        koke_text::Overflow::Ellipsis,
    );
    for case in &SHADOW_CASES {
        let text = P0_TITLE.repeat((case.room / 40.0).ceil() as usize + 2);
        let shape = t.shape(&text, &style, case.room);
        let spec = RasterSpec {
            scale: Scale120::from_wire(case.wire).expect("a scale"),
            paint: RasterPaint::Shadow(ShadowSpec::new(case.radius, case.spread)),
            subpixel_x: 0,
        };
        let first = t.raster(shape.id, spec).expect("within the bounds");
        let mut times = Vec::with_capacity(runs);
        for _ in 0..runs {
            let cpu = thread_cpu();
            let mask = t.raster(shape.id, spec).expect("within the bounds");
            times.push(thread_cpu() - cpu);
            assert_eq!(mask.size_px(), first.size_px());
        }
        times.sort();
        let (w, h) = first.size_px();
        eprintln!(
            "{}: mask {w}x{h} (room {} px); median {:?}, p99 {:?}, max {:?} over {runs}; \
             P0-T release median {} µs; work area kept {} bytes",
            case.name,
            first.pad_px(),
            times[runs / 2],
            times[(runs * 99 / 100).min(runs - 1)],
            times[runs - 1],
            case.p0_median_us,
            t.shadow_work_bytes()
        );
    }
}
