// SPDX-License-Identifier: GPL-3.0-or-later
//! The fd pressure's levels (L0) and its lines through a compositor (L2; judgment-log 135,
//! F2).

use std::time::Duration;

use koke_time::MonoTime;

use super::{FdPressure, FdSample, PressureChange, SHED_EVERY};

const LIMIT: u64 = 20_000;

fn sample(open: u64) -> FdSample {
    FdSample { open, limit: LIMIT }
}

/// J-10121: a level is told once per rise past it (the highest one passed), and again only
/// after the count fell 5 points below it; the fall to 45 % after a level was told is told.
#[test]
fn each_level_is_told_once_per_rise() {
    let mut pressure = FdPressure::default();
    let mut seen = |open| pressure.observe(sample(open));

    assert_eq!(seen(9_999), None, "below half");
    assert_eq!(seen(10_000), Some(PressureChange::Rose(50)));
    assert_eq!(seen(10_000), None, "once");
    assert_eq!(seen(14_999), None);
    assert_eq!(seen(15_000), Some(PressureChange::Rose(75)));
    assert_eq!(
        seen(13_000),
        None,
        "65 %: 75 is told again, nothing to tell"
    );
    assert_eq!(seen(9_001), None, "above 45 %");
    assert_eq!(seen(9_000), Some(PressureChange::Eased));
    assert_eq!(seen(9_000), None, "eased once");
    assert_eq!(seen(10_000), Some(PressureChange::Rose(50)), "again");
    assert_eq!(
        seen(18_000),
        Some(PressureChange::Rose(90)),
        "75 and 90 at once"
    );
    assert_eq!(seen(19_999), None);
}

/// A jump past every level is one line, of the highest.
#[test]
fn a_jump_past_every_level_is_told_once() {
    let mut pressure = FdPressure::default();

    assert_eq!(pressure.observe(sample(0)), None);
    assert_eq!(
        pressure.observe(sample(19_000)),
        Some(PressureChange::Rose(90))
    );
    assert_eq!(pressure.observe(sample(20_000)), None);
}

/// judgment-log 135.7: at the limit is 16 fds or fewer below it (an unlimited limit of 0
/// open is at it too: nothing can be opened).
#[test]
fn a_sample_within_sixteen_fds_of_its_limit_is_at_it() {
    assert!(sample(LIMIT).at_the_limit());
    assert!(sample(LIMIT - 16).at_the_limit());
    assert!(!sample(LIMIT - 17).at_the_limit());
    assert!(!sample(10_000).at_the_limit());
    assert!(
        sample(LIMIT + 3).at_the_limit(),
        "past it (a lowered limit)"
    );
}

/// judgment-log 135.7: at 90 % a shed that ends no client is told as an ERROR once; again
/// only once the count fell 5 points below 90 % and rose to it again.
#[test]
fn a_shed_that_ends_none_is_told_once_per_rise_to_ninety_percent() {
    let mut pressure = FdPressure::default();
    assert_eq!(
        pressure.observe(sample(18_000)),
        Some(PressureChange::Rose(90))
    );

    assert!(pressure.tell_none_ended(), "the first");
    assert!(!pressure.tell_none_ended(), "the next ones are quiet");
    assert_eq!(pressure.observe(sample(17_001)), None, "above 85 %");
    assert!(!pressure.tell_none_ended(), "still the same rise");
    assert_eq!(pressure.observe(sample(17_000)), None, "85 %: 90 re-armed");
    assert_eq!(
        pressure.observe(sample(18_000)),
        Some(PressureChange::Rose(90))
    );
    assert!(pressure.tell_none_ended(), "a new rise");
}

