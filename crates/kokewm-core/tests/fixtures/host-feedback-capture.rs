// SPDX-License-Identifier: GPL-3.0-or-later
//! Captures the host's default linux-dmabuf feedback (format table bytes and events).
//! Binds only the registry and zwp_linux_dmabuf_v1; creates no surface and binds no output.
//!
//! Not part of any build: see `README.md` next to this file for how to run it.
use std::io::Write;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_dmabuf_feedback_v1 as fb, zwp_linux_dmabuf_v1 as dm,
};

#[derive(Default)]
struct St {
    table: Vec<u8>,
    events: Vec<String>,
    done: bool,
}
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for St {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<dm::ZwpLinuxDmabufV1, ()> for St {
    fn event(
        _: &mut Self,
        _: &dm::ZwpLinuxDmabufV1,
        _: dm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
fn dev(d: &[u8]) -> u64 {
    u64::from_ne_bytes(d.try_into().expect("dev_t is 8 bytes"))
}
impl Dispatch<fb::ZwpLinuxDmabufFeedbackV1, ()> for St {
    fn event(
        s: &mut Self,
        _: &fb::ZwpLinuxDmabufFeedbackV1,
        e: fb::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            fb::Event::FormatTable { fd, size } => {
                let mut buf = vec![0u8; size as usize];
                std::os::unix::fs::FileExt::read_exact_at(&std::fs::File::from(fd), &mut buf, 0)
                    .expect("read table");
                s.table = buf;
            }
            fb::Event::MainDevice { device } => {
                s.events.push(format!("main_device {}", dev(&device)))
            }
            fb::Event::TrancheTargetDevice { device } => s
                .events
                .push(format!("tranche_target_device {}", dev(&device))),
            fb::Event::TrancheFlags { flags } => {
                s.events.push(format!("tranche_flags {}", u32::from(flags)))
            }
            fb::Event::TrancheFormats { indices } => {
                let idx: Vec<String> = indices
                    .chunks_exact(2)
                    .map(|c| u16::from_ne_bytes([c[0], c[1]]).to_string())
                    .collect();
                s.events.push(format!("tranche_formats {}", idx.join(" ")));
            }
            fb::Event::TrancheDone => s.events.push("tranche_done".into()),
            fb::Event::Done => {
                s.events.push("done".into());
                s.done = true;
            }
            _ => {}
        }
    }
}
fn main() {
    let out = std::env::args()
        .nth(1)
        .expect("usage: capture <out-prefix>");
    let conn = Connection::connect_to_env().expect("connect");
    let (globals, mut q) = registry_queue_init::<St>(&conn).expect("registry");
    let qh = q.handle();
    let d: dm::ZwpLinuxDmabufV1 = globals.bind(&qh, 4..=4, ()).expect("dmabuf v4");
    let f = d.get_default_feedback(&qh, ());
    let mut st = St::default();
    while !st.done {
        q.blocking_dispatch(&mut st).expect("dispatch");
    }
    f.destroy();
    d.destroy();
    conn.flush().ok();
    std::fs::write(format!("{out}.bin"), &st.table).expect("write bin");
    let mut ev = std::fs::File::create(format!("{out}.events")).expect("create events");
    for l in &st.events {
        writeln!(ev, "{l}").unwrap();
    }
    eprintln!("table {} bytes, {} events", st.table.len(), st.events.len());
}
