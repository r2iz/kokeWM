// SPDX-License-Identifier: GPL-3.0-or-later
use std::ffi::OsString;
use std::fs::{self, File};
use std::os::unix::fs::{FileTypeExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use calloop::{EventLoop, ping::make_ping};
use png::{BitDepth, ColorType, Encoder};

use super::bitmap::{MAX_PNG_BYTES, load_png, load_svg, premultiplied};
use super::desktop::DesktopIndex;
use super::roots::IconRoots;
use super::theme::ThemeLookup;
use super::worker::{IconResult, IconWorker};
use super::{IconBitmap, IconRequest, IconSize, ProtocolIconBuffer, Resolver};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("kokewm-icons-{}-{number}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("{path:?}: {e}"),
            }
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn file(&self, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn roots(&self) -> IconRoots {
        IconRoots {
            applications: [
                "user/apps",
                "system/apps",
                "flatpak-user/apps",
                "flatpak-system/apps",
            ]
            .map(|p| self.path(p))
            .into(),
            themes: [
                "user/icons",
                "system/icons",
                "flatpak-user/icons",
                "flatpak-system/icons",
            ]
            .map(|p| self.path(p))
            .into(),
            pixmaps: self.path("pixmaps"),
        }
    }

    fn icon(&self, name: &str, size: u32, red: u8) -> PathBuf {
        let path = self.path(name);
        let pixels = [red, 0, 0, 255].repeat((size * size) as usize);
        write_png(
            &path,
            (size, size),
            ColorType::Rgba,
            BitDepth::Eight,
            &pixels,
            None,
        );
        path
    }

    fn svg_icon(&self, name: &str, red: u8) -> PathBuf {
        self.file(
            name,
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">
                    <rect width="16" height="16" fill="rgb({red},0,0)"/>
                </svg>"#
            ),
        )
    }

    fn svg_document(&self, name: &str, body: &str) -> PathBuf {
        self.file(
            name,
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{body}</svg>"#),
        )
    }

    fn theme(&self, theme: &str, inherits: &str) {
        self.file(&format!("system/icons/{theme}/index.theme"), format!(
            "[Icon Theme]\nInherits={inherits}\nDirectories=16/apps,24/apps,32/apps,large/apps\nScaledDirectories=16@2/apps\n\
            [16/apps]\nSize=16\nType=Fixed\n[24/apps]\nSize=24\nType=Threshold\nThreshold=1\n\
            [32/apps]\nSize=32\nType=Fixed\n[large/apps]\nSize=48\nType=Scalable\nMinSize=40\nMaxSize=64\n\
            [16@2/apps]\nSize=16\nScale=2\nType=Fixed\n"
        ));
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_png(
    path: &Path,
    size: (u32, u32),
    color: ColorType,
    depth: BitDepth,
    bytes: &[u8],
    palette: Option<(&[u8], &[u8])>,
) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = Encoder::new(File::create(path).unwrap(), size.0, size.1);
    encoder.set_color(color);
    encoder.set_depth(depth);
    if let Some((colors, alpha)) = palette {
        encoder.set_palette(colors);
        encoder.set_trns(alpha);
    }
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(bytes).unwrap();
    writer.finish().unwrap();
}

#[test]
fn roots_use_xdg_order_and_append_distinct_flatpak_exports() {
    let roots = IconRoots::from_environment(|key| {
        match key {
        "HOME" => Some("/test/home".into()),
        "XDG_DATA_HOME" => Some("/test/user-data".into()),
        "XDG_DATA_DIRS" => Some("/test/system-data:relative:/test/home/.local/share/flatpak/exports/share:/test/system-data".into()),
        _ => None,
    }
    });
    assert_eq!(
        roots.applications,
        [
            "/test/user-data/applications",
            "/test/system-data/applications",
            "/test/home/.local/share/flatpak/exports/share/applications",
            "/var/lib/flatpak/exports/share/applications",
        ]
        .map(PathBuf::from)
    );
    assert_eq!(
        roots.themes,
        [
            "/test/home/.icons",
            "/test/user-data/icons",
            "/test/system-data/icons",
            "/test/home/.local/share/flatpak/exports/share/icons",
            "/var/lib/flatpak/exports/share/icons",
        ]
        .map(PathBuf::from)
    );
    assert_eq!(roots.pixmaps, Path::new("/usr/share/pixmaps"));

    let defaults = IconRoots::from_environment(|key| {
        Some(OsString::from(if key == "HOME" {
            "/test/home"
        } else {
            ""
        }))
    });
    assert_eq!(
        &defaults.applications[..3],
        [
            "/test/home/.local/share/applications",
            "/usr/local/share/applications",
            "/usr/share/applications",
        ]
        .map(PathBuf::from)
    );
}

#[test]
fn desktop_matches_id_before_folded_id_before_startup_class() {
    let f = Fixture::new();
    f.file(
        "user/apps/other.desktop",
        "[Desktop Entry]\nIcon=class\nStartupWMClass=Org.Test\n",
    );
    f.file(
        "system/apps/org.test.desktop",
        "[Desktop Entry]\nIcon=lower\n",
    );
    f.file(
        "flatpak-user/apps/Org.Test.desktop",
        "[Desktop Entry]\nIcon=exact\nNoDisplay=true\n[Desktop Action Other]\nIcon=wrong\n",
    );
    f.file(
        "system/apps/group/nested.desktop",
        "[Desktop Entry]\nIcon=nested\nStartupWMClass=SpecialClass\n",
    );
    f.file(
        "user/apps/folded-class.desktop",
        "[Desktop Entry]\nIcon=folded-class\nStartupWMClass=specialclass\n",
    );
    let index = DesktopIndex::scan(&f.roots().applications);
    assert_eq!(index.icon("Org.Test"), Some("exact"));
    assert_eq!(index.icon("ORG.TEST"), Some("lower"));
    assert_eq!(index.icon("group-nested"), Some("nested"));
    assert_eq!(index.icon("SpecialClass"), Some("nested"));
    assert_eq!(index.icon("SPECIALCLASS"), Some("folded-class"));
}

#[test]
fn desktop_flatpak_fallback_follows_xdg_and_hidden_masks_the_same_id() {
    let f = Fixture::new();
    f.file(
        "user/apps/masked.desktop",
        "[Desktop Entry]\nHidden=true\nIcon=hidden\nStartupWMClass=HiddenClass\n",
    );
    f.file(
        "system/apps/masked.desktop",
        "[Desktop Entry]\nIcon=ignored\n",
    );
    f.file("system/apps/xdg.desktop", "[Desktop Entry]\nIcon=xdg\n");
    f.file(
        "flatpak-user/apps/xdg.desktop",
        "[Desktop Entry]\nIcon=wrong\n",
    );
    let export = f.file(
        "flatpak-user/exported.desktop",
        "[Desktop Entry]\nIcon=flatpak-user\n",
    );
    symlink(export, f.path("flatpak-user/apps/exported.desktop")).unwrap();
    f.file(
        "flatpak-system/apps/exported.desktop",
        "[Desktop Entry]\nIcon=flatpak-system\n",
    );
    f.file(
        "flatpak-system/apps/system-only.desktop",
        "[Desktop Entry]\nIcon=flatpak-system\n",
    );
    let index = DesktopIndex::scan(&f.roots().applications);
    assert_eq!(index.icon("xdg"), Some("xdg"));
    assert_eq!(index.icon("exported"), Some("flatpak-user"));
    assert_eq!(index.icon("system-only"), Some("flatpak-system"));
    assert_eq!(index.icon("masked"), None);
    assert_eq!(index.icon("HiddenClass"), None);
}

#[test]
fn themes_choose_physical_sizes_and_skip_unusable_candidates() {
    let f = Fixture::new();
    f.theme("Primary", "");
    f.icon("system/icons/Primary/16/apps/demo.png", 16, 16);
    f.icon("system/icons/Primary/24/apps/demo.png", 24, 24);
    f.icon("system/icons/Primary/16@2/apps/demo.png", 32, 32);
    f.icon("system/icons/Primary/large/apps/demo.png", 48, 48);
    f.icon("user/icons/Primary/16/apps/demo.png", 16, 17);
    f.icon("user/icons/Primary/24/apps/demo.png", 257, 255);
    f.icon("system/icons/Primary/32/apps/demo.png", 32, 31);
    let roots = f.roots();
    let themes = ThemeLookup::load(&roots.themes, Some("Primary"));
    for (scale, expected) in [(120, 17), (150, 24), (180, 24), (240, 32)] {
        let size = IconSize::new(16.0, koke_geom::Scale120::from_wire(scale).unwrap());
        assert_eq!(themes.icon("demo", size).unwrap().rgba[0], expected);
    }
    let one = koke_geom::Scale120::ONE;
    assert_eq!(
        themes.icon("demo", IconSize::new(32.0, one)).unwrap().rgba[0],
        31
    );
    assert_eq!(
        themes.icon("demo", IconSize::new(58.0, one)).unwrap().rgba[0],
        48
    );
    let mut resolver = Resolver::new(roots);
    resolver.set_theme(Some("Primary"));
    for (logical, scale, expected) in [(32.0, 120, 31), (16.0, 240, 32)] {
        let mut lookup = request(Some("demo"), None);
        lookup.size = IconSize::new(logical, koke_geom::Scale120::from_wire(scale).unwrap());
        assert_eq!(resolver.resolve(lookup.into()).unwrap().rgba[0], expected);
    }
}

#[test]
fn svg_only_theme_selects_variants_by_physical_size() {
    let f = Fixture::new();
    f.file(
        "system/icons/Papirus/index.theme",
        "[Icon Theme]\nDirectories=16x16/apps,32x32/apps\n\
         [16x16/apps]\nSize=16\nType=Fixed\n[32x32/apps]\nSize=32\nType=Fixed\n",
    );
    f.svg_icon("system/icons/Papirus/16x16/apps/Alacritty.svg", 16);
    f.svg_icon("system/icons/Papirus/32x32/apps/Alacritty.svg", 32);
    let themes = ThemeLookup::load(&f.roots().themes, Some("Papirus"));
    for (scale, edge) in [(120, 16), (240, 32)] {
        let size = IconSize::new(16.0, koke_geom::Scale120::from_wire(scale).unwrap());
        let bitmap = themes.icon("Alacritty", size).unwrap();
        assert_eq!((bitmap.width, bitmap.height), (edge, edge));
        assert_eq!(bitmap.rgba[0], edge as u8);
    }
}

#[test]
fn hicolor_scalable_svg_beats_a_non_exact_png() {
    let f = Fixture::new();
    f.file(
        "system/icons/hicolor/index.theme",
        "[Icon Theme]\nDirectories=36x36/apps,scalable/apps,16x16/apps\nScaledDirectories=24x24@2/apps\n\
         [36x36/apps]\nSize=36\nType=Fixed\n\
         [scalable/apps]\nSize=48\nType=Scalable\nMinSize=1\nMaxSize=512\n\
         [16x16/apps]\nSize=16\nType=Fixed\n\
         [24x24@2/apps]\nSize=24\nScale=2\nType=Fixed\n",
    );
    f.svg_icon("system/icons/hicolor/scalable/apps/app.svg", 1);
    f.icon("system/icons/hicolor/16x16/apps/app.png", 16, 2);
    f.icon("system/icons/hicolor/36x36/apps/app.png", 36, 4);
    let roots = f.roots();
    let themes = ThemeLookup::load(&roots.themes, None);
    for (scale, edge) in [(120, 24), (150, 30), (180, 36), (240, 48)] {
        let size = IconSize::new(24.0, koke_geom::Scale120::from_wire(scale).unwrap());
        let bitmap = themes.icon("app", size).unwrap();
        assert_eq!((bitmap.width, bitmap.height), (edge, edge));
        assert_eq!(bitmap.rgba[0], 1);
    }
    f.icon("system/icons/hicolor/24x24@2/apps/app.png", 48, 3);
    for (logical, scale, red) in [(16.0, 120, 2), (24.0, 240, 3)] {
        let size = IconSize::new(logical, koke_geom::Scale120::from_wire(scale).unwrap());
        assert_eq!(themes.icon("app", size).unwrap().rgba[0], red);
    }
}

#[test]
fn a_fixed_exact_svg_precedes_the_scalable_range() {
    let f = Fixture::new();
    f.file(
        "system/icons/hicolor/index.theme",
        "[Icon Theme]\nDirectories=scalable,exact,nearby\n\
         [scalable]\nSize=48\nType=Scalable\nMinSize=16\nMaxSize=48\n\
         [exact]\nSize=24\nType=Fixed\n[nearby]\nSize=20\nType=Fixed\n",
    );
    f.svg_icon("system/icons/hicolor/exact/demo.svg", 2);
    f.svg_icon("system/icons/hicolor/scalable/demo.svg", 3);
    f.icon("system/icons/hicolor/nearby/demo.png", 20, 4);
    let themes = ThemeLookup::load(&f.roots().themes, None);
    let exact = IconSize::new(24.0, koke_geom::Scale120::ONE);
    let nearby = IconSize::new(25.0, koke_geom::Scale120::ONE);
    assert_eq!(themes.icon("demo", exact).unwrap().rgba[0], 2);
    assert_eq!(themes.icon("demo", nearby).unwrap().rgba[0], 3);
    f.icon("system/icons/hicolor/scalable/demo.png", 48, 5);
    assert_eq!(themes.icon("demo", exact).unwrap().rgba[0], 2);
}

#[test]
fn scalable_theme_matches_the_directorys_physical_range() {
    let f = Fixture::new();
    f.file(
        "system/icons/Primary/index.theme",
        "[Icon Theme]\nDirectories=40x40/apps\nScaledDirectories=scalable@2/apps\n\
         [40x40/apps]\nSize=40\nType=Fixed\n\
         [scalable@2/apps]\nSize=16\nScale=2\nType=Scalable\nMinSize=16\nMaxSize=24\n",
    );
    f.icon("system/icons/Primary/40x40/apps/demo.png", 40, 1);
    f.svg_icon("system/icons/Primary/scalable@2/apps/demo.svg", 2);
    let themes = ThemeLookup::load(&f.roots().themes, Some("Primary"));
    let size = IconSize::new(32.0, koke_geom::Scale120::from_wire(150).unwrap());
    let bitmap = themes.icon("demo", size).unwrap();
    assert_eq!((bitmap.width, bitmap.height, bitmap.rgba[0]), (40, 40, 2));
    f.icon("system/icons/Primary/scalable@2/apps/demo.png", 32, 3);
    assert_eq!(themes.icon("demo", size).unwrap().rgba[0], 1);
    f.file("system/icons/Primary/scalable@2/apps/demo.png", "broken");
    assert_eq!(themes.icon("demo", size).unwrap().rgba[0], 2);
}

#[test]
fn theme_prefers_png_within_each_directory_and_preserves_root_order() {
    let f = Fixture::new();
    f.theme("Primary", "");
    f.icon("system/icons/Primary/24/apps/org.example.App.png", 24, 1);
    f.svg_icon("user/icons/Primary/24/apps/org.example.App.svg", 2);
    let themes = ThemeLookup::load(&f.roots().themes, Some("Primary"));
    let size = IconSize::new(24.0, koke_geom::Scale120::ONE);
    assert_eq!(themes.icon("org.example.App", size).unwrap().rgba[0], 2);
    f.icon("user/icons/Primary/24/apps/org.example.App.png", 24, 3);
    assert_eq!(themes.icon("org.example.App", size).unwrap().rgba[0], 3);
    f.file("user/icons/Primary/24/apps/org.example.App.png", "broken");
    assert_eq!(themes.icon("org.example.App", size).unwrap().rgba[0], 2);
}

#[test]
fn theme_prefers_png_across_directories_with_the_same_rank() {
    let f = Fixture::new();
    f.file(
        "system/icons/Primary/index.theme",
        "[Icon Theme]\nDirectories=first,second\n\
         [first]\nSize=24\nType=Fixed\n[second]\nSize=24\nType=Fixed\n",
    );
    f.svg_icon("system/icons/Primary/first/demo.svg", 1);
    f.icon("system/icons/Primary/second/demo.png", 24, 2);
    let themes = ThemeLookup::load(&f.roots().themes, Some("Primary"));
    let size = IconSize::new(24.0, koke_geom::Scale120::ONE);
    assert_eq!(themes.icon("demo", size).unwrap().rgba[0], 2);
}

#[test]
fn theme_scale_match_precedes_format_preference() {
    let f = Fixture::new();
    f.theme("Primary", "");
    f.icon("system/icons/Primary/32/apps/vector@2.png", 32, 1);
    f.svg_icon("system/icons/Primary/16@2/apps/vector@2.svg", 2);
    f.svg_icon("system/icons/Primary/32/apps/raster@2.svg", 3);
    f.icon("system/icons/Primary/16@2/apps/raster@2.png", 32, 4);
    let themes = ThemeLookup::load(&f.roots().themes, Some("Primary"));
    for (logical, scale, vector, raster) in [(16.0, 240, 2, 4), (32.0, 120, 1, 3)] {
        let size = IconSize::new(logical, koke_geom::Scale120::from_wire(scale).unwrap());
        assert_eq!(themes.icon("vector@2", size).unwrap().rgba[0], vector);
        assert_eq!(themes.icon("raster@2", size).unwrap().rgba[0], raster);
    }
}

#[test]
fn themes_follow_inheritance_depth_first_then_hicolor_then_pixmaps() {
    let f = Fixture::new();
    f.theme("Primary", "hicolor,Parent,Other");
    f.theme("Parent", "Grandparent");
    f.theme("Grandparent", "Primary,../../escape");
    f.theme("Other", "Parent");
    f.theme("hicolor", "");
    f.icon("system/icons/Grandparent/16/apps/inherited.png", 16, 1);
    f.icon("system/icons/Other/24/apps/inherited.png", 24, 2);
    f.icon("system/icons/hicolor/24/apps/inherited.png", 24, 3);
    f.icon("system/icons/hicolor/24/apps/fallback.png", 24, 4);
    f.icon("pixmaps/fallback.png", 24, 5);
    f.icon("pixmaps/unthemed.png", 24, 6);
    let mut resolver = Resolver::new(f.roots());
    resolver.set_theme(Some("Primary"));
    for (name, expected) in [("inherited", 1), ("fallback", 4), ("unthemed", 6)] {
        assert_eq!(
            resolver
                .resolve(request(Some(name), None).into())
                .unwrap()
                .rgba[0],
            expected
        );
    }
    assert!(
        resolver
            .resolve(request(Some("absent"), None).into())
            .is_none()
    );
    resolver.set_theme(None);
    assert_eq!(
        resolver
            .resolve(request(Some("inherited"), None).into())
            .unwrap()
            .rgba[0],
        3
    );
}

#[test]
fn png_normalizes_rgb_rgba_grayscale_and_palette_with_transparency() {
    let f = Fixture::new();
    let cases: [(ColorType, &[u8], &[u8]); 4] = [
        (
            ColorType::Rgb,
            &[99, 80, 70, 1, 2, 3],
            &[99, 80, 70, 255, 1, 2, 3, 255],
        ),
        (
            ColorType::Rgba,
            &[255, 129, 3, 128, 99, 88, 77, 0],
            &[128, 65, 2, 128, 0, 0, 0, 0],
        ),
        (
            ColorType::Grayscale,
            &[70, 19],
            &[70, 70, 70, 255, 19, 19, 19, 255],
        ),
        (
            ColorType::GrayscaleAlpha,
            &[200, 128, 127, 0],
            &[100, 100, 100, 128, 0, 0, 0, 0],
        ),
    ];
    let path = f.path("pixels.png");
    for (color, bytes, expected) in cases {
        write_png(&path, (1, 2), color, BitDepth::Eight, bytes, None);
        assert_eq!(
            load_png(&path),
            Some(IconBitmap::new(1, 2, expected.to_vec()))
        );
    }
    write_png(
        &path,
        (2, 1),
        ColorType::Indexed,
        BitDepth::One,
        &[0b0100_0000],
        Some((&[255, 20, 1, 99, 88, 77], &[128, 0])),
    );
    assert_eq!(load_png(&path).unwrap().rgba, [128, 10, 1, 128, 0, 0, 0, 0]);
    write_png(
        &path,
        (1, 1),
        ColorType::Grayscale,
        BitDepth::Sixteen,
        &[0x90, 0xff],
        None,
    );
    assert_eq!(load_png(&path).unwrap().rgba, [0x90, 0x90, 0x90, 0xff]);
}

#[test]
fn a_premultiplied_channel_is_the_one_of_the_float_product() {
    for channel in 0..=255_u8 {
        for alpha in 0..=255_u8 {
            let straight = [channel, 0, 255, alpha].map(|v| f64::from(v) / 255.0);
            let expected =
                koke_color::alpha::premultiply(straight).map(|v| (v * 255.0).round() as u8);
            assert_eq!(premultiplied([channel, 0, 255, alpha]), expected);
        }
    }
}

#[test]
fn png_rejects_corruption_large_dimensions_large_files_and_non_regular_paths() {
    let f = Fixture::new();
    assert!(load_png(&f.icon("too-wide.png", 257, 1)).is_none());
    assert!(load_png(&f.file("broken.png", b"\x89PNG\r\n\x1a\ntruncated")).is_none());
    let truncated = f.icon("truncated.png", 16, 7);
    let truncated_file = File::options().write(true).open(&truncated).unwrap();
    truncated_file
        .set_len(truncated_file.metadata().unwrap().len() - 12)
        .unwrap();
    assert!(load_png(&truncated).is_none());
    let huge = f.icon("huge.png", 16, 7);
    File::options()
        .write(true)
        .open(&huge)
        .unwrap()
        .set_len(MAX_PNG_BYTES + 1)
        .unwrap();
    assert!(load_png(&huge).is_none());
    assert!(load_png(&f.0).is_none());
    let socket_path = f.path("socket.png");
    let _socket = std::os::unix::net::UnixListener::bind(&socket_path).unwrap();
    assert!(socket_path.metadata().unwrap().file_type().is_socket());
    assert!(load_png(&socket_path).is_none());
}

#[test]
fn svg_rasterizes_premultiplied_pixels_at_the_target_edge() {
    let f = Fixture::new();
    let path = f.file(
        "pixels.svg",
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">
            <rect width="8" height="16" fill="#ff8000" fill-opacity="0.5"/>
        </svg>"##,
    );
    for edge in [16, 24, 32, 48] {
        let bitmap = load_svg(&path, edge).unwrap();
        assert_eq!((bitmap.width, bitmap.height), (edge, edge));
        assert_eq!(bitmap.rgba.len(), (edge * edge * 4) as usize);
        assert_eq!(&bitmap.rgba[..4], &[128, 64, 0, 128]);
        assert_eq!(
            &bitmap.rgba[(edge as usize - 1) * 4..edge as usize * 4],
            &[0; 4]
        );
        for pixel in bitmap.rgba.as_chunks::<4>().0 {
            assert!(pixel[..3].iter().all(|channel| *channel <= pixel[3]));
        }
    }
    assert_eq!(load_svg(&path, 0).unwrap().width, 1);
    assert_eq!(
        load_svg(&path, u32::MAX).unwrap().width,
        super::MAX_ICON_DIM
    );
}

#[test]
fn svg_preserves_the_aspect_ratio_in_both_orientations() {
    let f = Fixture::new();
    for (width, height, expected) in [(64, 32, (31, 16)), (1, 64, (1, 31))] {
        let path = f.file(
            "rectangle.svg",
            format!(
                r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
                   <svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">
                     <rect width="{width}" height="{height}" fill="red"/>
                   </svg>"#,
            ),
        );
        let bitmap = load_svg(&path, 31).unwrap();
        assert_eq!((bitmap.width, bitmap.height), expected);
        let last_row_alpha = bitmap.rgba[((bitmap.height - 1) * bitmap.width * 4 + 3) as usize];
        assert!((1..255).contains(&last_row_alpha));
    }
}

#[test]
fn svg_ignores_external_and_embedded_images() {
    let f = Fixture::new();
    let external = f.svg_icon("external.svg", 255);
    let embedded = "data:image/svg+xml,%3Csvg%20xmlns='http://www.w3.org/2000/svg'%20\
                    width='4'%20height='4'%3E%3Crect%20width='4'%20height='4'%20fill='red'/%3E%3C/svg%3E";
    for href in [
        external.display().to_string(),
        format!("file://{}", external.display()),
        embedded.to_owned(),
    ] {
        let path = f.file(
            "image.svg",
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4">
                    <rect width="2" height="4" fill="blue"/>
                    <image href="{href}" x="2" width="2" height="2"/>
                </svg>"#
            ),
        );
        let bitmap = load_svg(&path, 4).unwrap();
        assert_eq!(&bitmap.rgba[..4], &[0, 0, 255, 255]);
        assert_eq!(&bitmap.rgba[8..16], &[0; 8], "{href}");
    }
}

