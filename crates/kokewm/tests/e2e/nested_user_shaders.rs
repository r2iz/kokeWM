// SPDX-License-Identifier: GPL-3.0-or-later
//! Users' shaders drawn end to end on the product path (m7-plan 4.7, wave G's JOIN; choice
//! (b)): a policy of the fourth stage declares a tiny plane shader and an effect that draws a
//! window's opening with it, and a shader kokeWM refuses.
//!
//! - `nested_user_shader_draws_an_opening`: the policy's source (C#, built by the launcher)
//!   declares `solid.frag` (kokewm-core's shader test data: one opaque magenta, whatever the
//!   window shows) and an effect that names it, which the rule of OPEN runs for its
//!   transition (eight seconds as declared, five as the contract caps a transition),
//!   and a shader whose loop R2S leaves (`loop_dynamic.frag`). kokewm checks both in its
//!   child (`kokewm --check-spirv`, with SPIRV-Tools of the test's `PATH`), makes the first's
//!   pipeline blob in its helper (`kokewm --make-pipeline`) and builds it on its worker; the
//!   window opened then shows magenta on the host's screen (grim) while the effect runs; the
//!   second reaches the policy as `ShaderRejected` (LOOP), which the SDK logs, and an effect
//!   naming it (the openings of the app id [`REFUSED`]) runs its declared fallback at its start
//!   (A11), which keeps the window unseen for three seconds: the window shows white on the
//!   host's screen only after that, never magenta (CP-M7-5). That window opens
//!   once the first shader's pipeline is built and the earlier openings ended, larger than
//!   they are, so that an opening that fell to the first shader's rule shows magenta (J-7563).
//! - `nested_user_shader_fills_a_decoration` (J-7422, CP-M7-5): the policy's decoration fills a
//!   bar of 30 px with `solid.frag` declared as a UI fill: kokewm checks it, builds its pipeline,
//!   draws the bar's cache with it and composites the cache, and the bar shows magenta on the
//!   host's screen.
//! - `nested_no_shader_starts_no_checker`: the C# default host declares no shader: kokewm
//!   runs no checking thread, no helper's thread and no pipeline worker.
//! - `nested_user_shader_quarantined_after_a_kill` (G5's gate, m7-plan 4.7's 試用中の印): the
//!   policy draws the opening of the windows of one app id with `solid.frag`. Once its source is
//!   the last good one (a window of another app id answered), such a window opens: the shader's
//!   first draw writes its trial marker `trial/user-<hex>` in the test's state directory, and
//!   kokewm killed then (SIGKILL, by its pid) leaves it. The next session on that state
//!   directory settles the marker into the quarantine before the policy declares anything, the
//!   policy is told `ShaderRejected` (QUARANTINED), `effects status` says so, and an opening
//!   writes no marker; `effects reset` checks the shader again and the next opening puts it on
//!   trial again.
//! - `nested_user_shader_device_lost` (m7-plan 4.10, the scout plan's 1.1): kokewm started with
//!   `--debug-allow-gpu-lost` draws `solid.frag`'s openings. Once the shader's trial is proven
//!   (a loss during the trial quarantines it by design: ADR-027 decision 13), three losses
//!   injected while an opening is drawn by it (`kokectl debug gpu-lost`) are each rebuilt, and
//!   after each the shader draws an opening again on the host's screen from the blob kokewm
//!   kept: no helper makes it again (its file in the state directory is the one written before
//!   the losses), no refusal reaches the policy and nothing is quarantined.
//! - `nested_user_shader_quarantined_after_a_loss` (m7-plan 4.7's 試用中の印, 4.10; ADR-027
//!   decision 13): the same session's shader drawn for the first time with this build is on
//!   trial when a loss is injected (`kokectl debug gpu-lost`), which quarantines it. The next
//!   session on that state directory tells the policy `ShaderRejected` (QUARANTINED),
//!   `kokectl effects status` tells it quarantined, and its effect, which declares no fallback,
//!   opens the window at once (A11: the window's white, never magenta) without a trial;
//!   `kokectl effects reset` takes it out of the quarantine and the next opening is the
//!   shader's again.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::time::Duration;

