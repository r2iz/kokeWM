// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM M1a stage 0 S2 spike (scratch, not project code).
//!
//! Presents a Vulkan-drawn known pattern in GBM dmabufs to a Wayland host as one toplevel:
//! dmabuf v4 default feedback → main-device tranche ∩ Vulkan-renderable → async `create` probe →
//! `create_immed` → viewport + fractional scale → frame callbacks. Implicit sync:
//! IMPORT_SYNC_FILE(WRITE) of our render fence before attach, and EXPORT_SYNC_FILE(WRITE) waited
//! on the GPU before a released buffer is written again. Acks ride on the commit of the matching
//! logical size; state-only configures are acked with a bufferless commit.
//!
//! When the pattern is static and shown (frame done received), prints a `STATIC` line and writes
//! the CPU-rasterized expected image so a harness can compare it with a grim screenshot.
// A standalone spike reads the wall clock directly; project code injects koke_time::Clock.
#![allow(clippy::disallowed_methods)]

mod dmabuf_sync;
mod formats;
mod gbm_alloc;
mod geometry;
mod gpu;
mod host;
mod pattern;
mod slow_reader;
mod window;

use ash::vk;
use formats::{DRM_FORMAT_ARGB8888, DRM_FORMAT_XRGB8888, choose_host_format, host_candidates};
use gbm_alloc::{Gbm, GbmBuffer};
use host::{Host, HostEvent, Window};
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use window::{AckQueue, Logical};

const fn intel(v: u64) -> u64 {
    (0x01 << 56) | v
}
const MODIFIERS: [(&str, u64); 4] = [
    ("linear", 0),
    ("4tiled", intel(9)),
    ("rc_ccs", intel(10)),
    ("rc_ccs_cc", intel(12)),
];
const PREFER: [u32; 2] = [DRM_FORMAT_XRGB8888, DRM_FORMAT_ARGB8888];
const SLOT_CAP: usize = 4;
const MAX_PX: u32 = 8192;
const STARVATION: Duration = Duration::from_secs(1);
const HIDDEN_INTERVAL: Duration = Duration::from_secs(1);
const SLOW_READER_PASS: Duration = Duration::from_millis(20);

fn mod_name(m: u64) -> &'static str {
    MODIFIERS
        .iter()
        .find(|x| x.1 == m)
        .map(|x| x.0)
        .unwrap_or("?")
}
fn fourcc_name(f: u32) -> String {
    String::from_utf8_lossy(&f.to_le_bytes()).into_owned()
}

struct Args {
    modifiers: Vec<u64>,
    cycle: Duration,
    anim_frames: u64,
    expected_dir: Option<PathBuf>,
    exit_after: Option<Duration>,
    validation: bool,
    initial: Logical,
    force_pending_reuse: bool,
    /// Negative control: the forced reuse drops the exported fence instead of waiting on it.
    skip_forced_wait: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        modifiers: vec![0],
        cycle: Duration::from_secs(10),
        anim_frames: 60,
        expected_dir: None,
        exit_after: None,
        validation: false,
        initial: (1280, 800),
        force_pending_reuse: false,
        skip_forced_wait: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut v = || it.next().ok_or(format!("{k} needs a value"));
        match k.as_str() {
            "--modifier" => {
                let v = v()?;
                a.modifiers = if v == "all" {
                    MODIFIERS.iter().map(|m| m.1).collect()
                } else {
                    vec![
                        MODIFIERS
                            .iter()
                            .find(|m| m.0 == v)
                            .ok_or(format!("unknown modifier {v}"))?
                            .1,
                    ]
                };
            }
            "--cycle-secs" => {
                a.cycle = Duration::from_secs(v()?.parse().map_err(|e| format!("{e}"))?)
            }
            "--anim-frames" => a.anim_frames = v()?.parse().map_err(|e| format!("{e}"))?,
            "--expected-dir" => a.expected_dir = Some(v()?.into()),
            "--exit-after" => {
                a.exit_after = Some(Duration::from_secs(
                    v()?.parse().map_err(|e| format!("{e}"))?,
                ))
            }
            "--validation" => a.validation = true,
            "--force-pending-reuse" => a.force_pending_reuse = true,
            "--skip-forced-wait" => a.skip_forced_wait = true,
            "--initial" => {
                let v = v()?;
                let (w, h) = v.split_once('x').ok_or("--initial WxH")?;
                a.initial = (
                    w.parse().map_err(|_| "--initial WxH")?,
                    h.parse().map_err(|_| "--initial WxH")?,
                );
            }
            _ => return Err(format!("unknown argument {k}")),
        }
    }
    Ok(a)
}