#[test]
fn svg_rejects_compressed_oversized_and_invalid_data() {
    let f = Fixture::new();
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><rect width="1" height="1"/></svg>"#;
    let compressed = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\x03\xb3\x29\x2e\x4b\x57\xa8\
                       \xc8\xcd\xc9\x2b\xb6\x55\xca\x28\x29\x29\xb0\xd2\xd7\x2f\x2f\x2f\
                       \xd7\x2b\x37\xd6\xcb\x2f\x4a\xd7\x37\x32\x30\x30\xd0\x07\xaa\x50\
                       \x52\x28\xcf\x4c\x29\xc9\xb0\x55\x32\x54\x52\xc8\x48\xcd\x4c\xcf\
                       \x28\x01\x31\xed\x6c\x8a\x52\x93\x4b\xb0\x4a\xe9\xdb\xd9\x80\xf4\
                       \xd9\x01\x00\x7e\xb8\xee\x24\x5f\x00\x00\x00";
    let mut padded = svg.to_vec();
    padded.resize(1_048_576, b' ');
    assert!(load_svg(&f.file("at-limit.svg", &padded), 24).is_some());
    padded.push(b' ');
    for (name, bytes) in [
        ("compressed.svg", compressed.as_slice()),
        ("oversized.svg", padded.as_slice()),
        ("broken.svg", b"<svg"),
        (
            "zero.svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="0" height="1"/>"#,
        ),
    ] {
        assert!(load_svg(&f.file(name, bytes), 24).is_none(), "{name}");
    }
}

