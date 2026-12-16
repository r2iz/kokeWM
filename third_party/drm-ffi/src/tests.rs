//! The two-call wrappers against a fake kernel (`crate::fake_kernel`).
//!
//! Each wrapper sizes its buffers with one ioctl and fills them with another. Between the two,
//! an object can gain elements (a DP-MST connector appears, a blob ID is freed and given to
//! another blob, ...): the kernel then writes some or none of them and reports the new count.
//! The fakes here answer as the kernel does, with counts that change from call to call.
//!
//! What they cannot show is the bug of the sizing call of `get_connector`: the kernel wrote the
//! connector's one mode into a binding that is not `mut`, through a pointer made from a shared
//! reference. That is undefined behaviour of the abstract machine, but the compiled code does
//! the same with or without the fix, so `the_sizing_call_lets_the_kernel_write_its_one_mode`
//! passes before and after it. Only Miri tells the two apart
//! (`cargo +nightly miri test -p drm-ffi -- sizing_call`).

use std::{cell::RefCell, io, rc::Rc};

use crate::fake_kernel::{self, put_all_or_nothing, put_what_fits};
use drm_sys::*;

/// The counts a fake kernel reports, one per call; the last one stays.
#[derive(Clone)]
struct Counts(Rc<RefCell<(Vec<u32>, usize)>>);

impl Counts {
    fn new(counts: &[u32]) -> Self {
        Self(Rc::new(RefCell::new((counts.to_vec(), 0))))
    }

    fn next(&self) -> u32 {
        let (counts, calls) = &mut *self.0.borrow_mut();
        let count = counts[(*calls).min(counts.len() - 1)];
        *calls += 1;
        count
    }

    fn calls(&self) -> usize {
        self.0.borrow().1
    }
}

/// `count` IDs from `first` on.
fn ids(first: u32, count: u32) -> Vec<u32> {
    (first..first + count).collect()
}

fn values(count: u32) -> Vec<u64> {
    (0..u64::from(count)).map(|v| 1000 + v).collect()
}

fn is_eagain(error: &io::Error) -> bool {
    error.raw_os_error() == Some(rustix::io::Errno::AGAIN.raw_os_error())
}

#[test]
fn fill_buffers_takes_the_first_answer_that_filled_the_buffers() {
    let mut sizes_seen = Vec::new();
    let answer = crate::utils::fill_buffers(1, |&sizes| {
        sizes_seen.push(sizes);
        Ok((sizes + 1, sizes == 3))
    })
    .unwrap();
    assert_eq!(answer, 4);
    assert_eq!(sizes_seen, [1, 2, 3]);
}

#[test]
fn fill_buffers_gives_up_with_eagain_after_its_attempts() {
    let mut calls = 0;
    let error = crate::utils::fill_buffers(1, |&sizes| {
        calls += 1;
        Ok((sizes + 1, false))
    })
    .unwrap_err();
    assert!(is_eagain(&error), "{error}");
    assert_eq!(calls, crate::utils::FILL_ATTEMPTS);
}

#[test]
fn fill_buffers_stops_at_an_ioctl_error() {
    let mut calls = 0;
    let error = crate::utils::fill_buffers(1, |_| -> io::Result<(u32, bool)> {
        calls += 1;
        Err(rustix::io::Errno::NOENT.into())
    })
    .unwrap_err();
    assert_eq!(
        error.raw_os_error(),
        Some(rustix::io::Errno::NOENT.raw_os_error())
    );
    assert_eq!(calls, 1);
}

#[test]
fn the_kernel_fills_a_buffer_only_when_the_count_fits_its_room() {
    let mut buffer = vec![0u32; 2];
    assert!(crate::utils::kernel_filled(&Some(&mut buffer), 2, 2));
    assert!(crate::utils::kernel_filled(&Some(&mut buffer), 2, 1));
    assert!(!crate::utils::kernel_filled(&Some(&mut buffer), 2, 3));
    assert!(crate::utils::kernel_filled(&None::<&mut Vec<u32>>, 0, 3));
}