/// The render node for the host's main device (a dev_t that may name a primary node).
fn render_node(dev: u64) -> Result<(PathBuf, u64), String> {
    let (maj, min) = (rustix::fs::major(dev), rustix::fs::minor(dev));
    let sys = PathBuf::from(format!("/sys/dev/char/{maj}:{min}/device/drm"));
    let entries = std::fs::read_dir(&sys).map_err(|e| format!("{}: {e}", sys.display()))?;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("renderD") {
            let p = PathBuf::from("/dev/dri").join(&name);
            let st = rustix::fs::stat(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            return Ok((p, st.st_rdev));
        }
    }
    Err(format!("no render node for {maj}:{min}"))
}

struct Slot {
    id: u64,
    buf: GbmBuffer,
    img: gpu::Image,
    wl: wayland_client::protocol::wl_buffer::WlBuffer,
    held: bool,
    used: bool,
}

impl Slot {
    fn destroy(self, gpu: &gpu::Gpu) {
        self.wl.destroy();
        gpu.destroy_image(self.img);
    }
}

#[derive(Default)]
struct Stats {
    commits: u64,
    bufferless_acks: u64,
    buffer_acks: u64,
    releases: u64,
    reuses: u64,
    reuse_fence_pending: u64,
    fence_pending_at_attach: u64,
    exhausted: u64,
    starvation: u64,
    realloc: u64,
    retired_on_release: u64,
    statics: u64,
    forced_pending_reuse: Option<bool>,
}

struct App {
    args: Args,
    host: Host,
    win: Window,
    gpu: gpu::Gpu,
    gbm: Gbm,
    texture: (GbmBuffer, gpu::Image),
    scene: Option<gpu::Scene>,
    accepted: Vec<(u32, u64)>,
    format: (u32, u64),
    mod_index: usize,
    acks: AckQueue,
    scale120: u32,
    slots: Vec<Slot>,
    /// Slots of an old size or modifier that the host still held; destroyed on their release.
    retired: Vec<Slot>,
    slow_reader: Option<slow_reader::SlowReader>,
    slot_px: (u32, u32),
    next_slot_id: u64,
    dirty: bool,
    frames_left: u64,
    frame: u64,
    awaiting_frame: Option<Instant>,
    last_commit: Option<Instant>,
    visible: bool,
    shown: Option<(u32, u32, Logical, u64)>,
    static_announced: bool,
    close: bool,
    start: Instant,
    stats: Stats,
}

impl App {
    fn px(&self) -> (u32, u32) {
        geometry::buffer_px(self.acks.target(), self.scale120, MAX_PX)
    }