#[test]
fn svg_accepts_a_small_transformed_filter() {
    let f = Fixture::new();
    let path = f.svg_document(
        "small-filter.svg",
        r#"<defs><filter id="soft" filterUnits="userSpaceOnUse" x="-2" y="-1.5" width="24" height="24">
               <feGaussianBlur stdDeviation="1"/>
           </filter></defs>
           <g transform="translate(1.25 1.5) scale(1.25)">
               <rect x="6" y="6" width="8" height="8" filter="url(#soft)"/>
           </g>"#,
    );
    let bitmap = load_svg(&path, 24).unwrap();
    assert!((1..255).contains(&bitmap.rgba[(12 * 24 + 8) * 4 + 3]));
}

#[test]
fn svg_render_budget_counts_applied_filters() {
    use std::fmt::Write as _;

    let f = Fixture::new();
    let mut body = String::from("<defs>");
    for index in 0..70 {
        write!(
            body,
            r#"<filter id="blur{index}"><feGaussianBlur stdDeviation="1"/></filter>"#
        )
        .unwrap();
    }
    body.push_str(r#"</defs><rect x="6" y="6" width="12" height="12" filter="url(#blur0)"/>"#);
    assert!(load_svg(&f.svg_document("filter-definitions.svg", &body), 24).is_some());
    body.push_str(&r#"<rect x="6" y="6" width="12" height="12" filter="url(#blur0)"/>"#.repeat(64));
    assert!(load_svg(&f.svg_document("applied-filters.svg", &body), 24).is_none());
}

#[test]
fn svg_rejects_effects_outside_the_render_budget() {
    let f = Fixture::new();
    for (width, primitives) in [
        (300, r#"<feGaussianBlur stdDeviation="1"/>"#.to_owned()),
        (24, r#"<feGaussianBlur stdDeviation="40"/>"#.to_owned()),
        (24, r#"<feFlood flood-color="red"/>"#.repeat(17)),
        (24, r#"<feFlood width="300" height="12"/>"#.to_owned()),
        (
            24,
            r#"<feColorMatrix values="2048 0 0 0 0  0 1 0 0 0  0 0 1 0 0  0 0 0 1 0"/>"#.to_owned(),
        ),
    ] {
        let path = f.svg_document(
            "filter.svg",
            &format!(
                r#"<defs><filter id="effect" filterUnits="userSpaceOnUse" width="{width}" height="24">{primitives}</filter></defs>
                   <g transform="scale(2)"><rect width="10" height="10" filter="url(#effect)"/></g>"#,
            ),
        );
        assert!(load_svg(&path, 24).is_none(), "{width}: {primitives}");
    }
    for paint in ["fill", "stroke"] {
        let path = f.svg_document(
            "pattern.svg",
            &format!(
                r#"<defs><pattern id="tile" patternUnits="userSpaceOnUse" width="300" height="12">
                     <rect width="12" height="12"/>
                   </pattern></defs>
                   <rect x="2" y="2" width="20" height="20" {paint}="url(#tile)"/>"#,
            ),
        );
        assert!(load_svg(&path, 24).is_none(), "{paint}");
    }
}

#[test]
fn svg_rejects_deep_clip_and_mask_chains() {
    use std::fmt::Write as _;

    let f = Fixture::new();
    for (tag, attr) in [("clipPath", "clip-path"), ("mask", "mask")] {
        let mut body = String::from("<defs>");
        write!(
            body,
            r#"<{tag} id="effect0"><rect width="24" height="24" fill="white"/></{tag}>"#
        )
        .unwrap();
        for index in 1..=9 {
            write!(body, r#"<{tag} id="effect{index}" {attr}="url(#effect{})"><rect width="24" height="24" fill="white"/></{tag}>"#, index - 1).unwrap();
        }
        write!(
            body,
            r#"</defs><rect width="24" height="24" {attr}="url(#effect9)"/>"#
        )
        .unwrap();
        assert!(
            load_svg(&f.svg_document("nested.svg", &body), 24).is_none(),
            "{tag}"
        );
    }
}

#[test]
fn svg_rejects_documents_outside_the_structure_budget() {
    let f = Fixture::new();
    let rect = r#"<rect width="24" height="24"/>"#;
    let linked_rect = r#"<defs><rect id="shape" width="24" height="24"/></defs>"#;
    for body in [
        format!("{}{rect}{}", "<g>".repeat(64), "</g>".repeat(64)),
        format!("{}{rect}", "<g/>".repeat(8192)),
        rect.repeat(4097),
        format!("{linked_rect}{}", r##"<use href="#shape"/>"##.repeat(129)),
        format!(
            r##"<defs><g id="row">{}</g></defs>{}"##,
            rect.repeat(100),
            r##"<use href="#row"/>"##.repeat(82),
        ),
    ] {
        let path = f.svg_document("oversized-tree.svg", &body);
        assert!(load_svg(&path, 24).is_none());
    }
}

#[test]
fn svg_structure_ignores_comments_cdata_and_quoted_tag_endings() {
    let f = Fixture::new();
    let path = f.svg_document(
        "xml-sections.svg",
        &format!(
            r#"<!--{}--><desc><![CDATA[{}]]></desc><g data-test=">"><rect width="24" height="24"/></g>"#,
            "<use>".repeat(130),
            "<!DOCTYPE".repeat(130),
        ),
    );
    assert!(load_svg(&path, 24).is_some());
}

#[test]
fn svg_checks_attributes_in_each_expansion_before_converting_the_scene() {
    let f = Fixture::new();
    let definition = format!(
        r#"<defs><rect id="shape" width="24" height="24" data-label="{}"/></defs>"#,
        "a".repeat(60_000),
    );
    let reference = r##"<use href="#shape"/>"##;
    for (count, accepted) in [(1, true), (72, false)] {
        let body = format!("{definition}{}", reference.repeat(count));
        let path = f.svg_document("use.svg", &body);
        let bytes = fs::read(path).unwrap();
        assert_eq!(super::svg_xml::parse(&bytes).is_some(), accepted);
    }
}

#[test]
fn svg_checks_stylesheet_copies_before_converting_the_scene() {
    let f = Fixture::new();
    let selectors = ["rect", ".a", ".b", ".c", ".d", ".e", ".f", ".g", ".h", ".i"].join(",");
    let stylesheet = format!("<style>{selectors}{{{}}}</style>", "fill:red;".repeat(20));
    let rect = r#"<rect class="a b c d e f g h i" width="12" height="12"/>"#;
    for (count, accepted) in [(2, true), (1000, false)] {
        let path = f.svg_document(
            "stylesheet.svg",
            &format!("{stylesheet}{}", rect.repeat(count)),
        );
        assert_eq!(
            super::svg_xml::parse(&fs::read(&path).unwrap()).is_some(),
            accepted
        );
        assert_eq!(load_svg(&path, 24).is_some(), accepted);
    }
}

#[test]
fn svg_counts_inline_declarations_after_use_expansion() {
    let f = Fixture::new();
    let definitions = format!(
        r#"<defs><rect id="shape" width="12" height="12" style="{}"/></defs>"#,
        "fill:red;".repeat(600)
    );
    let reference = r##"<use href="#shape"/>"##;
    for (count, accepted) in [(1, true), (120, false)] {
        let path = f.svg_document(
            "inline-style.svg",
            &format!("{definitions}{}", reference.repeat(count)),
        );
        assert_eq!(
            super::svg_xml::parse(&fs::read(&path).unwrap()).is_some(),
            accepted
        );
        assert_eq!(load_svg(&path, 24).is_some(), accepted);
    }
}

#[test]
fn svg_checks_filter_copies_before_converting_the_scene() {
    let f = Fixture::new();
    let definitions = format!(
        r#"<defs><filter id="color">{}</filter></defs>"#,
        "<feFlood/>".repeat(8)
    );
    let shapes = r#"<rect width="12" height="12" filter="url(#color)"/>
        <rect width="12" height="12" style="filter: url('#color')"/>"#;
    for (count, accepted) in [(1, true), (300, false)] {
        let path = f.svg_document(
            "filter-copies.svg",
            &format!("{definitions}{}", shapes.repeat(count)),
        );
        assert_eq!(
            super::svg_xml::parse(&fs::read(&path).unwrap()).is_some(),
            accepted
        );
        assert_eq!(load_svg(&path, 24).is_some(), accepted);
    }
}

#[test]
fn svg_does_not_charge_unreferenced_filter_children_to_other_filters() {
    let f = Fixture::new();
    let definitions = format!(
        r#"<defs><filter id="small"><feFlood/></filter><filter id="unused">{}</filter></defs>"#,
        "<feFlood/>".repeat(32),
    );
    let shapes = r#"<rect width="12" height="12" filter="url(#small)"/>"#.repeat(150);
    let path = f.svg_document("unreferenced-filter.svg", &format!("{definitions}{shapes}"));
    assert!(super::svg_xml::parse(&fs::read(path).unwrap()).is_some());
}

#[test]
fn svg_checks_inherited_gradient_copies_before_converting_the_scene() {
    use std::fmt::Write as _;

    let f = Fixture::new();
    let mut stops = String::new();
    for index in 0..40 {
        write!(stops, r#"<stop offset="{index}%" stop-color="blue"/>"#).unwrap();
    }
    let definitions = format!(
        r##"<defs><linearGradient id="color">{stops}</linearGradient>
        <linearGradient id="inherited" href="#color"/></defs>"##
    );
    let shape = r#"<rect width="12" height="12"/>"#;
    for (count, accepted) in [(2, true), (1000, false)] {
        let path = f.svg_document(
            "gradient-copies.svg",
            &format!(
                r#"{definitions}<g fill="url(#inherited)">{}</g>"#,
                shape.repeat(count)
            ),
        );
        assert_eq!(
            super::svg_xml::parse(&fs::read(&path).unwrap()).is_some(),
            accepted
        );
        assert_eq!(load_svg(&path, 24).is_some(), accepted);
    }
}

#[test]
fn svg_limits_dash_expansion_and_scaled_period() {
    let f = Fixture::new();
    for (geometry, dasharray, accepted) in [
        ("M1 8 H22 M1 16 Q12 24 22 16", "2 2", true),
        ("M1 8 H900", ".12 .12", false),
        ("M1 8 H22", ".02 .02", false),
        ("M1 8 H3500", "2 2", true),
        ("M1 8 Q7 8 3500 8", "2 2", false),
    ] {
        let path = f.svg_document("dashes.svg", &format!(
            r#"<g transform="scale(1 0.8)"><path d="{geometry}" fill="none" stroke="black" stroke-dasharray="{dasharray}"/></g>"#
        ));
        assert_eq!(load_svg(&path, 24).is_some(), accepted, "{dasharray}");
    }
}

#[test]
fn unsafe_names_are_rejected_for_theme_lookup() {
    let f = Fixture::new();
    f.icon("escaped.png", 16, 1);
    f.icon("pixmaps/name..png.png", 16, 2);
    f.icon("pixmaps/a\\b.png", 16, 3);
    f.icon("pixmaps/sub/demo.png", 16, 4);
    f.icon("pixmaps/.png", 16, 5);
    let mut resolver = Resolver::new(f.roots());
    for name in [
        "../escaped",
        "name..png",
        "/escaped",
        "sub/demo",
        "a\\b",
        "\0",
        "",
    ] {
        assert!(
            resolver
                .resolve(request(Some(name), Some(name)).into())
                .is_none(),
            "{name:?}"
        );
    }
}

fn request(name: Option<&str>, app_id: Option<&str>) -> IconRequest {
    IconRequest {
        protocol_name: name.map(str::to_owned),
        protocol_buffers: vec![],
        app_id: app_id.map(str::to_owned),
        size: IconSize::new(24.0, koke_geom::Scale120::ONE),
    }
}

fn buffer(width: u32, height: u32, scale: u32, red: u8) -> ProtocolIconBuffer {
    ProtocolIconBuffer {
        scale,
        bitmap: Arc::new(IconBitmap::new(
            width,
            height,
            [red, 0, 0, 255].repeat((width * height) as usize),
        )),
    }
}

#[test]
fn protocol_buffers_choose_nearest_valid_physical_size() {
    let mut invalid = buffer(24, 24, 1, 0);
    Arc::get_mut(&mut invalid.bitmap).unwrap().rgba.pop();
    let buffers = [
        buffer(16, 16, 1, 1),
        invalid,
        buffer(24, 24, 0, 2),
        buffer(28, 11, 2, 3),
        buffer(0, 24, 1, 4),
        buffer(257, 24, 1, 5),
    ];
    let nearest = super::select_protocol_buffer(&buffers, 24).unwrap();
    assert_eq!(
        (nearest.bitmap.width, nearest.bitmap.height, nearest.scale),
        (28, 11, 2)
    );
    assert!(super::select_protocol_buffer(&[], 24).is_none());
}

#[test]
fn resolver_applies_protocol_then_desktop_then_app_id_priority() {
    let f = Fixture::new();
    f.theme("hicolor", "");
    f.icon("system/icons/hicolor/24/apps/protocol.png", 24, 1);
    f.icon("system/icons/hicolor/24/apps/desktop-icon.png", 24, 3);
    f.icon("system/icons/hicolor/24/apps/app.png", 24, 4);
    f.icon("system/icons/hicolor/24/apps/direct.png", 24, 5);
    f.file(
        "user/apps/app.desktop",
        "[Desktop Entry]\nIcon=desktop-icon\n",
    );
    let absolute = f.icon("absolute with space.png", 16, 6);
    let escaped = absolute.display().to_string().replace(' ', "\\s");
    f.file(
        "user/apps/absolute.desktop",
        format!("[Desktop Entry]\nIcon={escaped}\n"),
    );
    let bad = f.file("fake.svg", "<svg");
    f.file(
        "user/apps/direct.desktop",
        format!("[Desktop Entry]\nIcon={}\n", bad.display()),
    );
    let mut resolver = Resolver::new(f.roots());
    let mut ask = request(Some("protocol"), Some("app"));
    ask.protocol_buffers.push(buffer(24, 24, 1, 2));
    assert_eq!(resolver.resolve(ask.clone().into()).unwrap().rgba[0], 1);
    ask.protocol_name = Some("absent".into());
    let shared = resolver.resolve(ask.clone().into()).unwrap();
    assert!(Arc::ptr_eq(&shared, &ask.protocol_buffers[0].bitmap));
    ask.protocol_buffers.clear();
    assert_eq!(resolver.resolve(ask.into()).unwrap().rgba[0], 3);
    for (app, red) in [("direct", 5), ("absolute", 6)] {
        assert_eq!(
            resolver
                .resolve(request(None, Some(app)).into())
                .unwrap()
                .rgba[0],
            red
        );
    }
    assert!(
        resolver
            .resolve(request(absolute.to_str(), None).into())
            .is_none()
    );
    assert!(
        resolver
            .resolve(request(None, Some("missing")).into())
            .is_none()
    );
}

#[test]
fn pixmaps_resolve_svg_without_a_configured_theme_and_prefer_png() {
    let f = Fixture::new();
    f.svg_icon("pixmaps/Alacritty.svg", 1);
    let mut resolver = Resolver::new(f.roots());
    let lookup = request(Some("Alacritty"), None);
    let bitmap = resolver.resolve(lookup.clone().into()).unwrap();
    assert_eq!((bitmap.width, bitmap.height, bitmap.rgba[0]), (24, 24, 1));
    f.icon("pixmaps/Alacritty.png", 16, 2);
    resolver.set_theme(None);
    let bitmap = resolver.resolve(lookup.into()).unwrap();
    assert_eq!((bitmap.width, bitmap.height, bitmap.rgba[0]), (16, 16, 2));
}

#[test]
fn svg_with_only_blocked_images_falls_back_to_a_protocol_bitmap() {
    let f = Fixture::new();
    let external = f.svg_icon("external.svg", 255);
    f.file(
        "pixmaps/blocked.svg",
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">
                <svg x="1" y="1" width="14" height="14" viewBox="0 0 16 16">
                    <image href="{}" width="16" height="16"/>
                </svg>
            </svg>"#,
            external.display()
        ),
    );
    assert!(load_svg(&f.path("pixmaps/blocked.svg"), 24).is_none());
    let mut resolver = Resolver::new(f.roots());
    let mut lookup = request(Some("blocked"), None);
    lookup.protocol_buffers.push(buffer(24, 24, 1, 7));
    let bitmap = resolver.resolve(lookup.clone().into()).unwrap();
    assert!(Arc::ptr_eq(&bitmap, &lookup.protocol_buffers[0].bitmap));
}

#[test]
fn svg_rejects_fully_transparent_pixels_after_rendering() {
    let f = Fixture::new();
    let path = f.svg_document(
        "transparent.svg",
        r#"<rect width="24" height="24" fill-opacity="0.001"/>"#,
    );
    assert!(load_svg(&path, 24).is_none());
}

#[test]
fn desktop_absolute_svg_is_cached_by_physical_size() {
    let f = Fixture::new();
    let path = f.svg_icon("custom.SVG", 7);
    f.file(
        "user/apps/app.desktop",
        format!("[Desktop Entry]\nIcon={}\n", path.display()),
    );
    let mut resolver = Resolver::new(f.roots());
    let mut lookup = request(None, Some("app"));
    let one = resolver.resolve(lookup.clone().into()).unwrap();
    assert_eq!((one.width, one.height, one.rgba[0]), (24, 24, 7));
    let double = koke_geom::Scale120::from_wire(240).unwrap();
    lookup.size = IconSize::new(24.0, double);
    let two = resolver.resolve(lookup.clone().into()).unwrap();
    assert_eq!((two.width, two.height, two.rgba[0]), (48, 48, 7));
    lookup.size = IconSize::new(12.0, double);
    let one_again = resolver.resolve(lookup.into()).unwrap();
    assert!(Arc::ptr_eq(&one, &one_again));
}

#[test]
fn desktop_absolute_paths_cache_png_by_path_and_extensionless_svg_by_size() {
    let f = Fixture::new();
    let double = koke_geom::Scale120::from_wire(240).unwrap();
    let mut resolver = Resolver::new(f.roots());
    for (name, path, red, dimensions) in [
        ("png", f.icon("custom.png", 16, 1), 1, (16, 16)),
        ("no-png-extension", f.icon("raster", 16, 2), 2, (16, 16)),
        ("no-svg-extension", f.svg_icon("vector", 3), 3, (24, 48)),
    ] {
        f.file(
            &format!("user/apps/{name}.desktop"),
            format!("[Desktop Entry]\nIcon={}\n", path.display()),
        );
        resolver.set_theme(None);
        let mut lookup = request(None, Some(name));
        let one = resolver.resolve(lookup.clone().into()).unwrap();
        lookup.size = IconSize::new(24.0, double);
        let two = resolver.resolve(lookup.into()).unwrap();
        assert_eq!((one.width, two.width), dimensions);
        assert_eq!((one.rgba[0], two.rgba[0]), (red, red));
        assert_eq!(Arc::ptr_eq(&one, &two), dimensions.0 == dimensions.1);
    }
}

fn next_result(event_loop: &mut EventLoop<'_, usize>, worker: &IconWorker) -> IconResult {
    for _ in 0..3 {
        let mut wakes = 0;
        event_loop
            .dispatch(Duration::from_secs(3), &mut wakes)
            .unwrap();
        if wakes > 0
            && let Some(result) = worker.poll().pop()
        {
            return result;
        }
    }
    panic!("no icon result after calloop dispatch");
}

#[test]
fn worker_pings_and_invalidates_positive_negative_and_theme_caches() {
    let f = Fixture::new();
    f.theme("First", "");
    f.theme("Second", "");
    f.icon("system/icons/First/24/apps/demo.png", 24, 1);
    f.icon("system/icons/Second/24/apps/demo.png", 24, 2);
    let mut event_loop = EventLoop::try_new().unwrap();
    let (ping, source) = make_ping().unwrap();
    event_loop
        .handle()
        .insert_source(source, |(), (), wakes| *wakes += 1)
        .unwrap();
    let worker = IconWorker::spawn_with_roots(f.roots(), Some("First".into()), ping).unwrap();
    let ask = |slot, name| worker.request(slot, request(Some(name), None)).unwrap();
    let first = ask(10, "demo");
    let result = next_result(&mut event_loop, &worker);
    assert_eq!((result.slot, result.request_id), (10, first));
    let first_bitmap = result.bitmap.unwrap();
    assert_eq!(first_bitmap.rgba[0], 1);

    f.icon("system/icons/First/24/apps/demo.png", 24, 3);
    ask(10, "demo");
    assert!(std::sync::Arc::ptr_eq(
        &next_result(&mut event_loop, &worker).bitmap.unwrap(),
        &first_bitmap
    ));
    ask(11, "late");
    assert!(next_result(&mut event_loop, &worker).bitmap.is_none());
    f.icon("pixmaps/late.png", 24, 4);
    ask(11, "late");
    assert!(next_result(&mut event_loop, &worker).bitmap.is_none());

    let ask_desktop = || worker.request(12, request(None, Some("new-app"))).unwrap();
    ask_desktop();
    assert!(next_result(&mut event_loop, &worker).bitmap.is_none());
    f.file("user/apps/new-app.desktop", "[Desktop Entry]\nIcon=demo\n");
    ask_desktop();
    assert!(next_result(&mut event_loop, &worker).bitmap.is_none());
    worker.reload_theme(Some("First".into()));
    ask_desktop();
    assert_eq!(
        next_result(&mut event_loop, &worker).bitmap.unwrap().rgba[0],
        3
    );
    ask(11, "late");
    assert_eq!(
        next_result(&mut event_loop, &worker).bitmap.unwrap().rgba[0],
        4
    );
    worker.reload_theme(Some("Second".into()));
    ask(10, "demo");
    assert_eq!(
        next_result(&mut event_loop, &worker).bitmap.unwrap().rgba[0],
        2
    );
    ask(11, "late");
    assert_eq!(
        next_result(&mut event_loop, &worker).bitmap.unwrap().rgba[0],
        4
    );
}

#[test]
fn cpu_cache_evicts_least_recently_used_entries_by_bytes_and_count() {
    let mut cache = super::Cache::new(8, 2);
    let icon = |_: &i32| Some(IconBitmap::new(1, 1, vec![0; 4]));
    let first = cache.get_or_load(1, icon).unwrap();
    assert!(cache.get_or_load(2, |_| None).is_none());
    assert!(
        cache
            .get_or_load(2, |_| panic!("negative entry should be cached"))
            .is_none()
    );
    assert!(std::sync::Arc::ptr_eq(
        &first,
        &cache.get_or_load(1, |_| panic!("cache hit")).unwrap()
    ));
    assert!(cache.get_or_load(3, |_| None).is_none());
    assert!(
        cache.get_or_load(2, icon).is_some(),
        "entry limit should evict the older miss"
    );
    let wide = |_: &i32| Some(IconBitmap::new(2, 1, vec![0; 8]));
    assert!(cache.get_or_load(4, wide).is_some());
    assert!(
        cache.get_or_load(2, |_| None).is_none(),
        "byte limit should evict the smaller raster"
    );
}
