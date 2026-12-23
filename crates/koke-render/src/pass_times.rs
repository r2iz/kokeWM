// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU time of a submission's passes (m3-plan Z3; M4's kinds of offscreen pass, ADR-027
//! decision 12): the snapshots, the uploads, the layer passes, the mip generation, the scene
//! passes, the backdrop passes (each capture's effect), the blur passes (M6), the draws of
//! users' shaders (M7), the post-processing and the encode,
//! from the timestamps the submission writes after each of them.

use std::collections::VecDeque;
use std::time::Duration;

use koke_geom::{Framebuffer, Rect};
use koke_gpu::{Section, SubmissionTimes};
use koke_resource::retire::GpuPoint;

use crate::ops::ColorPaths;
use crate::plan::{Draw, DrawPass, PipelineKind};

/// The passes a frame's GPU time is split into.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pass {
    /// The staged uploads of the frame (shm textures).
    Upload,
    /// The scene passes, and the debugging delay before them.
    Scene,
    /// The effect passes that turn captures into backdrops.
    Backdrop,
    /// The encode of the scene into the target.
    Encode,
    /// The encodes of the scene into captures' targets, and their readbacks (ADR-010
    /// decision 17).
    Capture,
    /// The snapshot passes the submission records before its uploads (M4; ADR-003's M4
    /// addendum, 4).
    Snapshot,
    /// The pending layer draws the submission records after its uploads (M4; ADR-003's M4
    /// addendum, 6).
    Layer,
    /// The mip generation of the images the scene samples minified (M4; ADR-014's M4
    /// addendum, 7).
    #[cfg_attr(not(test), allow(dead_code, reason = "E9 records the mip generation"))]
    MipGen,
    /// The post-processing of an output's frame (M4; ADR-027 decision 12): its encode
    /// through a warp ([`FrameRecorder::post_process`](crate::FrameRecorder::post_process)).
    Post,
    /// The encodes of the scene into captures tone-mapped to SDR (M5b; m5b-plan E3, 6.4:
    /// an HDR output's capture, ADR-029 decision 25), and their readbacks' share is the
    /// plain captures'.
    ToneMap,
    /// The blur passes of a frame's glasses (M6; m6-plan 4.3a's blur drop): the halvings
    /// of its batches. The glasses' draws are the scene passes'.
    Blur,
    /// The draws of users' shaders inside the scene passes (M7; m7-plan 4.7's budget, J-5409:
    /// marks around a frame's user draws are enough, J-7198).
    User,
}

impl Pass {
    /// The tag of the pass's mark ([`koke_gpu::Submission::mark_time`]).
    pub(crate) fn tag(self) -> u16 {
        match self {
            Self::Upload => 1,
            Self::Scene => 2,
            Self::Backdrop => 3,
            Self::Encode => 4,
            Self::Capture => 5,
            Self::Snapshot => 6,
            Self::Layer => 7,
            Self::MipGen => 8,
            Self::Post => 9,
            Self::ToneMap => 10,
            Self::Blur => 11,
            Self::User => 12,
        }
    }
}

/// The GPU time of each pass of a submission. The kinds of offscreen pass (M4) are `None`
/// when the submission recorded none of that kind, which is not the same as one that took
/// no measurable time: the budget monitor counts only the submissions that recorded a kind
/// (ADR-027 decision 12).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PassTimes {
    /// The uploads.
    pub upload: Duration,
    /// The scene passes (and a debugging delay).
    pub scene: Duration,
    /// The backdrop passes.
    pub backdrop: Duration,
    /// The encode.
    pub encode: Duration,
    /// The captures' encodes and readbacks.
    pub capture: Duration,
    /// The snapshot passes, if the submission recorded any.
    pub snapshot: Option<Duration>,
    /// The layer passes, if the submission recorded any: the submission's, whichever
    /// output's frame (if any) samples the layers (ADR-003's M4 addendum, 6).
    pub layer: Option<Duration>,
    /// The mip generation, if the submission recorded any.
    pub mip_gen: Option<Duration>,
    /// The post-processing, if the frame had any.
    pub post: Option<Duration>,
    /// The captures tone-mapped to SDR, if the submission encoded any (m5b-plan E3).
    pub tone_map: Option<Duration>,
    /// The blur passes, if the frame blurred any glass (M6): a frame that drew only blurs
    /// it kept from earlier frames has none, which is not a blur of no cost.
    pub blur: Option<Duration>,
    /// The draws of users' shaders, if the frame drew any (M7): marked apart inside its scene
    /// passes, which do not count them.
    pub user: Option<Duration>,
    /// The color paths the submission's draws took (m5b-plan E3): not a time, told with
    /// the times so that the estimate keeps the frames of each path apart.
    pub color: ColorPaths,
}