    fn handle(&mut self, ev: HostEvent) {
        match ev {
            HostEvent::Configure {
                serial,
                width,
                height,
                states,
            } => {
                let before = self.acks.target();
                let t = self.acks.on_configure(serial, width, height);
                let kind = if self.shown.is_some_and(|s| s.2 == t) {
                    "state-only"
                } else {
                    "resize"
                };
                println!(
                    "configure serial={serial} size={width}x{height} states={states:?} -> target {}x{} ({kind})",
                    t.0, t.1
                );
                if t != before || self.shown.is_none_or(|s| s.2 != t) {
                    self.restart_animation();
                }
            }
            HostEvent::PreferredScale(s) => {
                println!("preferred_scale {s} ({:.3})", s as f64 / 120.0);
                if s != self.scale120 {
                    self.scale120 = s;
                    self.restart_animation();
                }
            }
            HostEvent::Entered(o) => {
                println!("enter {o} t_ms={}", self.start.elapsed().as_millis());
                self.visible = self.host.visible();
            }
            HostEvent::Left(o) => {
                println!("leave {o} t_ms={}", self.start.elapsed().as_millis());
                self.visible = self.host.visible();
            }
            HostEvent::FrameDone(seq) => {
                self.awaiting_frame = None;
                if self.frames_left == 0 {
                    println!("frame_done seq={seq}");
                }
            }
            HostEvent::Released(id) => {
                self.stats.releases += 1;
                if let Some(s) = self.slots.iter_mut().find(|s| s.id == id) {
                    s.held = false;
                } else if let Some(i) = self.retired.iter().position(|s| s.id == id) {
                    self.retired.swap_remove(i).destroy(&self.gpu);
                    self.stats.retired_on_release += 1;
                    println!("retired slot={id} destroyed on release");
                }
            }
            HostEvent::CloseRequested => {
                println!("close requested");
                self.close = true;
            }
        }
    }

    fn restart_animation(&mut self) {
        self.dirty = true;
        self.frames_left = if self.args.anim_frames == 0 {
            u64::MAX
        } else {
            self.args.anim_frames
        };
        self.static_announced = false;
    }

    fn reallocate_if_needed(&mut self) -> Result<(), String> {
        let px = self.px();
        if self.slot_px == px
            && self
                .slots
                .first()
                .is_none_or(|s| s.buf.modifier == self.format.1)
            && self.scene.is_some()
        {
            return Ok(());
        }
        self.gpu.wait_idle();
        let mut retired = 0;
        for s in self.slots.drain(..) {
            if s.held {
                self.retired.push(s);
                retired += 1;
            } else {
                s.destroy(&self.gpu);
            }
        }
        if let Some(sc) = self.scene.take() {
            self.gpu.destroy_scene(sc);
        }
        self.scene = Some(self.gpu.create_scene(px.0, px.1)?);
        self.slot_px = px;
        self.stats.realloc += 1;
        println!(
            "realloc buffers {}x{} {} {} (held slots retired until release: {retired})",
            px.0,
            px.1,
            fourcc_name(self.format.0),
            mod_name(self.format.1)
        );
        Ok(())
    }

    fn free_slot(&mut self) -> Result<Option<usize>, String> {
        if let Some(i) = self.slots.iter().position(|s| !s.held) {
            return Ok(Some(i));
        }
        if self.slots.len() >= SLOT_CAP {
            return Ok(None);
        }
        let (w, h) = self.slot_px;
        let buf = self.gbm.allocate(
            w,
            h,
            self.format.0,
            self.format.1,
            gbm::BufferObjectFlags::RENDERING,
        )?;
        let img = self
            .gpu
            .import(&buf, vk::ImageUsageFlags::COLOR_ATTACHMENT)?;
        self.next_slot_id += 1;
        let wl = self.host.create_buffer(&buf, self.next_slot_id);
        println!(
            "slot {} allocated {}x{} planes={:?}",
            self.next_slot_id, w, h, buf.planes
        );
        self.slots.push(Slot {
            id: self.next_slot_id,
            buf,
            img,
            wl,
            held: false,
            used: false,
        });
        Ok(Some(self.slots.len() - 1))
    }