/// GETPROPERTIES: as many IDs and values as fit, and the object's count.
fn properties_kernel(
    counts: Counts,
    rooms: Rc<RefCell<Vec<u32>>>,
) -> impl FnMut(&mut drm_mode_obj_get_properties) -> io::Result<()> {
    move |arg| {
        let count = counts.next();
        rooms.borrow_mut().push(arg.count_props);
        put_what_fits(arg.props_ptr, arg.count_props, &ids(100, count))?;
        put_what_fits(arg.prop_values_ptr, arg.count_props, &values(count))?;
        arg.count_props = count;
        Ok(())
    }
}

#[test]
fn get_properties_asks_again_when_a_property_appears_between_the_calls() {
    let counts = Counts::new(&[2, 3]);
    let kernel = properties_kernel(counts.clone(), Rc::default());
    let (mut props, mut vals) = (Vec::new(), Vec::new());
    let info = fake_kernel::with(kernel, |fd| {
        crate::mode::get_properties(fd, 7, 0, Some(&mut props), Some(&mut vals))
    })
    .unwrap();
    assert_eq!(info.count_props, 3);
    assert_eq!(props, ids(100, 3));
    assert_eq!(vals, values(3));
    assert_eq!(counts.calls(), 3);
}

#[test]
fn get_properties_gives_up_on_a_count_that_keeps_growing() {
    let counts = Counts::new(&(1..=40).collect::<Vec<_>>());
    let kernel = properties_kernel(counts.clone(), Rc::default());
    let (mut props, mut vals) = (Vec::new(), Vec::new());
    let error = fake_kernel::with(kernel, |fd| {
        crate::mode::get_properties(fd, 7, 0, Some(&mut props), Some(&mut vals))
    })
    .unwrap_err();
    assert!(is_eagain(&error), "{error}");
    // The sizing call and the filling calls.
    assert_eq!(counts.calls(), 1 + crate::utils::FILL_ATTEMPTS);
    assert!(props.is_empty() && vals.is_empty());
}

#[test]
fn get_properties_gives_the_kernel_no_more_room_than_the_values_have() {
    let rooms = Rc::new(RefCell::new(Vec::new()));
    let mut kernel = properties_kernel(Counts::new(&[2, 3]), rooms.clone());
    // Room for 8 IDs, but the values are sized from the counts only.
    let (mut props, mut vals) = (Vec::with_capacity(8), Vec::new());
    let guarded = move |arg: &mut drm_mode_obj_get_properties| {
        let largest_count_so_far = 3;
        assert!(
            arg.count_props <= largest_count_so_far,
            "room for {} values in a buffer sized for at most {largest_count_so_far}",
            arg.count_props
        );
        kernel(arg)
    };
    fake_kernel::with(guarded, |fd| {
        crate::mode::get_properties(fd, 7, 0, Some(&mut props), Some(&mut vals))
    })
    .unwrap();
    assert_eq!(props, ids(100, 3));
    assert_eq!(vals, values(3));
    assert_eq!(*rooms.borrow(), [0, 2, 3]);
}

#[test]
fn get_properties_without_buffers_only_counts() {
    let counts = Counts::new(&[4]);
    let kernel = properties_kernel(counts.clone(), Rc::default());
    let info = fake_kernel::with(kernel, |fd| {
        crate::mode::get_properties(fd, 7, 0, None, None)
    })
    .unwrap();
    assert_eq!(info.count_props, 4);
    assert_eq!(counts.calls(), 2);
}

/// GETRESOURCES: as many IDs of each kind as fit, and the counts. Only the connectors change.
fn resources_kernel(connectors: Counts) -> impl FnMut(&mut drm_mode_card_res) -> io::Result<()> {
    move |arg| {
        let connector_count = connectors.next();
        put_what_fits(arg.fb_id_ptr, arg.count_fbs, &ids(10, 5))?;
        put_what_fits(arg.crtc_id_ptr, arg.count_crtcs, &ids(20, 3))?;
        put_what_fits(arg.encoder_id_ptr, arg.count_encoders, &ids(30, 4))?;
        put_what_fits(
            arg.connector_id_ptr,
            arg.count_connectors,
            &ids(40, connector_count),
        )?;
        arg.count_fbs = 5;
        arg.count_crtcs = 3;
        arg.count_encoders = 4;
        arg.count_connectors = connector_count;
        Ok(())
    }
}