impl PassTimes {
    /// The passes together: the frame's GPU time from its first timestamp to its last.
    pub fn total(&self) -> Duration {
        let offscreen = [
            self.snapshot,
            self.layer,
            self.mip_gen,
            self.post,
            self.tone_map,
            self.blur,
            self.user,
        ]
        .into_iter()
        .flatten()
        .sum::<Duration>();
        self.upload + self.scene + self.backdrop + self.encode + self.capture + offscreen
    }

    /// The passes of a frame from its submission's `sections`; `None` if one is of no pass.
    fn of(sections: &[Section]) -> Option<Self> {
        let mut times = Self::default();
        for section in sections {
            let pass = match section.tag {
                1 => &mut times.upload,
                2 => &mut times.scene,
                3 => &mut times.backdrop,
                4 => &mut times.encode,
                5 => &mut times.capture,
                6 => times.snapshot.get_or_insert_default(),
                7 => times.layer.get_or_insert_default(),
                8 => times.mip_gen.get_or_insert_default(),
                9 => times.post.get_or_insert_default(),
                10 => times.tone_map.get_or_insert_default(),
                11 => times.blur.get_or_insert_default(),
                12 => times.user.get_or_insert_default(),
                _ => return None,
            };
            *pass += section.duration();
        }
        Some(times)
    }
}

/// A run of a scene pass's draws that is recorded as a pass of its own ([`timed_runs`]).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct TimedRun<'p> {
    /// The pass it is timed as.
    pub(crate) timed: Pass,
    pub(crate) load: koke_gpu::Load,
    pub(crate) area: Rect<i32, Framebuffer>,
    pub(crate) draws: &'p [Draw],
}

/// The runs of scene pass `pass`'s draws, in order, each a pass of its own and the pass it is
/// timed as: its users' shaders' draws [`Pass::User`], the rest [`Pass::Scene`] (M7, J-7198).
/// The first run loads as `pass` does, the others keep what the runs before drew; each covers
/// `pass`'s area. A pass without a user draw (even one without draws) is one run, as it was.
pub(crate) fn timed_runs(pass: &DrawPass) -> impl Iterator<Item = TimedRun<'_>> {
    let of_user = |draw: &Draw| matches!(draw.pipeline, PipelineKind::User(_));
    let without_draws = pass.draws.is_empty().then_some(&pass.draws[..]);
    without_draws
        .into_iter()
        .chain(pass.draws.chunk_by(move |a, b| of_user(a) == of_user(b)))
        .enumerate()
        .map(move |(i, draws)| TimedRun {
            timed: match draws.first() {
                Some(first) if of_user(first) => Pass::User,
                _ => Pass::Scene,
            },
            load: if i == 0 {
                pass.load
            } else {
                koke_gpu::Load::Preserve
            },
            area: pass.area,
            draws,
        })
}

/// What the timestamps say of a frame ([`Renderer::frame_times`](crate::Renderer::frame_times)).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FrameTimes {
    /// The frame's GPU work is still running.
    Pending,
    /// No times: the device writes no timestamps (`timestampValidBits` 0), or they could
    /// not be read, or they are older than the device keeps.
    Unknown,
    /// The time of each pass.
    Measured(PassTimes),
}

/// The color paths of the latest submissions, by their points: as many as the device keeps
/// the times of, so that each submission whose times can still be read has its paths.
#[derive(Debug, Default)]
pub(crate) struct ColorPathLog(VecDeque<(GpuPoint, ColorPaths)>);

impl ColorPathLog {
    /// How many submissions it keeps: koke-gpu keeps the times of the latest 64.
    const KEPT: usize = 64;

    /// The submission of `point` took `paths`.
    pub(crate) fn submitted(&mut self, point: GpuPoint, paths: ColorPaths) {
        if self.0.len() == Self::KEPT {
            self.0.pop_front();
        }
        self.0.push_back((point, paths));
    }