    fn render(&mut self) -> Result<bool, String> {
        self.reallocate_if_needed()?;
        let Some(i) = self.free_slot()? else {
            self.stats.exhausted += 1;
            return Ok(false);
        };
        let (w, h) = self.slot_px;
        // Control: on the last frame of an animation, a slow reader on another device holds the
        // released buffer, so the reuse must really wait on the exported fence.
        let slow = match &mut self.slow_reader {
            Some(r)
                if self.slots[i].used
                    && self.frames_left == 1
                    && self.stats.forced_pending_reuse.is_none() =>
            {
                let f = r.pass()?;
                dmabuf_sync::attach_read_fence(self.slots[i].buf.fd.as_fd(), f.as_fd())
                    .map_err(|e| format!("IMPORT_SYNC_FILE(READ): {e}"))?;
                Some(f)
            }
            _ => None,
        };
        let wait = if self.slots[i].used {
            let f = dmabuf_sync::fence_before_write(self.slots[i].buf.fd.as_fd())
                .map_err(|e| format!("EXPORT_SYNC_FILE: {e}"))?;
            let pending = !dmabuf_sync::signaled(f.as_fd());
            self.stats.reuses += 1;
            self.stats.reuse_fence_pending += pending as u64;
            let skip = slow.is_some() && self.args.skip_forced_wait;
            println!(
                "reuse slot={} export_sync_file(WRITE) pending={pending} -> {}",
                self.slots[i].id,
                if skip {
                    "NOT waited (negative control)"
                } else {
                    "GPU wait"
                }
            );
            (!skip).then_some(f)
        } else {
            None
        };
        let ops = pattern::scene(w, h, self.frame);
        let sub = self.gpu.render(
            &self.slots[i].img,
            self.scene.as_ref().unwrap(),
            &self.texture.1,
            &ops,
            wait,
        )?;
        let pending_at_attach = match &sub.fence {
            Some(f) => {
                let pending = !dmabuf_sync::signaled(f.as_fd());
                dmabuf_sync::attach_write_fence(self.slots[i].buf.fd.as_fd(), f.as_fd())
                    .map_err(|e| format!("IMPORT_SYNC_FILE: {e}"))?;
                pending
            }
            None => false,
        };
        self.stats.fence_pending_at_attach += pending_at_attach as u64;
        if let Some(busy) = slow {
            self.check_forced_wait(self.slots[i].id, busy, sub.fence.as_ref())?;
        }
        let dst = self.acks.target();
        let ack = self.acks.plan_commit(dst);
        let seq = self
            .host
            .commit_buffer(&self.win, &self.slots[i].wl, (w, h), dst, ack);
        self.acks.committed(dst, ack);
        self.stats.commits += 1;
        self.stats.buffer_acks += ack.is_some() as u64;
        let slot = &mut self.slots[i];
        slot.held = true;
        slot.used = true;
        println!(
            "commit seq={seq} t_ms={} frame={} slot={} buffer={w}x{h} dst={}x{} scale={} ack={ack:?} timeline={} fence_pending_at_attach={pending_at_attach}",
            self.start.elapsed().as_millis(),
            self.frame,
            slot.id,
            dst.0,
            dst.1,
            self.scale120,
            sub.value
        );
        self.shown = Some((w, h, dst, self.frame));
        self.frame += 1;
        self.awaiting_frame = Some(Instant::now());
        self.last_commit = Some(Instant::now());
        Ok(true)
    }

    /// Records whether the reuse's submission finished only after the slow reader's pass did.
    fn check_forced_wait(
        &mut self,
        slot: u64,
        busy: std::os::fd::OwnedFd,
        reuse: Option<&std::os::fd::OwnedFd>,
    ) -> Result<(), String> {
        let t0 = Instant::now();
        let ok = match reuse {
            Some(reuse) => {
                let t = dmabuf_sync::signal_times(
                    &[busy.as_fd(), reuse.as_fd()],
                    Duration::from_secs(5),
                )
                .map_err(|e| format!("forced reuse: {e}"))?;
                let ms = |x: Instant| (x - t0).as_secs_f64() * 1e3;
                let ok = t[1] >= t[0];
                println!(
                    "forced_pending_reuse slot={slot} busy_signaled_ms={:.2} reuse_done_ms={:.2} reuse_after_busy={ok}",
                    ms(t[0]),
                    ms(t[1])
                );
                ok
            }
            None => {
                println!(
                    "forced_pending_reuse slot={slot} reuse fence already signaled at submit reuse_after_busy=false"
                );
                false
            }
        };
        self.stats.forced_pending_reuse = Some(ok);
        Ok(())
    }

