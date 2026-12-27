// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: the sky's life (the module's table) into a store that keeps what it is given.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use koke_render::ops::SkyWrap;
use tracing::Level;

use super::*;
use crate::testkit::log_capture::capture;

/// A texture: which one it is of its store's.
#[derive(Clone, Debug, PartialEq)]
struct Handle(usize);

/// A generation that keeps the rows of its textures as they come.
#[derive(Default)]
struct Store {
    textures: Vec<Option<Uploaded>>,
    refuses: bool,
}

struct Uploaded {
    size: (u32, u32),
    pixels: Vec<u8>,
    bands: usize,
    _counted: Tracked,
}

impl SkyStore for Store {
    type Texture = Handle;
    type Error = &'static str;

    fn create(&mut self, width: u32, height: u32, counted: Tracked) -> Result<Handle, Self::Error> {
        if self.refuses {
            return Err("no memory");
        }
        self.textures.push(Some(Uploaded {
            size: (width, height),
            pixels: Vec::new(),
            bands: 0,
            _counted: counted,
        }));
        Ok(Handle(self.textures.len() - 1))
    }

    fn upload(
        &mut self,
        texture: &Handle,
        image: &SkyImage,
        rows: Range<u32>,
    ) -> Result<(), Self::Error> {
        let uploaded = self.textures[texture.0].as_mut().expect("held");
        let row = image.width as usize * 4;
        assert_eq!(uploaded.pixels.len(), rows.start as usize * row);
        let bytes = rows.start as usize * row..rows.end as usize * row;
        assert!(bytes.len() <= BAND_BYTES);
        uploaded.pixels.extend_from_slice(&image.pixels[bytes]);
        uploaded.bands += 1;
        Ok(())
    }

    fn holds(&self, texture: &Handle) -> bool {
        self.textures
            .get(texture.0)
            .is_some_and(|texture| texture.is_some())
    }
}

/// The sky of a session on a clock of its own.
struct Session {
    sky: Sky<Handle>,
    store: Store,
    census: Census,
    now: MonoTime,
    configured: Option<SkydomeConfig>,
    woken: Receiver<()>,
}

const VIEW: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

impl Session {
    fn new(file: &Path) -> Self {
        let (wake, woken) = channel();
        let sky = Sky {
            wake: Some(Arc::new(move || {
                let _ = wake.send(());
            })),
            ..Sky::default()
        };
        Self {
            sky,
            store: Store::default(),
            census: Census::default(),
            now: MonoTime::from_since_origin(Duration::from_secs(1)),
            configured: named(file),
            woken,
        }
    }

    fn pass(&mut self, millis: u64) {
        self.now = self
            .now
            .checked_add(Duration::from_millis(millis))
            .expect("a time");
    }

    fn run(&mut self, shows: bool) -> bool {
        let configured = self.configured.as_ref();
        (self.sky).run(configured, shows, self.now, &self.census, &mut self.store)
    }

    /// A loop with a cube, then its frame, a refresh after the last: the sky it draws.
    fn frame(&mut self) -> Option<SceneSky> {
        self.pass(1);
        self.run(true);
        self.sky.behind(VIEW, self.now)
    }

    fn read(&self) {
        let limit = Duration::from_secs(20);
        self.woken.recv_timeout(limit).expect("the thread is done");
    }

    /// Loops and frames until a sky is drawn.
    fn until_drawn(&mut self) -> SceneSky {
        assert!(self.frame().is_none());
        self.read();
        (0..64)
            .find_map(|_| self.frame())
            .expect("the sky is drawn")
    }

    fn textures(&self) -> u64 {
        self.census.snapshot().count(SKY_TEXTURES)
    }
}

fn named(file: &Path) -> Option<SkydomeConfig> {
    Some(SkydomeConfig {
        texture: file.to_owned(),
        mirror: true,
    })
}

thread_local! {
    static DIR: RefCell<Option<tempfile::TempDir>> = const { RefCell::new(None) };
}

/// A gray PNG of `width × height`, each row its number.
fn png(width: u32, height: u32) -> PathBuf {
    DIR.with_borrow_mut(|dir| {
        let dir = dir.get_or_insert_with(|| tempfile::tempdir().expect("a directory"));
        let path = dir.path().join(format!("{width}x{height}.png"));
        let file = std::fs::File::create(&path).expect("a file");
        let mut encoder = ::png::Encoder::new(file, width, height);
        encoder.set_color(::png::ColorType::Grayscale);
        let rows: Vec<u8> = (0..height)
            .flat_map(|y| vec![y as u8; width as usize])
            .collect();
        let mut writer = encoder.write_header().expect("a header");
        writer.write_image_data(&rows).expect("pixels");
        writer.finish().expect("a PNG");
        path
    })
}

/// The file is read off the loop, given to the GPU and drawn; while it is not there, nothing
/// is drawn over the plain background. The first frames bring it in, and a later cube has it
/// at once.
#[test]
fn a_sky_is_read_given_to_the_gpu_and_comes_in() {
    let mut session = Session::new(&png(6, 4));
    let sky = session.until_drawn();
    assert_eq!(sky.look.alpha, 0.0);
    assert_eq!(sky.look.view, VIEW);
    assert_eq!(sky.look.wrap, SkyWrap::Mirrored);
    assert!(sky.opaque);
    assert_eq!(sky.texture.downcast_ref(), Some(&Handle(0)));
    assert!(session.sky.comes_in());
    let uploaded = session.store.textures[0].as_ref().expect("held");
    assert_eq!(uploaded.size, (6, 4));
    let rows: Vec<u8> = uploaded.pixels.chunks(24).map(|row| row[0]).collect();
    assert_eq!(rows, [0, 1, 2, 3]);
    assert_eq!(session.textures(), 1);

    session.pass(74);
    let half = session.frame().expect("drawn");
    assert!((half.look.alpha - 0.5).abs() < 1e-6);
    assert_eq!(half.id, sky.id);
    session.pass(100);
    assert_eq!(session.frame().expect("drawn").look.alpha, 1.0);
    assert!(!session.sky.comes_in());

    session.run(false);
    session.pass(9_000);
    session.run(false);
    let again = session.frame().expect("the next cube has it");
    assert_eq!(again.look.alpha, 1.0);
}