#[test]
fn get_resources_asks_again_when_a_connector_appears_between_the_calls() {
    let counts = Counts::new(&[2, 3]);
    let (mut fbs, mut crtcs, mut connectors, mut encoders) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let res = fake_kernel::with(resources_kernel(counts.clone()), |fd| {
        crate::mode::get_resources(
            fd,
            Some(&mut fbs),
            Some(&mut crtcs),
            Some(&mut connectors),
            Some(&mut encoders),
        )
    })
    .unwrap();
    assert_eq!(res.count_connectors, 3);
    assert_eq!(connectors, ids(40, 3));
    assert_eq!((fbs, crtcs, encoders), (ids(10, 5), ids(20, 3), ids(30, 4)));
    assert_eq!(counts.calls(), 3);
}

#[test]
fn get_resources_fills_only_the_buffers_it_is_given() {
    let counts = Counts::new(&[2]);
    let (mut crtcs, mut connectors) = (Vec::new(), Vec::new());
    let res = fake_kernel::with(resources_kernel(counts.clone()), |fd| {
        crate::mode::get_resources(fd, None, Some(&mut crtcs), Some(&mut connectors), None)
    })
    .unwrap();
    assert_eq!((crtcs, connectors), (ids(20, 3), ids(40, 2)));
    assert_eq!((res.count_fbs, res.count_encoders), (5, 4));
    assert_eq!(counts.calls(), 2);
}

#[test]
fn get_plane_resources_asks_again_when_a_plane_appears_between_the_calls() {
    let counts = Counts::new(&[3, 4]);
    let kernel = {
        let counts = counts.clone();
        move |arg: &mut drm_mode_get_plane_res| {
            let count = counts.next();
            put_what_fits(arg.plane_id_ptr, arg.count_planes, &ids(50, count))?;
            arg.count_planes = count;
            Ok(())
        }
    };
    let mut planes = Vec::new();
    let res = fake_kernel::with(kernel, |fd| {
        crate::mode::get_plane_resources(fd, Some(&mut planes))
    })
    .unwrap();
    assert_eq!(res.count_planes, 4);
    assert_eq!(planes, ids(50, 4));
}

#[test]
fn get_plane_asks_again_when_its_formats_grow_between_the_calls() {
    let counts = Counts::new(&[2, 3]);
    let kernel = {
        let counts = counts.clone();
        move |arg: &mut drm_mode_get_plane| {
            let count = counts.next();
            put_all_or_nothing(arg.format_type_ptr, arg.count_format_types, &ids(60, count))?;
            arg.count_format_types = count;
            Ok(())
        }
    };
    let mut formats = Vec::new();
    let info = fake_kernel::with(kernel, |fd| {
        crate::mode::get_plane(fd, 1, Some(&mut formats))
    })
    .unwrap();
    assert_eq!(info.count_format_types, 3);
    assert_eq!(formats, ids(60, 3));
}

#[test]
fn get_property_asks_again_when_its_values_grow_between_the_calls() {
    let counts = Counts::new(&[2, 3]);
    let kernel = {
        let counts = counts.clone();
        move |arg: &mut drm_mode_get_property| {
            let count = counts.next();
            let enums: Vec<_> = (0..u64::from(count))
                .map(|value| drm_mode_property_enum {
                    value,
                    ..Default::default()
                })
                .collect();
            put_what_fits(arg.values_ptr, arg.count_values, &values(count))?;
            put_what_fits(arg.enum_blob_ptr, arg.count_enum_blobs, &enums)?;
            arg.count_values = count;
            arg.count_enum_blobs = count;
            Ok(())
        }
    };
    let (mut vals, mut enums) = (Vec::new(), Vec::new());
    let prop = fake_kernel::with(kernel, |fd| {
        crate::mode::get_property(fd, 1, Some(&mut vals), Some(&mut enums))
    })
    .unwrap();
    assert_eq!((prop.count_values, prop.count_enum_blobs), (3, 3));
    assert_eq!(vals, values(3));
    assert_eq!(enums.iter().map(|e| e.value).collect::<Vec<_>>(), [0, 1, 2]);
}