    fn announce_static(&mut self) -> Result<(), String> {
        let Some((w, h, dst, frame)) = self.shown else {
            return Ok(());
        };
        self.stats.statics += 1;
        let n = self.stats.statics;
        if let Some(dir) = &self.args.expected_dir {
            let img = pattern::rasterize(&pattern::scene(w, h, frame), w, h);
            let tmp = dir.join(format!("expected-{n}.ppm.part"));
            std::fs::write(&tmp, pattern::ppm(&img, w, h)).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, dir.join(format!("expected-{n}.ppm")))
                .map_err(|e| e.to_string())?;
        }
        println!(
            "STATIC n={n} buffer={w}x{h} dst={}x{} scale={} format={} modifier={} frame={frame}",
            dst.0,
            dst.1,
            self.scale120,
            fourcc_name(self.format.0),
            mod_name(self.format.1)
        );
        self.static_announced = true;
        Ok(())
    }

    /// One pacing decision after the host events of an iteration were applied.
    fn step(&mut self, now: Instant) -> Result<(), String> {
        if !self.acks.configured() {
            return Ok(());
        }
        if let Some(t) = self.awaiting_frame
            && now - t > STARVATION
        {
            println!("frame done starvation: treating as done");
            self.stats.starvation += 1;
            self.awaiting_frame = None;
        }
        let throttled =
            !self.visible && self.last_commit.is_some_and(|t| now - t < HIDDEN_INTERVAL);
        let animate = self.frames_left > 0 && self.awaiting_frame.is_none() && !throttled;
        if self.dirty || animate {
            if self.render()? {
                self.dirty = false;
                self.frames_left = self.frames_left.saturating_sub(1);
            }
        } else if let Some(s) = self.acks.bufferless_ack() {
            self.host.commit_without_buffer(&self.win, s);
            self.acks.bufferless_committed(Some(s));
            self.stats.bufferless_acks += 1;
            println!("bufferless commit ack={s}");
        }
        if !self.static_announced
            && !self.dirty
            && self.frames_left == 0
            && self.awaiting_frame.is_none()
            && self.acks.pending_len() == 0
        {
            self.announce_static()?;
        }
        Ok(())
    }

    fn next_modifier(&mut self) {
        let mods: Vec<u64> = self
            .args
            .modifiers
            .iter()
            .copied()
            .filter(|&m| choose_host_format(&self.accepted, &PREFER, m).is_some())
            .collect();
        if mods.len() < 2 {
            return;
        }
        self.mod_index = (self.mod_index + 1) % mods.len();
        self.format = choose_host_format(&self.accepted, &PREFER, mods[self.mod_index]).unwrap();
        let title = format!(
            "kokeWM nested spike [{} {}]",
            fourcc_name(self.format.0),
            mod_name(self.format.1)
        );
        self.host.set_title(&self.win, &title);
        println!("switch modifier -> {}", mod_name(self.format.1));
        self.restart_animation();
    }
}