    /// The paths the submission of `point` took: none if it is not kept.
    pub(crate) fn of(&self, point: GpuPoint) -> ColorPaths {
        self.0
            .iter()
            .rev()
            .find(|(p, _)| *p == point)
            .map_or(ColorPaths::NONE, |(_, paths)| *paths)
    }
}

impl FrameTimes {
    /// What the timestamps `times` of a submission whose draws took the color paths `color`
    /// say of its frame.
    pub(crate) fn of(times: SubmissionTimes, color: ColorPaths) -> Self {
        match times.into() {
            Self::Measured(times) => Self::Measured(PassTimes { color, ..times }),
            other => other,
        }
    }
}

impl From<SubmissionTimes> for FrameTimes {
    fn from(times: SubmissionTimes) -> Self {
        match times {
            SubmissionTimes::Pending => Self::Pending,
            SubmissionTimes::Unknown => Self::Unknown,
            SubmissionTimes::Measured(sections) => {
                PassTimes::of(&sections).map_or(Self::Unknown, Self::Measured)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_gpu::{Section, SubmissionTimes};
    use koke_resource::retire::GpuPoint;

    use super::{ColorPathLog, ColorPaths, FrameTimes, Pass, PassTimes, TimedRun, timed_runs};

    fn section(pass: Pass, start_us: u64, end_us: u64) -> Section {
        Section {
            tag: pass.tag(),
            start: Duration::from_micros(start_us),
            end: Duration::from_micros(end_us),
        }
    }

    fn measured(sections: &[Section]) -> PassTimes {
        let FrameTimes::Measured(times) =
            FrameTimes::from(SubmissionTimes::Measured(sections.to_vec()))
        else {
            panic!("measured");
        };
        times
    }

    #[test]
    fn the_passes_have_distinct_tags() {
        let tags = [
            Pass::Upload,
            Pass::Scene,
            Pass::Backdrop,
            Pass::Encode,
            Pass::Capture,
            Pass::Snapshot,
            Pass::Layer,
            Pass::MipGen,
            Pass::Post,
            Pass::ToneMap,
            Pass::Blur,
            Pass::User,
        ]
        .map(Pass::tag);
        for (i, tag) in tags.iter().enumerate() {
            assert!(!tags[..i].contains(tag), "{tags:?}");
        }
    }

    /// A frame split by two captures: the scene and backdrop passes add up.
    #[test]
    fn a_frames_sections_add_up_by_pass() {
        let sections = [
            section(Pass::Upload, 0, 100),
            section(Pass::Layer, 100, 100),
            section(Pass::Scene, 100, 400),
            section(Pass::Backdrop, 400, 450),
            section(Pass::Scene, 450, 500),
            section(Pass::Backdrop, 500, 520),
            section(Pass::Scene, 520, 600),
            section(Pass::Encode, 600, 900),
        ];
        let expected = PassTimes {
            upload: Duration::from_micros(100),
            scene: Duration::from_micros(430),
            backdrop: Duration::from_micros(70),
            encode: Duration::from_micros(300),
            capture: Duration::ZERO,
            snapshot: None,
            layer: Some(Duration::ZERO),
            mip_gen: None,
            post: None,
            tone_map: None,
            blur: None,
            user: None,
            color: ColorPaths::NONE,
        };
        assert_eq!(measured(&sections), expected);
        assert_eq!(expected.total(), Duration::from_micros(900));
    }

    /// M6: a frame's blur passes are timed apart from its backdrop and scene passes, and a
    /// frame that blurred nothing (its glasses drew kept blurs) has no blur time, not a zero
    /// one (m6-plan 5 U8's note (6): the blur monitor takes no measurement from it).
    #[test]
    fn the_blur_passes_count_apart_and_a_frame_without_one_has_none() {
        let times = measured(&[
            section(Pass::Scene, 0, 100),
            section(Pass::Blur, 100, 160),
            section(Pass::Scene, 160, 200),
            section(Pass::Blur, 200, 230),
            section(Pass::Encode, 230, 300),
        ]);
        assert_eq!(times.blur, Some(Duration::from_micros(90)));
        assert_eq!(times.scene, Duration::from_micros(140));
        assert_eq!(times.total(), Duration::from_micros(300));
        let none = measured(&[
            section(Pass::Scene, 0, 100),
            section(Pass::Encode, 100, 150),
        ]);
        assert_eq!(none.blur, None);
    }

    /// M7: the draws of users' shaders, marked apart inside the scene passes, are timed apart
    /// from them, and a frame that drew none has no user time, not a zero one (the user
    /// watch takes no measurement from it); they count in the total.
    #[test]
    fn the_user_draws_count_apart_and_a_frame_without_one_has_none() {
        let times = measured(&[
            section(Pass::Scene, 0, 100),
            section(Pass::User, 100, 400),
            section(Pass::Scene, 400, 450),
            section(Pass::User, 450, 500),
            section(Pass::Scene, 500, 500),
            section(Pass::Encode, 500, 600),
        ]);
        assert_eq!(times.user, Some(Duration::from_micros(350)));
        assert_eq!(times.scene, Duration::from_micros(150));
        assert_eq!(times.total(), Duration::from_micros(600));
        let none = measured(&[section(Pass::Scene, 0, 100)]);
        assert_eq!(none.user, None);
    }

    /// A scene pass is split at its user draws into runs timed apart: the first loads as the
    /// pass did, the others keep what came before; a pass without one is left whole.
    #[test]
    fn a_scene_pass_is_split_at_its_user_draws() {
        use koke_geom::Rect;
        use koke_gpu::Load;

        use crate::plan::{Draw, DrawPass, PipelineKind, Push, QuadPush};
        use crate::user_lookup::UserDrawKey;
        use crate::validated_spirv::UserVertex;

        let draw = |pipeline, x| Draw {
            pipeline,
            scissor: Rect::from_edges(x, 0, x + 10, 10).unwrap(),
            push: Push::Quad(QuadPush {
                dst: [0.0; 4],
                color: [1.0; 4],
                uv_origin: [0.0; 2],
                uv_s: [0.0; 2],
                uv_t: [0.0; 2],
            }),
            source: None,
            second: None,
        };
        let user = PipelineKind::User(UserDrawKey {
            shader: [1; 32],
            vertex: UserVertex::Plane,
        });
        let area = Rect::from_edges(0, 0, 100, 10).unwrap();
        let pass = |draws| DrawPass {
            load: Load::Discard,
            area,
            draws,
        };
        let plain = pass(vec![
            draw(PipelineKind::Solid, 0),
            draw(PipelineKind::Solid, 10),
        ]);
        let whole = |pass| TimedRun {
            timed: Pass::Scene,
            load: Load::Discard,
            area,
            draws: pass,
        };
        let runs: Vec<_> = timed_runs(&plain).collect();
        assert_eq!(runs, [whole(&plain.draws)]);
        assert!(
            std::ptr::eq(runs[0].draws, &plain.draws[..]),
            "the pass's own draws"
        );

        let mixed = pass(vec![
            draw(PipelineKind::Solid, 0),
            draw(user, 10),
            draw(user, 20),
            draw(PipelineKind::TextureOver, 30),
            draw(user, 40),
        ]);
        let shape: Vec<(Pass, Load, Vec<i32>)> = timed_runs(&mixed)
            .map(|run| {
                assert_eq!(run.area, area);
                let xs = run.draws.iter().map(|d| d.scissor.left()).collect();
                (run.timed, run.load, xs)
            })
            .collect();
        assert_eq!(
            shape,
            [
                (Pass::Scene, Load::Discard, vec![0]),
                (Pass::User, Load::Preserve, vec![10, 20]),
                (Pass::Scene, Load::Preserve, vec![30]),
                (Pass::User, Load::Preserve, vec![40]),
            ]
        );
        let first_user = pass(vec![draw(user, 0)]);
        let first = timed_runs(&first_user).next().expect("a run");
        assert_eq!((first.timed, first.load), (Pass::User, Load::Discard));
        let empty = pass(Vec::new());
        assert_eq!(timed_runs(&empty).collect::<Vec<_>>(), [whole(&[])]);
    }

    /// The layer passes a submission records after its uploads count as layer time.
    #[test]
    fn the_layer_passes_count_apart() {
        let times = measured(&[
            section(Pass::Upload, 0, 10),
            section(Pass::Layer, 10, 260),
            section(Pass::Scene, 260, 300),
        ]);
        assert_eq!(times.layer, Some(Duration::from_micros(250)));
        assert_eq!(times.total(), Duration::from_micros(300));
    }

    /// M4's kinds of offscreen pass (ADR-027 decision 12): each is timed apart, and a kind
    /// the submission did not record is `None`, not a zero time; even a pass that took no
    /// measurable time is recorded.
    #[test]
    fn the_offscreen_kinds_are_recorded_or_absent() {
        let times = measured(&[
            section(Pass::Snapshot, 0, 40),
            section(Pass::Upload, 40, 50),
            section(Pass::Layer, 50, 50),
            section(Pass::MipGen, 50, 80),
            section(Pass::Scene, 80, 100),
            section(Pass::Post, 100, 125),
            section(Pass::Encode, 125, 130),
        ]);
        assert_eq!(times.snapshot, Some(Duration::from_micros(40)));
        assert_eq!(times.layer, Some(Duration::ZERO));
        assert_eq!(times.mip_gen, Some(Duration::from_micros(30)));
        assert_eq!(times.post, Some(Duration::from_micros(25)));
        assert_eq!(times.total(), Duration::from_micros(130));

        let plain = measured(&[section(Pass::Upload, 0, 10), section(Pass::Scene, 10, 20)]);
        assert_eq!(
            [plain.snapshot, plain.layer, plain.mip_gen, plain.post],
            [None; 4]
        );
    }

    /// m5b-plan E3 (6.4): a capture tone-mapped to SDR is timed apart from the plain captures,
    /// and only a submission that tone-mapped one has that time; it counts in the total.
    #[test]
    fn the_tone_mapped_captures_are_timed_apart() {
        let times = measured(&[
            section(Pass::Upload, 0, 10),
            section(Pass::Scene, 10, 100),
            section(Pass::Encode, 100, 150),
            section(Pass::ToneMap, 150, 210),
            section(Pass::Capture, 210, 230),
        ]);
        assert_eq!(times.tone_map, Some(Duration::from_micros(60)));
        assert_eq!(times.capture, Duration::from_micros(20));
        assert_eq!(times.total(), Duration::from_micros(230));
        let plain = measured(&[section(Pass::Capture, 0, 10)]);
        assert_eq!(plain.tone_map, None);
    }

    /// m5b-plan E3 (6.4): the color paths a submission took are told with its times, and
    /// only with measured ones.
    #[test]
    fn the_color_paths_come_with_the_measured_times() {
        let paths = ColorPaths {
            decode: true,
            yuv: true,
            adapt: false,
        };
        let sections = vec![section(Pass::Scene, 0, 10)];
        let FrameTimes::Measured(times) =
            FrameTimes::of(SubmissionTimes::Measured(sections), paths)
        else {
            panic!("measured");
        };
        assert_eq!(times.color, paths);
        assert_eq!(
            FrameTimes::of(SubmissionTimes::Pending, paths),
            FrameTimes::Pending
        );
    }

    /// The log keeps the paths of the latest 64 submissions, as the device keeps their times.
    #[test]
    fn the_log_keeps_the_paths_of_the_latest_submissions() {
        let decode = ColorPaths {
            decode: true,
            ..ColorPaths::NONE
        };
        let mut log = ColorPathLog::default();
        for n in 1..=64 {
            log.submitted(GpuPoint::new(n), decode);
        }
        assert_eq!(log.of(GpuPoint::new(1)), decode);
        log.submitted(GpuPoint::new(65), ColorPaths::NONE);
        assert_eq!(log.of(GpuPoint::new(1)), ColorPaths::NONE, "no longer kept");
        assert_eq!(log.of(GpuPoint::new(2)), decode);
        assert_eq!(
            log.of(GpuPoint::new(66)),
            ColorPaths::NONE,
            "never submitted"
        );
    }

    #[test]
    fn pending_and_unknown_times_carry_over() {
        assert_eq!(
            FrameTimes::from(SubmissionTimes::Pending),
            FrameTimes::Pending
        );
        assert_eq!(
            FrameTimes::from(SubmissionTimes::Unknown),
            FrameTimes::Unknown
        );
    }

    /// A section of a tag no pass has (another user's submission) makes the times unknown,
    /// rather than counted somewhere.
    #[test]
    fn a_section_of_no_pass_makes_the_times_unknown() {
        let sections = vec![Section {
            tag: 999,
            start: Duration::ZERO,
            end: Duration::from_micros(5),
        }];
        assert_eq!(
            FrameTimes::from(SubmissionTimes::Measured(sections)),
            FrameTimes::Unknown
        );
    }
}