/// GETPROPBLOB: the data only when the length asked for is the blob's, and the blob's length.
/// The blob behind the ID changes once, after the sizing call (the ID was freed and given to
/// another blob).
fn blob_kernel(lengths: Counts) -> impl FnMut(&mut drm_mode_get_blob) -> io::Result<()> {
    move |arg| {
        let length = lengths.next();
        if arg.length == length {
            put_all_or_nothing(arg.data, arg.length, &blob(length))?;
        }
        arg.length = length;
        Ok(())
    }
}

fn blob(length: u32) -> Vec<u8> {
    (0..length)
        .map(|byte| length as u8 * 16 + byte as u8)
        .collect()
}

#[test]
fn get_property_blob_asks_again_when_its_id_names_a_longer_blob() {
    let mut data = Vec::new();
    let info = fake_kernel::with(blob_kernel(Counts::new(&[4, 6])), |fd| {
        crate::mode::get_property_blob(fd, 9, Some(&mut data))
    })
    .unwrap();
    assert_eq!(info.length, 6);
    assert_eq!(data, blob(6));
}

#[test]
fn get_property_blob_asks_again_when_its_id_names_a_shorter_blob() {
    let mut data = Vec::new();
    let info = fake_kernel::with(blob_kernel(Counts::new(&[6, 4])), |fd| {
        crate::mode::get_property_blob(fd, 9, Some(&mut data))
    })
    .unwrap();
    assert_eq!(info.length, 4);
    assert_eq!(data, blob(4));
}

#[test]
fn get_property_blob_without_a_buffer_only_sizes() {
    let lengths = Counts::new(&[6]);
    let info = fake_kernel::with(blob_kernel(lengths.clone()), |fd| {
        crate::mode::get_property_blob(fd, 9, None)
    })
    .unwrap();
    assert_eq!(info.length, 6);
    assert_eq!(lengths.calls(), 1);
}

#[test]
fn list_lessees_asks_again_when_a_lessee_appears_between_the_calls() {
    let counts = Counts::new(&[1, 2]);
    let kernel = {
        let counts = counts.clone();
        move |arg: &mut drm_mode_list_lessees| {
            let count = counts.next();
            put_what_fits(arg.lessees_ptr, arg.count_lessees, &ids(70, count))?;
            arg.count_lessees = count;
            Ok(())
        }
    };
    let mut lessees = Vec::new();
    let data = fake_kernel::with(kernel, |fd| {
        crate::mode::list_lessees(fd, Some(&mut lessees))
    })
    .unwrap();
    assert_eq!(data.count_lessees, 2);
    assert_eq!(lessees, ids(70, 2));
}

#[test]
fn get_lease_asks_again_when_an_object_appears_between_the_calls() {
    let counts = Counts::new(&[1, 2]);
    let kernel = {
        let counts = counts.clone();
        move |arg: &mut drm_mode_get_lease| {
            let count = counts.next();
            put_what_fits(arg.objects_ptr, arg.count_objects, &ids(80, count))?;
            arg.count_objects = count;
            Ok(())
        }
    };
    let mut objects = Vec::new();
    let data =
        fake_kernel::with(kernel, |fd| crate::mode::get_lease(fd, Some(&mut objects))).unwrap();
    assert_eq!(data.count_objects, 2);
    assert_eq!(objects, ids(80, 2));
}