/// G1c-fd-5 (W8): the shed is due at 90 % at most once per 10 s: not again 1 ns before
/// 10 s passed since the last, again once they have; never below 90 %.
#[test]
fn the_shed_is_due_at_ninety_percent_at_most_once_per_ten_seconds() {
    let mut pressure = FdPressure::default();
    let t0 = MonoTime::from_since_origin(Duration::from_secs(100));
    let at = |since: Duration| t0.checked_add(since).expect("a time");

    assert!(!pressure.shed_due(sample(17_999), t0), "below 90 %");
    assert!(pressure.shed_due(sample(18_000), t0), "the first");
    assert!(
        !pressure.shed_due(sample(18_000), at(SHED_EVERY - Duration::from_nanos(1))),
        "1 ns before 10 s"
    );
    assert!(pressure.shed_due(sample(20_000), at(SHED_EVERY)), "at 10 s");
    assert!(
        !pressure.shed_due(sample(17_999), at(3 * SHED_EVERY)),
        "below 90 % when one would be due"
    );
}

#[test]
fn a_sample_reads_its_percent() {
    assert_eq!(sample(10_000).percent(), 50);
    assert_eq!(sample(19_999).percent(), 99);
    assert_eq!(FdSample { open: 3, limit: 0 }.percent(), 100);
}

/// The census's fd count is `stat`'s, which opens no fd: the listing's count but the one it
/// lists through. Run alone: the count of a quiet process.
#[test]
fn the_open_fds_are_the_listings_but_its_own() {
    crate::testkit::own_process::run_alone(
        module_path!(),
        "the_open_fds_are_the_listings_but_its_own",
        || {
            let open = super::open_fds();
            let listed = std::fs::read_dir("/proc/self/fd").unwrap().count();
            assert_eq!(open, Some(u64::try_from(listed).unwrap() - 1));
        },
    );
}

/// C6-6 (judgment-log 145): where `stat` does not count the fds (its size is 0 before Linux
/// 6.2), the count lists them through a directory kept open since the first count, so that a
/// count at the limit needs no new fd: it is the table's (7.3's `stat` tells it here). Run
/// alone: it fills its fd table.
#[test]
fn a_listing_at_the_limit_needs_no_new_fd() {
    crate::testkit::own_process::run_alone(
        module_path!(),
        "a_listing_at_the_limit_needs_no_new_fd",
        || {
            let no_stat = || Some(0);
            let at_start = super::open_fds_counted_by(no_stat);
            let table = crate::testkit::fd_table::FullFdTable::fill();
            let at_the_limit = super::open_fds_counted_by(no_stat);
            let counted = super::open_fds();
            drop(table);

            assert!(at_start.is_some(), "a count with room");
            assert!(counted.is_some(), "stat's count at the limit");
            assert_eq!(
                at_the_limit, counted,
                "the listing at the limit, against stat's"
            );
        },
    );
}

