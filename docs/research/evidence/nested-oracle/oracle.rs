// SPDX-License-Identifier: GPL-3.0-or-later
// Scratch: check whether a wlroots host composites a fullscreen-tiled buffer 1:1 (grim == buffer).
use std::io::Write;
use wayland_client::{protocol::{wl_registry, wl_compositor::WlCompositor, wl_surface::WlSurface, wl_shm::{self, WlShm}, wl_shm_pool::WlShmPool, wl_buffer::WlBuffer}, Connection, Dispatch, QueueHandle, Proxy};
use wayland_protocols::xdg::shell::client::{xdg_wm_base::{self, XdgWmBase}, xdg_surface::{self, XdgSurface}, xdg_toplevel::{self, XdgToplevel}};
use wayland_protocols::wp::fractional_scale::v1::client::{wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, wp_fractional_scale_v1::{self, WpFractionalScaleV1}};
use wayland_protocols::wp::viewporter::client::{wp_viewporter::WpViewporter, wp_viewport::WpViewport};

#[derive(Default)] struct S { g: Vec<(String,u32,u32)>, cfg: Option<(i32,i32)>, serial: Option<u32>, scale: u32, dirty: bool }
macro_rules! noop { ($($t:ty),*) => { $(impl Dispatch<$t, ()> for S { fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {} })* } }
noop!(WlCompositor, WlSurface, WlShm, WlShmPool, WlBuffer, WpFractionalScaleManagerV1, WpViewporter, WpViewport);
impl Dispatch<wl_registry::WlRegistry, ()> for S { fn event(s: &mut Self, _: &wl_registry::WlRegistry, e: wl_registry::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) { if let wl_registry::Event::Global{name,interface,version}=e { s.g.push((interface,version,name)); } } }
impl Dispatch<XdgWmBase, ()> for S { fn event(_: &mut Self, b: &XdgWmBase, e: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) { if let xdg_wm_base::Event::Ping{serial}=e { b.pong(serial); } } }
impl Dispatch<XdgSurface, ()> for S { fn event(s: &mut Self, _: &XdgSurface, e: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) { if let xdg_surface::Event::Configure{serial}=e { eprintln!("xs configure {serial}"); s.serial=Some(serial); s.dirty=true; } } }
impl Dispatch<XdgToplevel, ()> for S { fn event(s: &mut Self, _: &XdgToplevel, e: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) { if let xdg_toplevel::Event::Configure{width,height,..}=e { eprintln!("tl configure {width}x{height}"); s.cfg=Some(if width>0 && height>0 {(width,height)} else {(640,480)}); } } }
impl Dispatch<WpFractionalScaleV1, ()> for S { fn event(s: &mut Self, _: &WpFractionalScaleV1, e: wp_fractional_scale_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) { if let wp_fractional_scale_v1::Event::PreferredScale{scale}=e { eprintln!("scale {scale}"); if s.scale!=scale { s.scale=scale; s.dirty=true; } } } }
fn px(l: i32, sc: u32) -> i32 { ((l as i64 * sc as i64 * 2 + 120) / 240) as i32 } // round half up (positive)
fn main() {
    let out = std::env::args().nth(1).unwrap();
    let conn = Connection::connect_to_env().unwrap();
    let mut q = conn.new_event_queue(); let qh = q.handle();
    let reg = conn.display().get_registry(&qh, ());
    let mut s = S { scale: 120, ..Default::default() };
    q.roundtrip(&mut s).unwrap();
    let find = |n: &str| s.g.iter().find(|g| g.0==n).map(|g| (g.2, g.1)).unwrap();
    let comp: WlCompositor = reg.bind(find("wl_compositor").0, 4, &qh, ());
    let shm: WlShm = reg.bind(find("wl_shm").0, 1, &qh, ());
    let wm: XdgWmBase = reg.bind(find("xdg_wm_base").0, 1, &qh, ());
    let fsm: WpFractionalScaleManagerV1 = reg.bind(find("wp_fractional_scale_manager_v1").0, 1, &qh, ());
    let vp: WpViewporter = reg.bind(find("wp_viewporter").0, 1, &qh, ());
    let surf = comp.create_surface(&qh, ());
    let _fs = fsm.get_fractional_scale(&surf, &qh, ());
    let view = vp.get_viewport(&surf, &qh, ());
    let xs = wm.get_xdg_surface(&surf, &qh, ()); let tl = xs.get_toplevel(&qh, ()); tl.set_title("oracle".into());
    surf.commit();
    let dir = std::path::Path::new(&out).parent().unwrap().to_path_buf();
    let mut last = (0,0);
    let mut keep: Vec<(WlBuffer, WlShmPool)> = vec![];
    for _ in 0..40 {
        q.roundtrip(&mut s).unwrap();
        if s.dirty { if let (Some(serial), Some((w,h))) = (s.serial, s.cfg) { s.serial=None; xs.ack_configure(serial); s.dirty=false;
            let (bw,bh) = (px(w,s.scale), px(h,s.scale));
            let path = dir.join("shm.bin"); let f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
            let mut data = Vec::with_capacity((bw*bh*4) as usize);
            for y in 0..bh { for x in 0..bw { let (r,g,b)=(((x*7+y*13)&255) as u8, ((x^y)&255) as u8, ((x*y)&255) as u8); data.extend_from_slice(&[b,g,r,255]); } }
            (&f).write_all(&data).unwrap();
            let pool = shm.create_pool(std::os::fd::AsFd::as_fd(&f), bw*bh*4, &qh, ());
            let buf = pool.create_buffer(0, bw, bh, bw*4, wl_shm::Format::Xrgb8888, &qh, ());
            view.set_destination(w, h);
            surf.attach(Some(&buf), 0, 0); surf.damage_buffer(0,0,bw,bh); surf.commit();
            keep.push((buf,pool)); last=(bw,bh);
            let mut ppm = format!("P6\n{bw} {bh}\n255\n").into_bytes();
            for p in data.chunks(4) { ppm.extend_from_slice(&[p[2],p[1],p[0]]); }
            std::fs::write(&out, ppm).unwrap();
            eprintln!("logical {w}x{h} scale {} buffer {bw}x{bh}", s.scale);
        } }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    eprintln!("final {:?}", last);
    std::thread::sleep(std::time::Duration::from_millis(500));
}