#[test]
fn get_bus_id_asks_again_when_the_bus_id_grows_between_the_calls() {
    let lengths = Counts::new(&[5, 7]);
    let kernel = {
        let lengths = lengths.clone();
        move |arg: &mut drm_unique| {
            let length = lengths.next();
            let unique = &b"pci:0000:03:00.0"[..length as usize];
            put_all_or_nothing(arg.unique as u64, arg.unique_len as u32, unique)?;
            arg.unique_len = length as _;
            Ok(())
        }
    };
    let mut bus_id = Vec::new();
    let unique = fake_kernel::with(kernel, |fd| crate::get_bus_id(fd, Some(&mut bus_id))).unwrap();
    assert_eq!(unique.unique_len, 7);
    assert_eq!(bus_id, b"pci:000");
}

#[test]
fn get_version_asks_again_when_a_name_grows_between_the_calls() {
    let lengths = Counts::new(&[2, 4]);
    let kernel = {
        let lengths = lengths.clone();
        move |arg: &mut drm_version| {
            let length = lengths.next();
            let name: Vec<i8> = b"i915"[..length as usize]
                .iter()
                .map(|&c| c as i8)
                .collect();
            put_what_fits(arg.name as u64, arg.name_len as u32, &name)?;
            arg.name_len = length as _;
            arg.date_len = 0;
            arg.desc_len = 0;
            Ok(())
        }
    };
    let (mut name, mut date, mut desc) = (Vec::new(), Vec::new(), Vec::new());
    let version = fake_kernel::with(kernel, |fd| {
        crate::get_version(fd, Some(&mut name), Some(&mut date), Some(&mut desc))
    })
    .unwrap();
    assert_eq!(version.name_len, 4);
    assert_eq!(name, b"i915".map(|c| c as i8));
}

const MODE: drm_mode_modeinfo = drm_mode_modeinfo {
    clock: 148_500,
    hdisplay: 1920,
    hsync_start: 2008,
    hsync_end: 2052,
    htotal: 2200,
    hskew: 0,
    vdisplay: 1080,
    vsync_start: 1084,
    vsync_end: 1089,
    vtotal: 1125,
    vscan: 0,
    vrefresh: 60,
    flags: 0,
    type_: 0,
    name: [0; 32],
};

/// GETCONNECTOR: the modes and encoders when all of them fit, as many properties as fit, and
/// the counts. A call with no room for modes probes (not modelled).
#[derive(Clone, Default)]
struct ConnectorKernel {
    modes: Option<Counts>,
    encoders: Option<Counts>,
    props: Option<Counts>,
    /// The (address, room) of the modes in each call.
    mode_rooms: Rc<RefCell<Vec<(u64, u32)>>>,
    /// The room for properties in each call.
    prop_rooms: Rc<RefCell<Vec<u32>>>,
}

impl ConnectorKernel {
    fn answer(&self, arg: &mut drm_mode_get_connector) -> io::Result<()> {
        let count = |counts: &Option<Counts>| counts.as_ref().map_or(0, Counts::next);
        let (modes, encoders, props) = (
            count(&self.modes),
            count(&self.encoders),
            count(&self.props),
        );
        self.mode_rooms
            .borrow_mut()
            .push((arg.modes_ptr, arg.count_modes));
        self.prop_rooms.borrow_mut().push(arg.count_props);
        put_all_or_nothing(arg.encoders_ptr, arg.count_encoders, &ids(90, encoders))?;
        put_all_or_nothing(arg.modes_ptr, arg.count_modes, &vec![MODE; modes as usize])?;
        put_what_fits(arg.props_ptr, arg.count_props, &ids(100, props))?;
        put_what_fits(arg.prop_values_ptr, arg.count_props, &values(props))?;
        arg.count_modes = modes;
        arg.count_encoders = encoders;
        arg.count_props = props;
        Ok(())
    }
}