/// The warning through a compositor (L2).
#[cfg(feature = "testkit")]
mod fixture_tests {
    use std::os::fd::OwnedFd;
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};

    use smithay::reexports::wayland_server::backend::ClientId;

    use crate::app::census_keys::{CLIENTS, DMABUF_BUFFERS};
    use crate::app::fd_pressure::FdSample;
    use crate::testkit::client::{DMABUF_PLANE_LEN, DmabufCreate, TestClient};
    use crate::testkit::fixture::Fixture;
    use crate::testkit::log_capture::capture;

    fn plane() -> std::os::fd::OwnedFd {
        let fd = rustix::fs::memfd_create("fd-pressure", rustix::fs::MemfdFlags::CLOEXEC)
            .expect("a memfd");
        rustix::fs::ftruncate(&fd, DMABUF_PLANE_LEN).expect("its size");
        fd
    }

    fn create(fixture: &mut Fixture, client: &mut TestClient, n: usize) {
        for _ in 0..n {
            client
                .create_dmabuf(plane(), DmabufCreate::Immediate)
                .expect("a dmabuf");
        }
        fixture.roundtrip(client).expect("a roundtrip");
    }

    /// `n` dmabufs whose params `client` destroys once created, as Mesa and the toolkits do:
    /// its plane fds alone are held.
    fn create_discarding_params(fixture: &mut Fixture, client: &mut TestClient, n: usize) {
        for _ in 0..n {
            client
                .create_dmabuf(plane(), DmabufCreate::ImmediateDiscardingParams)
                .expect("a dmabuf");
        }
        fixture.roundtrip(client).expect("a roundtrip");
    }

    /// `n` wl_shm pools of `client`, no buffer made of them: an fd of kokeWM's each.
    fn create_pools(fixture: &mut Fixture, client: &mut TestClient, n: usize) {
        let file: OwnedFd = plane();
        for _ in 0..n {
            client.create_shm_pool(&file, 4096).expect("a pool");
        }
        fixture.roundtrip(client).expect("a roundtrip");
    }

    /// The message of the budget's `no_memory` for `fds` past `budget`.
    fn past_budget(fds: u64, budget: u64) -> String {
        format!("too many file descriptors held for this client's objects: {fds} (limit {budget})")
    }

    /// The clients on `fixture`'s display, killed ones left out.
    fn clients(fixture: &mut Fixture) -> Vec<ClientId> {
        let mut clients = Vec::new();
        fixture
            .state_mut()
            .display
            .backend_handle()
            .with_all_clients(|client| clients.push(client));
        clients
    }

    /// F2 (J-10121): half the limit open is one WARN with the counts and the clients holding
    /// the most live dmabufs by pid, the most first, each with its buffers by release state
    /// (F3, J-10125: none was attached; memfds tell no references, so none is sampled); the
    /// next sample at the same count is quiet.
    #[test]
    fn half_the_limit_open_warns_with_the_clients_holding_the_most_dmabufs() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut most = fixture.connect().expect("a client");
        let mut fewer = fixture.connect().expect("a client");
        create(&mut fixture, &mut most, 3);
        create(&mut fixture, &mut fewer, 1);
        let half = FdSample {
            open: 10_000,
            limit: 20_000,
        };

        let ((), log) = capture(|| {
            fixture.state_mut().fds_sampled(half);
            fixture.state_mut().fds_sampled(half);
        });

        let lines = log.lines("open files near the limit");
        assert_eq!(lines.len(), 1, "{log:?}");
        let line = lines[0];
        assert_eq!(line.level, tracing::Level::WARN);
        let pid = std::process::id();
        for (name, value) in [
            ("level", "50".to_owned()),
            ("fds", "10000".to_owned()),
            ("limit", "20000".to_owned()),
            ("percent", "50".to_owned()),
            ("dmabuf_buffers", "4".to_owned()),
            (
                "top",
                format!(
                    "pid:{pid},live:3,never:3,unreleased:0,released_idle:0,queued:0,\
                     orphan_held:0,fds:3,bytes:{},per_bo_max:1,freed:0/0;pid:{pid},live:1,\
                     never:1,unreleased:0,released_idle:0,queued:0,orphan_held:0,fds:1,\
                     bytes:{DMABUF_PLANE_LEN},per_bo_max:1,freed:0/0",
                    3 * DMABUF_PLANE_LEN
                ),
            ),
        ] {
            assert_eq!(line.field(name), Some(value.as_str()), "{name}: {line:?}");
        }
    }

    /// F2 (J-10121): 90 % is an ERROR; the fall to 45 % an INFO.
    #[test]
    fn ninety_percent_is_an_error_and_the_ease_is_told() {
        let mut fixture = Fixture::new().expect("a fixture");
        let sample = |open| FdSample {
            open,
            limit: 20_000,
        };

        let ((), log) = capture(|| {
            fixture.state_mut().fds_sampled(sample(18_000));
            fixture.state_mut().fds_sampled(sample(9_000));
        });

        let near = log.lines("open files near the limit");
        assert_eq!(near.len(), 1, "{log:?}");
        assert_eq!(near[0].level, tracing::Level::ERROR);
        assert_eq!(near[0].field("level"), Some("90"));
        assert_eq!(near[0].field("top"), Some("none"));
        let eased = log.lines("open files eased below the levels");
        assert_eq!(eased.len(), 1, "{log:?}");
        assert_eq!(eased[0].level, tracing::Level::INFO);
        assert_eq!(eased[0].field("fds"), Some("9000"));
    }
    /// The interface, code and message of the protocol error that ended the client whose
    /// roundtrip (or settle, for a client already cleaned up: its sync would meet the
    /// closed end first) gave `result`.
    fn protocol_error(
        result: Result<(), crate::testkit::fixture::FixtureError>,
    ) -> (String, u32, String) {
        use crate::testkit::client::ClientError;
        use crate::testkit::fixture::FixtureError;
        use wayland_client::backend::WaylandError;
        match result {
            Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => {
                (e.object_interface, e.code, e.message)
            }
            other => panic!("not a protocol error: {other:?}"),
        }
    }

    /// F8 (J-10130): at 90 % of the limit, the client whose live dmabufs hold the most plane
    /// fds, a quarter of kokeWM's or more, is ended with `no_memory`; another client stays.
    /// G1c-fd-5 (W8): the client holds a quarter exactly (3 of 12: its params are destroyed,
    /// which the count of its objects would add).
    #[test]
    fn ninety_percent_ends_the_client_holding_a_quarter_of_the_fds() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut most = fixture.connect().expect("a client");
        let mut fewer = fixture.connect().expect("a client");
        create_discarding_params(&mut fixture, &mut most, 3);
        create_discarding_params(&mut fixture, &mut fewer, 1);

        let ((), log) = capture(|| {
            fixture.state_mut().fds_sampled(FdSample {
                open: 12,
                limit: 13,
            });
        });

        let ended = log
            .lines("kokeWM is out of open files: the client holding the most is ended (no_memory)");
        assert_eq!(ended.len(), 1, "{log:?}");
        assert_eq!(ended[0].level, tracing::Level::ERROR);
        let pid = std::process::id();
        assert!(
            ended[0]
                .field("holder")
                .is_some_and(|h| h.starts_with(&format!("pid:{pid},live:3,"))),
            "{:?}",
            ended[0]
        );
        assert!(
            ended[0]
                .field("objects")
                .is_some_and(|o| o.ends_with(",fds:0")),
            "the premise: no fd but the planes': {:?}",
            ended[0]
        );
        assert_eq!(
            protocol_error(fixture.roundtrip(&mut most)),
            (
                "wl_display".to_owned(),
                2,
                "kokeWM is out of file descriptors; this client holds the most".to_owned()
            )
        );
        fixture
            .roundtrip(&mut fewer)
            .expect("the other client stays");
    }

    /// F8 (J-10130): at 90 % with no client holding a quarter of kokeWM's fds, an ERROR tells
    /// so and no client is ended: the fds are not a client's. Told at most once per 10 s.
    #[test]
    fn ninety_percent_with_no_client_holding_a_quarter_ends_none() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        create(&mut fixture, &mut client, 3);
        let near = FdSample {
            open: 18_000,
            limit: 20_000,
        };

        let ((), log) = capture(|| {
            fixture.state_mut().fds_sampled(near);
            fixture.state_mut().fds_sampled(near);
        });

        let none = log.lines(
            "kokeWM is out of open files, and no client holds a quarter of them: none is ended",
        );
        assert_eq!(none.len(), 1, "{log:?}");
        assert_eq!(none[0].level, tracing::Level::ERROR);
        assert_eq!(none[0].field("fds"), Some("18000"));
        fixture.roundtrip(&mut client).expect("the client stays");
    }
    /// C6-2 (judgment-log 145): at 90 %, the client whose wl_shm pools hold a quarter of
    /// kokeWM's fds or more is ended, though it holds no dmabuf: the shed counts the fds of a
    /// client's objects, not its dmabuf wl_buffers' alone. The client of three dmabufs stays.
    #[test]
    fn ninety_percent_ends_the_client_whose_shm_pools_hold_a_quarter_of_the_fds() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut dmabufs = fixture.connect().expect("a client");
        let mut pools = fixture.connect().expect("a client");
        create_discarding_params(&mut fixture, &mut dmabufs, 3);
        create_pools(&mut fixture, &mut pools, 10);

        let ((), log) = capture(|| {
            fixture.sample_fds(FdSample {
                open: 14,
                limit: 15,
            });
        });

        let ended = log
            .lines("kokeWM is out of open files: the client holding the most is ended (no_memory)");
        assert_eq!(ended.len(), 1, "{log:?}");
        let pid = std::process::id();
        assert_eq!(
            ended[0].field("objects"),
            Some(
                format!(
                    "pid:{pid},shm_pools:10,shm_buffers:0,dmabuf_params:0,timelines:0,\
                 security_contexts:0,destroyed_buffer_fds:0,fds:10"
                )
                .as_str()
            ),
            "{:?}",
            ended[0]
        );
        assert_eq!(
            protocol_error(fixture.settle(&mut [&mut pools])),
            (
                "wl_display".to_owned(),
                2,
                "kokeWM is out of file descriptors; this client holds the most".to_owned()
            )
        );
        fixture
            .roundtrip(&mut dmabufs)
            .expect("the other client stays");
    }

    /// C6-2 (judgment-log 145): the same for the planes a client adds to dmabuf params that it
    /// never creates (two params of four planes: eight fds of kokeWM's).
    #[test]
    fn ninety_percent_ends_the_client_whose_dmabuf_params_hold_a_quarter_of_the_fds() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut dmabufs = fixture.connect().expect("a client");
        let mut params = fixture.connect().expect("a client");
        create_discarding_params(&mut fixture, &mut dmabufs, 3);
        for _ in 0..2 {
            let planes: Vec<OwnedFd> = (0..4).map(|_| plane()).collect();
            params.add_dmabuf_planes(&planes).expect("planes added");
        }
        fixture.roundtrip(&mut params).expect("a roundtrip");

        fixture.sample_fds(FdSample {
            open: 14,
            limit: 15,
        });

        assert_eq!(protocol_error(fixture.settle(&mut [&mut params])).1, 2);
        fixture
            .roundtrip(&mut dmabufs)
            .expect("the other client stays");
    }

    /// C6-2 (judgment-log 145): a client whose objects hold more fds than the budget (lowered
    /// to 8 here) is ended with `no_memory` at a sample, below any level of the limit; the
    /// client at the budget stays. The WARN tells its counts by pid.
    #[test]
    fn a_client_past_its_object_fds_budget_is_ended_at_a_sample() {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().set_object_fds_budget(8);
        let mut at_budget = fixture.connect().expect("a client");
        let mut over = fixture.connect().expect("a client");
        create_pools(&mut fixture, &mut at_budget, 8);
        create_pools(&mut fixture, &mut over, 9);

        let ((), log) = capture(|| {
            fixture.sample_fds(FdSample {
                open: 100,
                limit: 20_000,
            });
        });

        let ended =
            log.lines("a client is ended: past its budget of fds for its objects (no_memory)");
        assert_eq!(ended.len(), 1, "{log:?}");
        assert_eq!(ended[0].level, tracing::Level::WARN);
        let pid = std::process::id();
        assert_eq!(
            ended[0].field("objects"),
            Some(
                format!(
                    "pid:{pid},shm_pools:9,shm_buffers:0,dmabuf_params:0,timelines:0,\
                 security_contexts:0,destroyed_buffer_fds:0,fds:9"
                )
                .as_str()
            )
        );
        assert_eq!(
            protocol_error(fixture.settle(&mut [&mut over])),
            (
                "wl_display".to_owned(),
                2,
                "too many file descriptors held for this client's objects: 9 (limit 8)".to_owned()
            )
        );
        fixture
            .roundtrip(&mut at_budget)
            .expect("the client at the budget stays");
    }

    /// C6-3 (judgment-log 145): the client a shed ends goes at once, though it sends nothing
    /// more: its buffers leave the census before any other dispatch, so the next shed cannot
    /// pick it again.
    #[test]
    fn the_client_a_shed_ends_goes_at_once() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut most = fixture.connect().expect("a client");
        let mut fewer = fixture.connect().expect("a client");
        create(&mut fixture, &mut most, 3);
        create(&mut fixture, &mut fewer, 1);

        fixture.sample_fds(FdSample {
            open: 12,
            limit: 13,
        });

        assert_eq!(
            (
                fixture.census().count(CLIENTS),
                fixture.census().count(DMABUF_BUFFERS)
            ),
            (1, 1),
            "(clients, dmabufs) right after the shed"
        );
        fixture
            .roundtrip(&mut fewer)
            .expect("the other client stays");
    }

    /// W4's review (C6-2): a client's surfaces that show buffers whose wl_buffers (and wl_shm
    /// pools) it destroyed count against its budget (lowered to 8 here): kokeWM's renderer
    /// state keeps each pool's fd while the surface lives. Nine such surfaces end the client
    /// at a sample; eight keep the other.
    #[test]
    fn a_client_past_its_budget_with_destroyed_shm_buffers_it_shows_is_ended() {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().set_object_fds_budget(8);
        let mut at_budget = fixture.connect().expect("a client");
        let mut over = fixture.connect().expect("a client");
        for (client, n) in [(&mut at_budget, 8), (&mut over, 9)] {
            for _ in 0..n {
                client
                    .show_shm_and_destroy_it()
                    .expect("shown and destroyed");
            }
            fixture.roundtrip(client).expect("a roundtrip");
        }

        let ((), log) = capture(|| {
            fixture.sample_fds(FdSample {
                open: 100,
                limit: 20_000,
            });
        });

        let ended =
            log.lines("a client is ended: past its budget of fds for its objects (no_memory)");
        assert_eq!(ended.len(), 1, "{log:?}");
        let pid = std::process::id();
        assert_eq!(
            ended[0].field("objects"),
            Some(
                format!(
                    "pid:{pid},shm_pools:0,shm_buffers:0,dmabuf_params:0,timelines:0,\
                     security_contexts:0,destroyed_buffer_fds:9,fds:9"
                )
                .as_str()
            )
        );
        assert_eq!(
            protocol_error(fixture.settle(&mut [&mut over])),
            ("wl_display".to_owned(), 2, past_budget(9, 8))
        );
        fixture
            .roundtrip(&mut at_budget)
            .expect("the client at the budget stays");
    }

    /// W4's review (C6-2): the same for the dmabufs a client's surfaces show after it
    /// destroyed their wl_buffers (their planes stay kokeWM's; the dmabuf cap and the shed's
    /// holders no longer count a destroyed wl_buffer): three planes past a budget of two.
    #[test]
    fn a_client_past_its_budget_with_destroyed_dmabufs_it_shows_is_ended() {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().set_object_fds_budget(2);
        let mut at_budget = fixture.connect().expect("a client");
        let mut over = fixture.connect().expect("a client");
        for (client, n) in [(&mut at_budget, 2), (&mut over, 3)] {
            for _ in 0..n {
                let buffer = client
                    .create_dmabuf(plane(), DmabufCreate::ImmediateDiscardingParams)
                    .expect("a dmabuf");
                client.show_on_a_new_surface(buffer).expect("shown");
                client.destroy_dmabuf(buffer).expect("destroyed");
            }
            fixture.roundtrip(client).expect("a roundtrip");
        }

        let ((), log) = capture(|| {
            fixture.sample_fds(FdSample {
                open: 100,
                limit: 20_000,
            });
        });

        let ended =
            log.lines("a client is ended: past its budget of fds for its objects (no_memory)");
        assert_eq!(ended.len(), 1, "{log:?}");
        assert_eq!(
            protocol_error(fixture.settle(&mut [&mut over])),
            ("wl_display".to_owned(), 2, past_budget(3, 2))
        );
        fixture
            .roundtrip(&mut at_budget)
            .expect("the client at the budget stays");
    }

    /// W4's check (N1, C6-2): a buffer attached with no commit stays in its surface's pending
    /// state after the client destroyed its wl_buffer and pool, holding the pool's fd: nine
    /// such surfaces past a budget of eight end the client at a sample; eight keep the other.
    #[test]
    fn a_client_past_its_budget_with_destroyed_shm_buffers_it_attached_is_ended() {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().set_object_fds_budget(8);
        let mut at_budget = fixture.connect().expect("a client");
        let mut over = fixture.connect().expect("a client");
        for (client, n) in [(&mut at_budget, 8), (&mut over, 9)] {
            for _ in 0..n {
                client
                    .attach_shm_and_destroy_it()
                    .expect("attached and destroyed");
            }
            fixture.roundtrip(client).expect("a roundtrip");
        }

        let ((), log) = capture(|| {
            fixture.sample_fds(FdSample {
                open: 100,
                limit: 20_000,
            });
        });

        let ended =
            log.lines("a client is ended: past its budget of fds for its objects (no_memory)");
        assert_eq!(ended.len(), 1, "{log:?}");
        let pid = std::process::id();
        assert_eq!(
            ended[0].field("objects"),
            Some(
                format!(
                    "pid:{pid},shm_pools:0,shm_buffers:0,dmabuf_params:0,timelines:0,\
                     security_contexts:0,destroyed_buffer_fds:9,fds:9"
                )
                .as_str()
            )
        );
        assert_eq!(
            protocol_error(fixture.settle(&mut [&mut over])),
            ("wl_display".to_owned(), 2, past_budget(9, 8))
        );
        fixture
            .roundtrip(&mut at_budget)
            .expect("the client at the budget stays");
    }

    /// W4's check (N1, C6-2): the same for dmabufs attached with no commit whose wl_buffers
    /// the client destroyed (their planes stay in the pending states): three planes past a
    /// budget of two.
    #[test]
    fn a_client_past_its_budget_with_destroyed_dmabufs_it_attached_is_ended() {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().set_object_fds_budget(2);
        let mut at_budget = fixture.connect().expect("a client");
        let mut over = fixture.connect().expect("a client");
        for (client, n) in [(&mut at_budget, 2), (&mut over, 3)] {
            for _ in 0..n {
                let buffer = client
                    .create_dmabuf(plane(), DmabufCreate::ImmediateDiscardingParams)
                    .expect("a dmabuf");
                client.attach_on_a_new_surface(buffer).expect("attached");
                client.destroy_dmabuf(buffer).expect("destroyed");
            }
            fixture.roundtrip(client).expect("a roundtrip");
        }

        let ((), log) = capture(|| {
            fixture.sample_fds(FdSample {
                open: 100,
                limit: 20_000,
            });
        });

        let ended =
            log.lines("a client is ended: past its budget of fds for its objects (no_memory)");
        assert_eq!(ended.len(), 1, "{log:?}");
        assert_eq!(
            protocol_error(fixture.settle(&mut [&mut over])),
            ("wl_display".to_owned(), 2, past_budget(3, 2))
        );
        fixture
            .roundtrip(&mut at_budget)
            .expect("the client at the budget stays");
    }

    /// W4's check (N1, C6-2): the states a synchronized subsurface commits wait for its
    /// parent's commit, each holding its buffer after the client destroyed the wl_buffer and
    /// pool: nine such commits under a parent that never commits end the client past a
    /// budget of eight; eight keep the other.
    #[test]
    fn a_client_past_its_budget_with_destroyed_shm_buffers_a_sync_subsurface_queued_is_ended() {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().set_object_fds_budget(8);
        let mut at_budget = fixture.connect().expect("a client");
        let mut over = fixture.connect().expect("a client");
        for (client, n) in [(&mut at_budget, 8), (&mut over, 9)] {
            client
                .queue_shm_on_a_sync_subsurface_and_destroy_it(n)
                .expect("queued and destroyed");
            fixture.roundtrip(client).expect("a roundtrip");
        }

        let ((), log) = capture(|| {
            fixture.sample_fds(FdSample {
                open: 100,
                limit: 20_000,
            });
        });

        let ended =
            log.lines("a client is ended: past its budget of fds for its objects (no_memory)");
        assert_eq!(ended.len(), 1, "{log:?}");
        let pid = std::process::id();
        assert_eq!(
            ended[0].field("objects"),
            Some(
                format!(
                    "pid:{pid},shm_pools:0,shm_buffers:0,dmabuf_params:0,timelines:0,\
                     security_contexts:0,destroyed_buffer_fds:9,fds:9"
                )
                .as_str()
            )
        );
        assert_eq!(
            protocol_error(fixture.settle(&mut [&mut over])),
            ("wl_display".to_owned(), 2, past_budget(9, 8))
        );
        fixture
            .roundtrip(&mut at_budget)
            .expect("the client at the budget stays");
    }

    /// W4's review (C6-2): a security context not committed yet holds its listening and close
    /// fds of kokeWM's (two each): five past a budget of eight end the client, four do not.
    #[test]
    fn a_client_past_its_budget_with_uncommitted_security_contexts_is_ended() {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().set_object_fds_budget(8);
        let address = SocketAddr::from_abstract_name(format!(
            "kokewm-test-fd-pressure-{}",
            std::process::id()
        ))
        .expect("an abstract address");
        let listener = UnixListener::bind_addr(&address).expect("a listening socket");
        let (_kept, close) = UnixStream::pair().expect("a close socket");
        let mut at_budget = fixture.connect().expect("a client");
        let mut over = fixture.connect().expect("a client");
        for (client, n) in [(&mut at_budget, 4), (&mut over, 5)] {
            for _ in 0..n {
                client
                    .create_uncommitted_security_context(&listener, &close)
                    .expect("a security context");
            }
            fixture.roundtrip(client).expect("a roundtrip");
        }

        let ((), log) = capture(|| {
            fixture.sample_fds(FdSample {
                open: 100,
                limit: 20_000,
            });
        });

        let ended =
            log.lines("a client is ended: past its budget of fds for its objects (no_memory)");
        assert_eq!(ended.len(), 1, "{log:?}");
        assert_eq!(
            protocol_error(fixture.settle(&mut [&mut over])),
            ("wl_display".to_owned(), 2, past_budget(10, 8))
        );
        fixture
            .roundtrip(&mut at_budget)
            .expect("the client at the budget stays");
    }

    /// W4's review (Codex W4C-4): a sample in which the budget ended a client sheds none: its
    /// count is from before that client goes, and the next sample decides on the count after.
    /// The client of three dmabufs (a quarter of 12) stays.
    #[test]
    fn a_sample_whose_budget_ended_a_client_sheds_none() {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().set_object_fds_budget(8);
        let mut pools = fixture.connect().expect("a client");
        let mut dmabufs = fixture.connect().expect("a client");
        create_pools(&mut fixture, &mut pools, 9);
        create_discarding_params(&mut fixture, &mut dmabufs, 3);

        let ((), log) = capture(|| {
            fixture.sample_fds(FdSample {
                open: 12,
                limit: 13,
            });
        });

        let budget =
            log.lines("a client is ended: past its budget of fds for its objects (no_memory)");
        assert_eq!(budget.len(), 1, "{log:?}");
        let shed = log
            .lines("kokeWM is out of open files: the client holding the most is ended (no_memory)");
        assert_eq!(shed.len(), 0, "{log:?}");
        assert_eq!(protocol_error(fixture.settle(&mut [&mut pools])).1, 2);
        fixture
            .roundtrip(&mut dmabufs)
            .expect("the client of three dmabufs stays");
    }

    /// W4's review (M4): the shed passes over a client ended elsewhere and not cleaned up yet
    /// (its dmabufs are still counted): it ends the next holder, which holds a quarter.
    #[test]
    fn the_shed_passes_over_a_client_ended_elsewhere() {
        let mut fixture = Fixture::new().expect("a fixture");
        let before = clients(&mut fixture);
        let mut ended_elsewhere = fixture.connect().expect("a client");
        let ended_id = clients(&mut fixture)
            .into_iter()
            .find(|client| !before.contains(client))
            .expect("the new client's id");
        let mut next = fixture.connect().expect("a client");
        create_discarding_params(&mut fixture, &mut ended_elsewhere, 4);
        create_discarding_params(&mut fixture, &mut next, 3);
        let display = fixture.state_mut().display.clone();
        crate::protocols::no_memory::end_client(&display, &ended_id, "ended elsewhere".to_owned());

        fixture.sample_fds(FdSample {
            open: 12,
            limit: 13,
        });

        assert_eq!(
            protocol_error(fixture.settle(&mut [&mut next])),
            (
                "wl_display".to_owned(),
                2,
                "kokeWM is out of file descriptors; this client holds the most".to_owned()
            )
        );
        drop(ended_elsewhere);
    }
}