fn fill_texture(buf: &GbmBuffer) -> Result<(), String> {
    let stride = buf.planes[0].1 as usize;
    let len = stride * buf.height as usize;
    // SAFETY: maps exactly the LINEAR BO's first plane; the mapping is only used within this scope.
    unsafe {
        let map = rustix::mm::mmap(
            std::ptr::null_mut(),
            len,
            rustix::mm::ProtFlags::READ | rustix::mm::ProtFlags::WRITE,
            rustix::mm::MapFlags::SHARED,
            &buf.fd,
            0,
        )
        .map_err(|e| format!("mmap texture: {e}"))?;
        let px = std::slice::from_raw_parts_mut(map as *mut u8, len);
        let sync = dmabuf_sync::cpu_write_begin(buf.fd.as_fd())
            .map_err(|e| format!("DMA_BUF_IOCTL_SYNC(START|WRITE): {e}"));
        if sync.is_ok() {
            for y in 0..buf.height {
                for x in 0..buf.width {
                    let [r, g, b] = pattern::texel(x, y);
                    let o = y as usize * stride + x as usize * 4;
                    px[o..o + 4].copy_from_slice(&[b, g, r, 255]);
                }
            }
        }
        let end = sync.and_then(|()| {
            dmabuf_sync::cpu_write_end(buf.fd.as_fd())
                .map_err(|e| format!("DMA_BUF_IOCTL_SYNC(END|WRITE): {e}"))
        });
        rustix::mm::munmap(map, len).map_err(|e| e.to_string())?;
        end?;
    }
    Ok(())
}