use koke_ipc::{Request, Response, reply};

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::image::Rect;
use crate::nested_device_lost::{ALLOW, lose_and_recover};
use crate::nested_policy::{CsPolicy, WINDOW};
use crate::policy_source::{self, Source};
use crate::screen;

/// kokewm's lines of the shaders' end to end (its debug lines name each step).
const LOG: &str = "info,kokewm_core::app::policy=debug,kokewm_core::app::shaders=debug,\
                   kokewm_core::app::ui=debug";
/// What kokewm says as its checker starts (a policy declared a shader).
const CHECKING: &str = "kokeWM starts checking shaders";
/// What kokewm says as its helper's thread starts (an effect draws a ready shader).
const MAKING: &str = "kokeWM starts making pipelines";
/// What the SDK logs of a `ShaderRejected`.
const REJECTED: &str = "kokeWM rejected shader";
/// The animations of the test's configuration: none of kokewm's own at the start.
const ANIMATIONS: &str = "\n[animations]\nstartup = \"none\"\nlayer_fade = \"none\"\n";
/// How long the checks, the helper and the worker may take on a loaded machine.
const READY: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(100);

/// The SPIR-V words of `bytes` as a C# array's elements.
fn words(bytes: &[u8]) -> String {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| format!("0x{:08x}u", u32::from_le_bytes(*w)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The test's policy: the default decoration, the two shaders, the effect and its rule.
fn policy_source() -> String {
    let solid = words(include_bytes!(
        "../../../kokewm-core/src/app/shaders/testdata/solid.frag.spv"
    ));
    let looping = words(include_bytes!(
        "../../../kokewm-core/src/app/shaders/testdata/loop_dynamic.frag.spv"
    ));
    format!(
        r#"// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Defaults;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Shaders;

namespace Koke.Policy.E2e;

public static class UserShaders
{{
    static readonly uint[] Solid = {{ {solid} }};
    static readonly uint[] Looping = {{ {looping} }};

    /// <summary>A window's opening drawn by its shader for as long as the rule's transition.</summary>
    sealed class Painted : WindowEffect
    {{
        public Painted() : base(EffectKinds.Open) {{ }}

        protected override EffectSpec Build(EffectContext e)
        {{
            var t = new EffectValue(EffectProp.Opacity, 0.0, 1.0)
            {{
                Motion = EffectMotion.FromTrigger(new UiAnimation.Timed(TimeSpan.FromSeconds(8), Curve.WayfireCircle)),
            }};
            return new EffectSpec {{ Values = {{ t }}, ShaderParams = {{ t.Current }} }};
        }}
    }}

    /// <summary>A window's opening that keeps it unseen for three seconds: the refused shader's fallback (A11).</summary>
    sealed class Held : WindowEffect
    {{
        public Held() : base(EffectKinds.Open) {{ }}

        protected override EffectSpec Build(EffectContext e)
        {{
            var t = new EffectValue(EffectProp.Opacity, 0.0, 1.0)
            {{
                Motion = new UiAnimation.Timed(TimeSpan.FromSeconds(3), Curve.WayfireCircle),
            }};
            return new EffectSpec {{ Values = {{ t }}, Opacity = t.Current * 0.0 }};
        }}
    }}

    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {{
        var policy = new PolicyBuilder(context).Place(Placement.Cascade()).WithoutDefaultPackage();
        if (context.ProtocolVersion >= 3)
            policy.Decorate(new DefaultDecoration());
        if (context.ProtocolVersion >= 4)
        {{
            var solid = Shader.FromSpirv(Solid, ShaderKind.WindowPlane);
            var looping = Shader.FromSpirv(Looping, ShaderKind.WindowPlane);
            var held = new Held();
            policy.Shaders(looping)
                .Effects(new Painted {{ Shader = new EffectShader(solid) }}, new Painted {{ Shader = new EffectShader(looping), Fallback = held }}, held)
                .Animate(AnimationTrigger.Open, Transition.Fade(TimeSpan.FromMilliseconds(500)) with {{ UserEffect = new EffectId(2) }},
                    new WindowMatch {{ AppId = "{REFUSED}" }})
                .Animate(AnimationTrigger.Open, Transition.Fade(TimeSpan.FromSeconds(8)) with {{ UserEffect = new EffectId(1) }});
        }}
        return policy.Build();
    }}
}}
"#
    )
}

/// Whether `pixel` is the shader's magenta (the host may blend its edges).
fn magenta([r, g, b]: [u8; 3]) -> bool {
    r > 230 && g < 25 && b > 230
}

/// Whether `pixel` is the test client's white, as a window drawn without a shader shows it.
fn white([r, g, b]: [u8; 3]) -> bool {
    r > 240 && g > 240 && b > 240
}

/// The app id of the windows whose opening an effect naming the refused shader draws.
const REFUSED: &str = "refused";
/// The size of the refused shader's window: larger than the windows before it, so that most of
/// it shows where they are not.
const REFUSED_WINDOW: (i32, i32) = (800, 600);

/// What the kernel keeps (15 bytes) of the names of koke-render's pipeline worker
/// (`kokewm-pipelines`) and of the pipeline helper's thread (`kokewm-pipeline-helper`) alike.
const PIPELINE_THREADS: &str = "kokewm-pipeline";

/// The threads of process `pid` whose names start with `prefix` (the kernel keeps the first
/// 15 bytes of a thread's name).
fn threads(pid: nix::unistd::Pid, prefix: &str) -> usize {
    fs::read_dir(format!("/proc/{pid}/task"))
        .map(|tasks| {
            tasks
                .filter_map(Result::ok)
                .filter_map(|t| fs::read_to_string(t.path().join("comm")).ok())
                .filter(|name| name.starts_with(prefix))
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn nested_user_shader_draws_an_opening() {
    let artifacts = Artifacts::new("nested_user_shader_draws_an_opening");
    let source = artifacts.path("UserShaders.cs");
    fs::write(&source, policy_source()).expect("the policy's source");
    let setup = Source {
        files: &[("UserShaders.cs", &source)],
        state: None,
        cache: None,
        animations: ANIMATIONS,
        args: &[],
    };
    let (mut p, _state) = policy_source::start_logging(artifacts, &setup, LOG);
    p.wait_for("the checker's start", 1, |l| l.contains(CHECKING));
    // The refused shader reaches the policy (the SDK logs each ShaderRejected).
    p.wait_for_host_line("the loop's ShaderRejected", 1, |l| {
        l.contains(REJECTED) && l.contains("Loop")
    });
    let screen_area = |image: &crate::image::RgbImage| Rect {
        x: 0,
        y: 0,
        w: image.width(),
        h: image.height(),
    };
    let none = screen::capture(&p.s.sway);
    assert_eq!(
        none.count_where(screen_area(&none), magenta),
        0,
        "nothing magenta before the opening"
    );
    let (w, h) = (WINDOW.0 as usize, WINDOW.1 as usize);
    // The first opening asks for the pipeline; the helper and the worker make it while the
    // window opens with the fallback. Each later opening within READY is drawn by the shader
    // once its pipeline landed.
    let shown = poll(READY, Duration::from_secs(9), || {
        p.c.map(WINDOW);
        screen::wait_until(&p.s.sway, Duration::from_secs(6), |image| {
            image.count_where(screen_area(image), magenta) >= w * h / 2
        })
        .ok()
    });
    assert!(
        shown.is_some(),
        "an opening drawn by the user shader (helper's thread started: {})",
        p.count(|l| l.contains(MAKING))
    );
    // J-7563: the refused shader's window opens once the solid shader's pipeline is built and
    // the earlier openings' effects (five seconds each) ended (no magenta left), as a larger
    // window than theirs: should its opening fall to the rule of effect 1 (its WindowMatch
    // missed), the solid shader would draw it magenta, which tells it apart from the refused
    // shader's effect's declared fallback (A11: the window unseen, then its white).
    let ended = screen::wait_until(&p.s.sway, Duration::from_secs(12), |image| {
        image.count_where(screen_area(image), magenta) == 0
    })
    .unwrap_or_else(|last| {
        p.s.artifacts.write("effects-not-ended.ppm", last.to_ppm());
        panic!("the earlier openings' effects end");
    });
    let whites_before = ended.count_where(screen_area(&ended), white);
    p.c.map_with(REFUSED_WINDOW, |client, toplevel| {
        client.set_app_id(toplevel, REFUSED).expect("an app id");
    });
    let (rw, rh) = (REFUSED_WINDOW.0 as usize, REFUSED_WINDOW.1 as usize);
    let shown = |image: &crate::image::RgbImage| {
        if image.count_where(screen_area(image), magenta) > 0 {
            p.s.artifacts.write("refused-magenta.ppm", image.to_ppm());
            panic!("the refused shader's window is drawn by the solid shader's effect");
        }
        image.count_where(screen_area(image), white) >= whites_before + rw * rh / 2
    };
    // A11: its effect's start runs the declared fallback, which keeps the window unseen for
    // three seconds (the effect itself without its shader would show it at once).
    if let Ok(early) = screen::wait_until(&p.s.sway, Duration::from_millis(1500), &shown) {
        p.s.artifacts.write("refused-not-held.ppm", early.to_ppm());
        panic!("the refused shader's window shows before its fallback ends");
    }
    let fallback = screen::wait_until(&p.s.sway, Duration::from_secs(8), &shown);
    if let Err(last) = &fallback {
        p.s.artifacts.write("refused-fallback.ppm", last.to_ppm());
    }
    assert!(
        fallback.is_ok(),
        "the refused shader's effect draws the window by its fallback"
    );
    assert_eq!(p.count(|l| l.contains(MAKING)), 1, "one helper's thread");
    let pid = p.s.kokewm.pid();
    assert!(threads(pid, "kokewm-spirv") > 0, "the checker's threads");
    // The positive control of `nested_no_shader_starts_no_checker`'s check (AU-T-4):
    // koke-render's worker (`kokewm-pipelines`) and the helper's thread
    // (`kokewm-pipeline-helper`) both run once a pipeline was made.
    assert_eq!(
        threads(pid, PIPELINE_THREADS),
        2,
        "the pipelines' worker and the helper's thread"
    );
    end(&mut p);
}

/// The policy of the fill's test: a decoration whose bar `solid.frag` fills (a UI fill).
fn filled_source() -> String {
    let solid = words(include_bytes!(
        "../../../kokewm-core/src/app/shaders/testdata/solid.frag.spv"
    ));
    format!(
        r#"// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using Koke.Policy.Sdk.Shaders;

namespace Koke.Policy.E2e;

public static class FilledBars
{{
    static readonly uint[] Solid = {{ {solid} }};

    sealed class Filled(Shader shader) : DecorationComponent
    {{
        protected override Insets Insets(DecorationState s) => new(top: 30);

        protected override Node Build(DecorationState state) => new Column
        {{
            Children = [new Box {{ Key = "bar", Height = 30, Fill = shader.Fill() }}, new ClientArea()],
        }};
    }}

    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {{
        var policy = new PolicyBuilder(context).Place(Placement.Cascade()).WithoutDefaultPackage();
        if (context.ProtocolVersion >= 4)
            policy.Decorate(new Filled(Shader.FromSpirv(Solid, ShaderKind.UiFill)));
        return policy.Build();
    }}
}}
"#
    )
}

#[test]
fn nested_user_shader_fills_a_decoration() {
    let artifacts = Artifacts::new("nested_user_shader_fills_a_decoration");
    let source = artifacts.path("FilledBars.cs");
    fs::write(&source, filled_source()).expect("the policy's source");
    let setup = Source {
        files: &[("FilledBars.cs", &source)],
        state: None,
        cache: None,
        animations: ANIMATIONS,
        args: &[],
    };
    let (mut p, _state) = policy_source::start_logging(artifacts, &setup, LOG);
    p.wait_for("the checker's start", 1, |l| l.contains(CHECKING));
    let screen_area = |image: &crate::image::RgbImage| Rect {
        x: 0,
        y: 0,
        w: image.width(),
        h: image.height(),
    };
    p.c.map_with(WINDOW, |client, toplevel| {
        client
            .decorate(
                toplevel,
                Some(kokewm_core::testkit::client::DecorationMode::Server),
            )
            .expect("kokewm offers xdg-decoration");
    });
    // The bar's first frames draw nothing (no texture, no pipeline yet); once the pipeline
    // landed its cache is drawn and composited.
    let bar = WINDOW.0 as usize * 30;
    let shown = screen::wait_until(&p.s.sway, READY, |image| {
        image.count_where(screen_area(image), magenta) >= bar / 2
    });
    assert!(
        shown.is_ok(),
        "the bar filled by the user shader (helper's thread started: {})",
        p.count(|l| l.contains(MAKING))
    );
    end(&mut p);
}

#[test]
fn nested_no_shader_starts_no_checker() {
    let artifacts = Artifacts::new("nested_no_shader_starts_no_checker");
    let mut p = CsPolicy::start(artifacts);
    p.c.map(WINDOW);
    // The opening is drawn; nothing of the shaders' runs meanwhile.
    let _ = poll(Duration::from_secs(2), POLL, || None::<()>);
    let pid = p.s.kokewm.pid();
    assert_eq!(threads(pid, "kokewm-spirv"), 0, "no checking thread");
    assert_eq!(
        threads(pid, PIPELINE_THREADS),
        0,
        "no helper's thread, no worker"
    );
    assert_eq!(p.count(|l| l.contains(CHECKING)), 0);
    assert_eq!(p.count(|l| l.contains(MAKING)), 0);
    end(&mut p);
}

/// What the host says once its source ran long enough and answered.
const LAST_GOOD: &str = "is the last good one";
/// The app id of the windows whose opening the shader draws.
const PAINTED: &str = "painted";

/// The policy of the kill's test: the default decoration, `solid.frag` and an effect naming it
/// that opens the windows of the app id [`PAINTED`] alone.
fn painted_source() -> String {
    let solid = words(include_bytes!(
        "../../../kokewm-core/src/app/shaders/testdata/solid.frag.spv"
    ));
    format!(
        r#"// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Defaults;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Shaders;

namespace Koke.Policy.E2e;

public static class PaintedOpenings
{{
    static readonly uint[] Solid = {{ {solid} }};

    sealed class Painted : WindowEffect
    {{
        public Painted() : base(EffectKinds.Open) {{ }}

        protected override EffectSpec Build(EffectContext e)
        {{
            var t = new EffectValue(EffectProp.Opacity, 0.0, 1.0)
            {{
                Motion = EffectMotion.FromTrigger(new UiAnimation.Timed(TimeSpan.FromSeconds(2), Curve.WayfireCircle)),
            }};
            return new EffectSpec {{ Values = {{ t }}, ShaderParams = {{ t.Current }} }};
        }}
    }}

    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {{
        var policy = new PolicyBuilder(context).Place(Placement.Cascade()).WithoutDefaultPackage();
        if (context.ProtocolVersion >= 3)
            policy.Decorate(new DefaultDecoration());
        if (context.ProtocolVersion >= 4)
        {{
            var solid = Shader.FromSpirv(Solid, ShaderKind.WindowPlane);
            policy.Effects(new Painted {{ Shader = new EffectShader(solid) }})
                .Animate(AnimationTrigger.Open, Transition.Fade(TimeSpan.FromSeconds(2)) with {{ UserEffect = new EffectId(1) }},
                    new WindowMatch {{ AppId = "{PAINTED}" }});
        }}
        return policy.Build();
    }}
}}
"#
    )
}

/// The users' shaders' trial markers in `trial` (the state directory's), by name.
fn user_markers(trial: &Path) -> Vec<String> {
    fs::read_dir(trial)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|name| name.starts_with("user-"))
                .collect()
        })
        .unwrap_or_default()
}

/// The users' shaders `effects status` (or `reset`) tells: each key with its state.
fn shader_states(response: Response) -> Vec<(String, String)> {
    let Response::Ok(payload) = response else {
        panic!("the effects' status was refused: {response:?}");
    };
    reply::decode::<reply::Effects>(payload)
        .expect("the effects' status")
        .shaders
        .into_iter()
        .map(|s| (s.key, s.state))
        .collect()
}

/// Maps a window of the app id [`PAINTED`].
fn map_painted(p: &mut CsPolicy) {
    p.c.map_with(WINDOW, |client, toplevel| {
        client.set_app_id(toplevel, PAINTED).expect("an app id");
    });
}

#[test]
fn nested_user_shader_quarantined_after_a_kill() {
    let artifacts = Artifacts::new("nested_user_shader_quarantined_after_a_kill");
    let source = artifacts.path("PaintedOpenings.cs");
    fs::write(&source, painted_source()).expect("the policy's source");
    let files = [("PaintedOpenings.cs", source.as_path())];
    let setup = Source {
        files: &files,
        state: None,
        cache: None,
        animations: ANIMATIONS,
        args: &[],
    };
    let (mut p, state) = policy_source::start_logging(artifacts, &setup, LOG);
    let trial = state.join("trial");
    p.wait_for("the checker's start", 1, |l| l.contains(CHECKING));
    // A window of another app id answers the host's first request without the shader: the
    // source becomes the last good one, so that the next session runs it again.
    p.c.map(WINDOW);
    p.wait_for_host_line("the source's proof", 1, |l| l.contains(LAST_GOOD));
    assert!(user_markers(&trial).is_empty(), "no shader drew yet");
    let marked = poll(READY, Duration::from_secs(3), || {
        map_painted(&mut p);
        poll(Duration::from_secs(2), POLL, || {
            user_markers(&trial).into_iter().next()
        })
    });
    let name = marked.expect("the shader's first draw writes its trial marker");
    p.s.kokewm.signal(nix::sys::signal::Signal::SIGKILL);
    let killed = poll(crate::nested_session::EXIT_TIMEOUT, POLL, || {
        p.s.kokewm.poll_exit()
    });
    assert!(killed.is_some(), "kokewm did not die");
    assert!(
        trial.join(&name).exists(),
        "the killed session left its marker"
    );
    drop(p);

    let artifacts = Artifacts::new("nested_user_shader_quarantined_after_a_kill-next");
    let source = artifacts.path("PaintedOpenings.cs");
    fs::write(&source, painted_source()).expect("the policy's source");
    let files = [("PaintedOpenings.cs", source.as_path())];
    let setup = Source {
        files: &files,
        state: Some(&state),
        cache: None,
        animations: ANIMATIONS,
        args: &[],
    };
    let (mut p, _) = policy_source::start_last_good(artifacts, &setup, LOG);
    assert!(
        !trial.join(&name).exists(),
        "the next start takes the marker"
    );
    let records = fs::read_to_string(trial.join("users-quarantined")).expect("the quarantine");
    assert!(
        records.lines().any(|l| l.starts_with(&format!("{name} "))),
        "the shader is quarantined: {records:?}"
    );
    p.wait_for_host_line("the QUARANTINED refusal", 1, |l| {
        l.contains(REJECTED) && l.contains("Quarantined")
    });
    let key = name.trim_start_matches("user-").to_owned();
    let ask =
        |p: &CsPolicy, request: Request| crate::headless::ask(&p.s.sway, &p.s.kokewm, &request);
    assert_eq!(
        shader_states(ask(&p, Request::EffectsStatus)),
        [(key.clone(), "quarantined".to_owned())]
    );
    map_painted(&mut p);
    let _ = poll(Duration::from_secs(2), POLL, || None::<()>);
    assert!(
        user_markers(&trial).is_empty(),
        "a quarantined shader is not tried"
    );

    let reset = shader_states(ask(&p, Request::EffectsReset { effect: None }));
    assert_eq!(reset.len(), 1);
    assert_ne!(reset[0].1, "quarantined", "out of the quarantine");
    let tried = poll(READY, Duration::from_secs(3), || {
        map_painted(&mut p);
        poll(Duration::from_secs(2), POLL, || {
            user_markers(&trial).into_iter().next()
        })
    });
    assert_eq!(tried.as_deref(), Some(name.as_str()), "on trial again");
    end(&mut p);
}

/// Ends the session as the user's SIGTERM does.
fn end(p: &mut CsPolicy) {
    p.s.kokewm.signal(nix::sys::signal::Signal::SIGTERM);
    p.s.expect_exit(0, crate::nested_session::EXIT_TIMEOUT);
}

/// How many losses `nested_user_shader_device_lost` injects.
const SHADER_LOSSES: usize = 3;
/// Where kokewm keeps the pipeline blobs in its state directory, and their files' suffix.
const BLOBS: &str = "shaders/pipelines";
const BLOB_SUFFIX: &str = ".kpc";

/// The pipeline blobs kept in the state directory `state`: each file's name with its inode
/// and modification time. A blob made again is written whole to a new file and renamed over
/// the old one, so that its entry changes.
fn kept_blobs(state: &Path) -> BTreeMap<String, (u64, i64, i64)> {
    fs::read_dir(state.join(BLOBS))
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|e| {
                    let name = e.file_name().into_string().ok()?;
                    let meta = e.metadata().ok()?;
                    name.ends_with(BLOB_SUFFIX)
                        .then(|| (name, (meta.ino(), meta.mtime(), meta.mtime_nsec())))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Maps windows of the app id [`PAINTED`] in session `p` until one's opening shows the shader's
/// magenta on the host's screen (while its pipeline is not built the openings draw the
/// fallback); returns while that opening is still drawn.
fn draw_painted(p: &mut CsPolicy, what: &str) {
    let (w, h) = (WINDOW.0 as usize, WINDOW.1 as usize);
    let shown = poll(READY, Duration::from_millis(500), || {
        map_painted(p);
        screen::wait_until(&p.s.sway, Duration::from_millis(1500), |image| {
            let all = Rect {
                x: 0,
                y: 0,
                w: image.width(),
                h: image.height(),
            };
            image.count_where(all, magenta) >= w * h / 2
        })
        .ok()
    });
    assert!(
        shown.is_some(),
        "{what}: no opening drawn by the user shader within {READY:?}"
    );
}

/// The users' shaders the quarantine of the state directory `state` holds (its records' names;
/// the users' own file, CXR5-1).
fn quarantined(state: &Path) -> Vec<String> {
    fs::read_to_string(state.join("trial/users-quarantined"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with("user-"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn nested_user_shader_device_lost() {
    let artifacts = Artifacts::new("nested_user_shader_device_lost");
    let source = artifacts.path("PaintedOpenings.cs");
    fs::write(&source, painted_source()).expect("the policy's source");
    let files = [("PaintedOpenings.cs", source.as_path())];
    let setup = Source {
        files: &files,
        state: None,
        cache: None,
        animations: ANIMATIONS,
        args: &[ALLOW],
    };
    let (mut p, state) = policy_source::start_logging(artifacts, &setup, LOG);
    p.wait_for("the checker's start", 1, |l| l.contains(CHECKING));
    draw_painted(&mut p, "before the losses");
    let trial = state.join("trial");
    let proven = poll(READY, POLL, || {
        let records = fs::read_to_string(trial.join("users-proven")).unwrap_or_default();
        (user_markers(&trial).is_empty() && records.lines().any(|l| l.starts_with("user-")))
            .then_some(())
    });
    assert!(
        proven.is_some(),
        "the shader's trial is proven before the losses"
    );
    let blobs = poll(READY, POLL, || {
        let blobs = kept_blobs(&state);
        (!blobs.is_empty()).then_some(blobs)
    })
    .expect("the helper's blob is kept in the state directory");
    let ask =
        |p: &CsPolicy, request: Request| crate::headless::ask(&p.s.sway, &p.s.kokewm, &request);
    for n in 1..=SHADER_LOSSES {
        draw_painted(&mut p, &format!("the opening of loss {n}"));
        let next = lose_and_recover(&p.s, n);
        draw_painted(&mut p, &format!("after loss {n}"));
        assert_eq!(
            kept_blobs(&state),
            blobs,
            "loss {n}: the kept blob is reused, no helper made it again"
        );
        assert_eq!(quarantined(&state), Vec::<String>::new(), "loss {n}");
        let states = shader_states(ask(&p, Request::EffectsStatus));
        assert!(
            !states.is_empty() && states.iter().all(|(_, told)| told != "quarantined"),
            "loss {n}: {states:?}"
        );
        std::thread::sleep(next.remaining());
    }
    assert_eq!(p.count(|l| l.contains(MAKING)), 1, "one helper's thread");
    assert_eq!(
        p.host_count(|l| l.contains(REJECTED)),
        0,
        "no shader refused to the policy"
    );
    end(&mut p);
}

/// The lines of `kokectl effects status` in session `p` that tell the user's shader `key`.
fn told_by_kokectl(p: &CsPolicy, key: &str) -> Vec<String> {
    crate::nested_kokectl_shell::done(&p.s, &["effects", "status"])
        .lines()
        .filter(|l| l.contains(key))
        .map(str::to_owned)
        .collect()
}

#[test]
fn nested_user_shader_quarantined_after_a_loss() {
    let artifacts = Artifacts::new("nested_user_shader_quarantined_after_a_loss");
    let source = artifacts.path("PaintedOpenings.cs");
    fs::write(&source, painted_source()).expect("the policy's source");
    let files = [("PaintedOpenings.cs", source.as_path())];
    let setup = Source {
        files: &files,
        state: None,
        cache: None,
        animations: ANIMATIONS,
        args: &[ALLOW],
    };
    let (mut p, state) = policy_source::start_logging(artifacts, &setup, LOG);
    let trial = state.join("trial");
    p.wait_for("the checker's start", 1, |l| l.contains(CHECKING));
    // The source becomes the last good one, so that the next session runs it again.
    p.c.map(WINDOW);
    p.wait_for_host_line("the source's proof", 1, |l| l.contains(LAST_GOOD));
    draw_painted(&mut p, "before the loss");
    let name = user_markers(&trial)
        .into_iter()
        .next()
        .expect("the shader is on trial: its marker is written at its first draw");
    lose_and_recover(&p.s, 1);
    let failed = poll(READY, POLL, || {
        quarantined(&state)
            .iter()
            .any(|record| record.starts_with(&format!("{name} ")))
            .then_some(())
    });
    assert!(
        failed.is_some(),
        "the loss during the trial quarantines the shader: {:?}",
        quarantined(&state)
    );
    end(&mut p);
    drop(p);

    let artifacts = Artifacts::new("nested_user_shader_quarantined_after_a_loss-next");
    let source = artifacts.path("PaintedOpenings.cs");
    fs::write(&source, painted_source()).expect("the policy's source");
    let files = [("PaintedOpenings.cs", source.as_path())];
    let setup = Source {
        files: &files,
        state: Some(&state),
        cache: None,
        animations: ANIMATIONS,
        args: &[],
    };
    let (mut p, _) = policy_source::start_last_good(artifacts, &setup, LOG);
    p.wait_for_host_line("the QUARANTINED refusal", 1, |l| {
        l.contains(REJECTED) && l.contains("Quarantined")
    });
    let key = name.trim_start_matches("user-").to_owned();
    let told = told_by_kokectl(&p, &key);
    assert!(
        told.len() == 1 && told[0].contains(&format!("{key} quarantined")),
        "kokectl tells the shader quarantined: {told:?}"
    );
    // Its effect declares no fallback: the opening is at once (A11; the window's white), never
    // the shader's magenta, and puts nothing on trial.
    map_painted(&mut p);
    let (w, h) = (WINDOW.0 as usize, WINDOW.1 as usize);
    let all = |image: &crate::image::RgbImage| Rect {
        x: 0,
        y: 0,
        w: image.width(),
        h: image.height(),
    };
    let fallback = screen::wait_until(&p.s.sway, Duration::from_secs(6), |image| {
        if image.count_where(all(image), magenta) > 0 {
            p.s.artifacts
                .write("quarantined-magenta.ppm", image.to_ppm());
            panic!("the quarantined shader draws");
        }
        image.count_where(all(image), white) >= w * h / 2
    });
    if let Err(last) = &fallback {
        p.s.artifacts
            .write("quarantined-fallback.ppm", last.to_ppm());
    }
    assert!(
        fallback.is_ok(),
        "the effect draws the window by its fallback"
    );
    assert!(
        user_markers(&trial).is_empty(),
        "a quarantined shader is not tried"
    );

    crate::nested_kokectl_shell::done(&p.s, &["effects", "reset"]);
    let told = told_by_kokectl(&p, &key);
    assert!(
        told.len() == 1 && !told[0].contains("quarantined"),
        "out of the quarantine after `kokectl effects reset`: {told:?}"
    );
    draw_painted(&mut p, "after the reset");
    end(&mut p);
}