/// Under Miri, red before the fix: the kernel writes the one mode in the sizing call into a
/// binding that is not `mut`, through a pointer made from a shared reference.
#[test]
fn the_sizing_call_lets_the_kernel_write_its_one_mode() {
    let kernel = ConnectorKernel {
        modes: Some(Counts::new(&[1])),
        encoders: Some(Counts::new(&[1])),
        ..Default::default()
    };
    let (mut modes, mut encoders) = (Vec::new(), Vec::new());
    let k = kernel.clone();
    let info = fake_kernel::with(
        move |arg| k.answer(arg),
        |fd| {
            crate::mode::get_connector(
                fd,
                5,
                None,
                None,
                Some(&mut modes),
                Some(&mut encoders),
                false,
            )
        },
    )
    .unwrap();
    assert_eq!(info.count_modes, 1);
    assert_eq!(modes, [MODE]);
    assert_eq!(encoders, ids(90, 1));
    let rooms = kernel.mode_rooms.borrow();
    assert_eq!(rooms.len(), 2);
    assert_eq!(rooms[0].1, 1, "the sizing call has room for one mode");
}

/// Under Miri, red before the fix, as above; without a buffer for the modes, the filling
/// calls also hand the kernel the one-mode temporary.
#[test]
fn the_sizing_call_lets_the_kernel_write_its_one_mode_with_no_buffer_for_modes() {
    let kernel = ConnectorKernel {
        modes: Some(Counts::new(&[1])),
        encoders: Some(Counts::new(&[1])),
        ..Default::default()
    };
    let mut encoders = Vec::new();
    let k = kernel.clone();
    let info = fake_kernel::with(
        move |arg| k.answer(arg),
        |fd| crate::mode::get_connector(fd, 5, None, None, None, Some(&mut encoders), false),
    )
    .unwrap();
    assert_eq!(info.count_modes, 1);
    assert_eq!(encoders, ids(90, 1));
    assert!(kernel
        .mode_rooms
        .borrow()
        .iter()
        .all(|&(ptr, room)| ptr != 0 && room == 1));
}

#[test]
fn a_forced_probe_sizes_with_no_room_for_modes() {
    let kernel = ConnectorKernel {
        modes: Some(Counts::new(&[3])),
        ..Default::default()
    };
    let mut modes = Vec::new();
    let k = kernel.clone();
    fake_kernel::with(
        move |arg| k.answer(arg),
        |fd| crate::mode::get_connector(fd, 5, None, None, Some(&mut modes), None, true),
    )
    .unwrap();
    assert_eq!(modes, [MODE; 3]);
    assert_eq!(kernel.mode_rooms.borrow()[0], (0, 0));
}

#[test]
fn get_connector_asks_again_when_an_encoder_appears_between_the_calls() {
    let kernel = ConnectorKernel {
        modes: Some(Counts::new(&[0])),
        encoders: Some(Counts::new(&[1, 2])),
        ..Default::default()
    };
    let (mut modes, mut encoders) = (Vec::new(), Vec::new());
    let k = kernel.clone();
    fake_kernel::with(
        move |arg| k.answer(arg),
        |fd| {
            crate::mode::get_connector(
                fd,
                5,
                None,
                None,
                Some(&mut modes),
                Some(&mut encoders),
                false,
            )
        },
    )
    .unwrap();
    assert!(modes.is_empty());
    assert_eq!(encoders, ids(90, 2));
}

#[test]
fn get_connector_gives_the_kernel_no_more_room_than_the_values_have() {
    let kernel = ConnectorKernel {
        props: Some(Counts::new(&[2, 3])),
        ..Default::default()
    };
    // Room for 8 IDs, but the values are sized from the counts only.
    let (mut props, mut vals) = (Vec::with_capacity(8), Vec::new());
    let k = kernel.clone();
    let guarded = move |arg: &mut drm_mode_get_connector| {
        let largest_count_so_far = 3;
        assert!(
            arg.count_props <= largest_count_so_far,
            "room for {} values in a buffer sized for at most {largest_count_so_far}",
            arg.count_props
        );
        k.answer(arg)
    };
    fake_kernel::with(guarded, |fd| {
        crate::mode::get_connector(fd, 5, Some(&mut props), Some(&mut vals), None, None, true)
    })
    .unwrap();
    assert_eq!(props, ids(100, 3));
    assert_eq!(vals, values(3));
    assert_eq!(*kernel.prop_rooms.borrow(), [0, 2, 3]);
}