fn run(args: Args) -> Result<i32, (i32, String)> {
    let fail5 = |e: String| (5, e);
    let fail1 = |e: String| (1, e);
    let mut host = Host::connect().map_err(|e| fail5(e.to_string()))?;
    let hf = host.formats().map_err(|e| fail5(e.to_string()))?;
    println!(
        "host: main_device {}:{} main-device tranche pairs {}",
        rustix::fs::major(hf.main_device),
        rustix::fs::minor(hf.main_device),
        hf.pairs.len()
    );
    for f in PREFER {
        let mods: Vec<&str> = hf
            .pairs
            .iter()
            .filter(|p| p.0 == f)
            .map(|p| {
                MODIFIERS
                    .iter()
                    .find(|m| m.1 == p.1)
                    .map(|m| m.0)
                    .unwrap_or("other")
            })
            .collect();
        println!("host: {} modifiers {mods:?}", fourcc_name(f));
    }
    let (node, rdev) = render_node(hf.main_device).map_err(fail5)?;
    println!("render node {}", node.display());
    let gpu = gpu::Gpu::new(rdev, args.validation).map_err(fail1)?;
    let renderable = gpu.renderable_modifiers();
    let gbm = Gbm::open(&node).map_err(|e| fail1(e.to_string()))?;
    // Probe every modifier of the S2 matrix (evidence), then present with the requested one(s).
    let all: Vec<u64> = MODIFIERS.iter().map(|m| m.1).collect();
    let candidates = host_candidates(&hf, &renderable, &all, &PREFER);
    let mut probe_bufs = Vec::new();
    for &(f, m) in &candidates {
        match gbm.allocate(64, 64, f, m, gbm::BufferObjectFlags::RENDERING) {
            Ok(b) => probe_bufs.push(b),
            Err(e) => println!("probe: skip {} {}: {e}", fourcc_name(f), mod_name(m)),
        }
    }
    let refs: Vec<&GbmBuffer> = probe_bufs.iter().collect();
    let results = host.probe(&refs).map_err(|e| fail5(e.to_string()))?;
    let mut accepted = Vec::new();
    for (b, ok) in probe_bufs.iter().zip(&results) {
        println!(
            "probe: {} {} planes={} -> {}",
            fourcc_name(b.fourcc),
            mod_name(b.modifier),
            b.planes.len(),
            if *ok { "created" } else { "failed" }
        );
        if *ok {
            accepted.push((b.fourcc, b.modifier));
        }
    }
    drop(probe_bufs);
    let format = args
        .modifiers
        .iter()
        .find_map(|&m| choose_host_format(&accepted, &PREFER, m))
        .ok_or_else(|| {
            fail5(format!(
                "no accepted host format among {:?}",
                args.modifiers
                    .iter()
                    .map(|&m| mod_name(m))
                    .collect::<Vec<_>>()
            ))
        })?;
    println!("chosen: {} {}", fourcc_name(format.0), mod_name(format.1));

    let tex_buf = gbm
        .allocate(
            pattern::TEX,
            pattern::TEX,
            DRM_FORMAT_ARGB8888,
            0,
            gbm::BufferObjectFlags::RENDERING,
        )
        .map_err(fail1)?;
    fill_texture(&tex_buf).map_err(fail1)?;
    let tex_img = gpu
        .import(&tex_buf, vk::ImageUsageFlags::SAMPLED)
        .map_err(fail1)?;

    let title = format!(
        "kokeWM nested spike [{} {}]",
        fourcc_name(format.0),
        mod_name(format.1)
    );
    let slow_reader = if args.force_pending_reuse {
        Some(slow_reader::SlowReader::new(rdev, args.validation, SLOW_READER_PASS).map_err(fail1)?)
    } else {
        None
    };
    let win = host.open_window(&title, "kokewm-nested-spike");
    let mut app = App {
        acks: AckQueue::new(args.initial),
        args,
        host,
        win,
        gpu,
        gbm,
        texture: (tex_buf, tex_img),
        scene: None,
        accepted,
        format,
        mod_index: 0,
        scale120: 120,
        slots: Vec::new(),
        retired: Vec::new(),
        slow_reader,
        slot_px: (0, 0),
        next_slot_id: 0,
        dirty: false,
        frames_left: 0,
        frame: 0,
        awaiting_frame: None,
        last_commit: None,
        visible: false,
        shown: None,
        static_announced: false,
        close: false,
        start: Instant::now(),
        stats: Stats::default(),
    };
    let start = Instant::now();
    let mut last_cycle = Instant::now();
    let result = loop {
        let timeout = if app.awaiting_frame.is_some() || (!app.visible && app.frames_left > 0) {
            Duration::from_millis(100)
        } else {
            Duration::from_secs(1)
        };
        let events = match app.host.dispatch(timeout) {
            Ok(e) => e,
            Err(e) => break Err((5, format!("host lost: {e}"))),
        };
        for ev in events {
            app.handle(ev);
        }
        if app.close {
            break Ok(0);
        }
        let now = Instant::now();
        if app.args.exit_after.is_some_and(|d| now - start >= d) {
            println!("exit-after reached");
            break Ok(0);
        }
        if app.args.modifiers.len() > 1 && now - last_cycle >= app.args.cycle {
            last_cycle = now;
            app.next_modifier();
        }
        if let Err(e) = app.step(now) {
            break Err((1, e));
        }
    };
    app.gpu.wait_idle();
    for s in app.slots.drain(..).chain(app.retired.drain(..)) {
        s.destroy(&app.gpu);
    }
    drop(app.slow_reader.take());
    if let Some(sc) = app.scene.take() {
        app.gpu.destroy_scene(sc);
    }
    let (tb, ti) = app.texture;
    app.gpu.destroy_image(ti);
    drop(tb);
    let _ = app.host.roundtrip();
    let s = &app.stats;
    println!(
        "SUMMARY commits={} buffer_acks={} bufferless_acks={} releases={} reuses={} reuse_fence_pending={} fence_pending_at_attach={} exhausted={} starvation={} realloc={} retired_on_release={} statics={} forced_pending_reuse={}",
        s.commits,
        s.buffer_acks,
        s.bufferless_acks,
        s.releases,
        s.reuses,
        s.reuse_fence_pending,
        s.fence_pending_at_attach,
        s.exhausted,
        s.starvation,
        s.realloc,
        s.retired_on_release,
        s.statics,
        match s.forced_pending_reuse {
            None => "not-run",
            Some(true) => "waited",
            Some(false) => "NOT-WAITED",
        }
    );
    drop(app.gpu);
    let v = gpu::validation_count();
    println!("validation messages counted: {v}");
    match result {
        Ok(0) if v > 0 => Ok(2),
        r => r,
    }
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("nested-spike: {e}");
            std::process::exit(64);
        }
    };
    let code = match run(args) {
        Ok(c) => c,
        Err((c, e)) => {
            eprintln!("nested-spike: {e}");
            c
        }
    };
    std::process::exit(code);
}