/// A large image goes up a band at a time, each with a frame asked for and the next no sooner
/// than a refresh later; until it is all there its output goes on drawing, with nothing else
/// in motion too.
#[test]
fn a_large_image_goes_up_in_bands_a_refresh_apart() {
    let mut session = Session::new(&png(4096, 1024));
    assert!(!session.run(true), "nothing to draw yet");
    session.sky.behind(VIEW, session.now);
    assert!(!session.sky.comes_in(), "the thread wakes the loop");
    session.read();
    assert!(session.run(true), "a frame carries the first band");
    let bands = |session: &Session| session.store.textures[0].as_ref().expect("held").bands;
    assert_eq!(bands(&session), 1);
    assert!(
        session.sky.comes_in(),
        "it asks for the frames it waits for"
    );
    assert!(!session.run(true), "no frame was drawn");
    for _ in 0..2 {
        assert!(
            session.sky.behind(VIEW, session.now).is_none(),
            "half there"
        );
        assert!(!session.run(true), "no later frame was drawn");
    }
    assert_eq!(bands(&session), 1);
    assert!(session.sky.comes_in());
    session.pass(16);
    assert!(session.sky.behind(VIEW, session.now).is_none());
    assert!(session.run(true));
    assert_eq!(bands(&session), 2);
    assert!(session.sky.behind(VIEW, session.now).is_some());
    assert!(!session.run(true), "it is all there");
}

/// Nothing is read before a cube shows or when no sky is configured, and what was read for a
/// cube that is gone goes to no GPU before the next one.
#[test]
fn a_sky_is_read_for_a_cube_alone() {
    let mut session = Session::new(&png(6, 4));
    assert!(!session.run(false));
    assert!(session.sky.is_none());
    session.run(true);
    session.read();
    assert!(!session.run(false));
    assert_eq!(session.textures(), 0);
    assert!(session.run(true));
    assert_eq!(session.textures(), 1);

    let mut none = Session::new(Path::new("/"));
    none.configured = None;
    assert!(none.frame().is_none());
    assert!(none.sky.is_none());
}

/// The sky goes a while after the last cube, and at once when the configuration names another
/// one or none.
#[test]
fn a_sky_goes_after_its_grace_or_with_its_configuration() {
    let mut session = Session::new(&png(6, 4));
    session.until_drawn();
    session.pass(9_900);
    session.run(false);
    assert!(!session.sky.is_none());
    session.pass(200);
    session.run(false);
    assert!(session.sky.is_none());

    session.until_drawn();
    session.configured = named(&png(5, 3));
    assert!(session.frame().is_none(), "the other is not read yet");
    session.read();
    let other = session.frame().expect("the other sky");
    assert_eq!(other.texture.downcast_ref(), Some(&Handle(2)));
    session.configured = None;
    assert!(session.frame().is_none());
    assert!(session.sky.is_none());
}

/// A file that is no image leaves the plain background, told once for a file and a reason; the
/// next cube reads it again.
#[test]
fn a_file_that_is_no_image_is_told_once_and_tried_again_by_the_next_cube() {
    let dir = tempfile::tempdir().expect("a directory");
    let file = dir.path().join("sky.png");
    std::fs::write(&file, "no image").expect("a file");
    let mut session = Session::new(&file);
    let ((), log) = capture(|| {
        for _ in 0..2 {
            assert!(session.frame().is_none());
            session.read();
            assert!(session.frame().is_none());
            assert!(session.frame().is_none());
            session.run(false);
            assert!(session.sky.is_none(), "the next cube tries again");
        }
    });
    let [told] = log.at_or_above(Level::WARN)[..] else {
        panic!("one warning: {log:?}");
    };
    assert!(told.field("file").is_some_and(|f| f.contains("sky.png")));
    assert!(
        told.field("error")
            .is_some_and(|e| e.contains("not a PNG image"))
    );

    std::fs::copy(png(6, 4), &file).expect("the file is mended");
    session.until_drawn();
}

/// A GPU that takes no such texture leaves the plain background too.
#[test]
fn a_gpu_that_refuses_leaves_the_plain_background() {
    let mut session = Session::new(&png(6, 4));
    session.store.refuses = true;
    let ((), log) = capture(|| {
        assert!(session.frame().is_none());
        session.read();
        assert!(session.frame().is_none());
    });
    let [told] = log.at_or_above(Level::WARN)[..] else {
        panic!("one warning: {log:?}");
    };
    assert_eq!(told.field("error"), Some("no memory"));
    assert!(matches!(session.sky.stage, Stage::Failed { .. }));
}

/// A texture of an earlier generation is not drawn: the file is read again.
#[test]
fn a_new_generation_reads_the_file_again() {
    let mut session = Session::new(&png(6, 4));
    session.until_drawn();
    session.store.textures[0] = None;
    assert!(session.frame().is_none());
    session.read();
    let sky = session.frame().expect("the sky of the new generation");
    assert_eq!(sky.texture.downcast_ref(), Some(&Handle(1)));
}
