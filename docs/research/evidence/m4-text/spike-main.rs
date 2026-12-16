// SPDX-License-Identifier: GPL-3.0-or-later
// Throwaway M4 T1 spike: cosmic-text 0.19 for kokeWM SSD titles. Not product code.
use cosmic_text::{
    Attrs, Buffer, CacheKeyFlags, Ellipsize, EllipsizeHeightLimit, Fallback, Family, FontSystem,
    Hinting, Metrics, PlatformFallback, Shaping, SwashCache, SwashContent, Wrap, fontdb,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let now = LIVE.fetch_add(l.size(), Ordering::Relaxed) + l.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        LIVE.fetch_sub(l.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, n) };
        if !q.is_null() {
            if n >= l.size() {
                let now = LIVE.fetch_add(n - l.size(), Ordering::Relaxed) + n - l.size();
                PEAK.fetch_max(now, Ordering::Relaxed);
            } else {
                LIVE.fetch_sub(l.size() - n, Ordering::Relaxed);
            }
        }
        q
    }
}
#[global_allocator]
static A: Counting = Counting;

fn mib(b: usize) -> String {
    format!("{:.2} MiB", b as f64 / 1048576.0)
}
fn heap() -> usize {
    LIVE.load(Ordering::Relaxed)
}
fn proc_mem() -> String {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let get = |k: &str| {
        s.lines()
            .find(|l| l.starts_with(k))
            .map(|l| l[k.len()..].trim().to_string())
            .unwrap_or_default()
    };
    format!(
        "VmRSS {} (RssAnon {}, RssFile {}), VmHWM {}",
        get("VmRSS:"),
        get("RssAnon:"),
        get("RssFile:"),
        get("VmHWM:")
    )
}

const TITLE_H: f32 = 25.0;
const FONT_SCALE: f32 = 0.8;
const FONT_PX: f32 = TITLE_H * FONT_SCALE;
const OUT: &str = "~/git/kokeWM/target/m4/text-spike/out";
const STRIP_W: f32 = 560.0;
const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];

const TITLES: &[(&str, &str)] = &[
    ("term", "端末 — ~/git/kokeWM"),
    ("firefox", "ファイルの設定を確認する — Mozilla Firefox"),
    ("kanji", "直角三角形の骨格と遍歴、誤字の確認"),
    ("emoji", "🎉 リリースノート v0.4 ✨ 👨\u{200d}👩\u{200d}👧 🇯🇵 ♥\u{fe0f}"),
    ("mixed", "【公式】東京の天気 ☀ 22℃ / ｶﾀｶﾅ（半角）— café"),
    ("bidi", "Chat: שלום עולם / مرحبا بالعالم — 123"),
    ("rtl", "שלום עולם — kokeWM 端末"),
    ("long", "とても長いウィンドウのタイトルが末尾の省略記号で切り詰められることを確かめるための文字列 — kokeWM の題の文字"),
    ("latin", "README.md - kokeWM - Visual Studio Code"),
];

/// Han/Bopomofo fallback that matches on the language subtag, unlike the stock unix list
/// (which compares the whole locale with "ja", so "ja-JP" falls through to CJK SC).
struct KokeFallback;
impl Fallback for KokeFallback {
    fn common_fallback(&self) -> &[&'static str] {
        PlatformFallback.common_fallback()
    }
    fn forbidden_fallback(&self) -> &[&'static str] {
        PlatformFallback.forbidden_fallback()
    }
    fn script_fallback(&self, script: unicode_script::Script, locale: &str) -> &[&'static str] {
        use unicode_script::Script::*;
        match script {
            Han | Bopomofo => {
                let l = locale.to_ascii_lowercase();
                if l.starts_with("ja") {
                    &["Noto Sans CJK JP"]
                } else if l.starts_with("ko") {
                    &["Noto Sans CJK KR"]
                } else if l.starts_with("zh-tw") || l.contains("hant") {
                    &["Noto Sans CJK TC"]
                } else if l.starts_with("zh-hk") {
                    &["Noto Sans CJK HK"]
                } else {
                    &["Noto Sans CJK SC"]
                }
            }
            _ => PlatformFallback.script_fallback(script, locale),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Setup {
    Stock,
    NotoSans,
    KokeJa,
    KokeEn,
}
impl Setup {
    fn name(self) -> &'static str {
        match self {
            Setup::Stock => "C0 stock (FontSystem::new, sans-serif→Open Sans)",
            Setup::NotoSans => "C1 sans-serif→Noto Sans, stock fallback, env locale",
            Setup::KokeJa => "C2 sans-serif→Noto Sans, KokeFallback, env locale",
            Setup::KokeEn => "C3 sans-serif→Noto Sans, stock fallback, locale en-US (no LANG)",
        }
    }
}

fn font_system(setup: Setup, db: &fontdb::Database, env_locale: &str) -> FontSystem {
    let mut db = db.clone();
    if setup != Setup::Stock {
        db.set_sans_serif_family("Noto Sans");
    }
    match setup {
        Setup::Stock | Setup::NotoSans => {
            FontSystem::new_with_locale_and_db(env_locale.to_string(), db)
        }
        Setup::KokeJa => {
            FontSystem::new_with_locale_and_db_and_fallback(env_locale.to_string(), db, KokeFallback)
        }
        Setup::KokeEn => FontSystem::new_with_locale_and_db("en-US".to_string(), db),
    }
}

struct ShapeOpts {
    font_px: f32,
    line_h: f32,
    width: Option<f32>,
    hinting: Hinting,
    flags: CacheKeyFlags,
}
impl ShapeOpts {
    fn logical(width: Option<f32>) -> Self {
        Self {
            font_px: FONT_PX,
            line_h: TITLE_H,
            width,
            hinting: Hinting::Disabled,
            flags: CacheKeyFlags::empty(),
        }
    }
}

fn shape(fs: &mut FontSystem, text: &str, o: &ShapeOpts) -> Buffer {
    let mut buf = Buffer::new(fs, Metrics::new(o.font_px, o.line_h));
    {
        let mut b = buf.borrow_with(fs);
        b.set_wrap(Wrap::None);
        b.set_ellipsize(match o.width {
            Some(_) => Ellipsize::End(EllipsizeHeightLimit::Lines(1)),
            None => Ellipsize::None,
        });
        b.set_hinting(o.hinting);
        b.set_size(o.width, Some(o.line_h));
        b.set_text(
            text,
            &Attrs::new().family(Family::SansSerif).cache_key_flags(o.flags),
            Shaping::Advanced,
            None,
        );
        b.shape_until_scroll(true);
    }
    buf
}

fn line_w(buf: &Buffer) -> f32 {
    buf.layout_runs().map(|r| r.line_w).fold(0.0, f32::max)
}

#[derive(Default, Clone)]
struct RasterStats {
    glyphs: usize,
    color_glyphs: usize,
    color_straight: bool,
    subpixel_mask: usize,
    missing_image: usize,
    max_glyph_px: (u32, u32),
    clipped_px: usize,
}

struct Raster {
    w: u32,
    h: u32,
    px: Vec<u8>,
}

#[inline]
fn mul255(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

/// Rasterizes a shaped buffer to premultiplied RGBA8 (blend-space encoded values; coverage is
/// not decoded; color emoji are straight→premultiplied). `layout_scale` is the factor between
/// the buffer's units and physical px (1.0 when the buffer was laid out in physical px).
fn raster(
    fs: &mut FontSystem,
    cache: &mut SwashCache,
    buf: &Buffer,
    layout_scale: f32,
    w: u32,
    h: u32,
    color: [u8; 4],
) -> (Raster, RasterStats) {
    let mut px = vec![0u8; (w * h * 4) as usize];
    let mut st = RasterStats::default();
    for run in buf.layout_runs() {
        for g in run.glyphs {
            let pg = g.physical((0.0, run.line_y * layout_scale), layout_scale);
            st.glyphs += 1;
            let Some(img) = cache.get_image(fs, pg.cache_key).as_ref() else {
                st.missing_image += 1;
                continue;
            };
            let pw = img.placement.width;
            let ph = img.placement.height;
            st.max_glyph_px = (st.max_glyph_px.0.max(pw), st.max_glyph_px.1.max(ph));
            let x0 = pg.x + img.placement.left;
            let y0 = pg.y - img.placement.top;
            match img.content {
                SwashContent::SubpixelMask => {
                    st.subpixel_mask += 1;
                    continue;
                }
                SwashContent::Color => {
                    st.color_glyphs += 1;
                    if img.data.chunks_exact(4).any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]) {
                        st.color_straight = true;
                    }
                }
                SwashContent::Mask => {}
            }
            for yy in 0..ph as i32 {
                for xx in 0..pw as i32 {
                    let (dx, dy) = (x0 + xx, y0 + yy);
                    let i = (yy * pw as i32 + xx) as usize;
                    let src: [u32; 4] = match img.content {
                        SwashContent::Mask => {
                            let a = mul255(img.data[i] as u32, color[3] as u32);
                            if a == 0 {
                                continue;
                            }
                            [
                                mul255(color[0] as u32, a),
                                mul255(color[1] as u32, a),
                                mul255(color[2] as u32, a),
                                a,
                            ]
                        }
                        _ => {
                            let p = &img.data[i * 4..i * 4 + 4];
                            let a = mul255(p[3] as u32, color[3] as u32);
                            if a == 0 {
                                continue;
                            }
                            [
                                mul255(p[0] as u32, a),
                                mul255(p[1] as u32, a),
                                mul255(p[2] as u32, a),
                                a,
                            ]
                        }
                    };
                    if dx < 0 || dy < 0 || dx >= w as i32 || dy >= h as i32 {
                        st.clipped_px += 1;
                        continue;
                    }
                    let o = ((dy as u32 * w + dx as u32) * 4) as usize;
                    let inv = 255 - src[3];
                    for c in 0..4 {
                        px[o + c] = (src[c] + mul255(px[o + c] as u32, inv)).min(255) as u8;
                    }
                }
            }
        }
    }
    (Raster { w, h, px }, st)
}

fn strip_size(width_log: f32, scale: f32) -> (u32, u32) {
    ((width_log * scale).ceil() as u32, (TITLE_H * scale).ceil() as u32)
}

/// Premultiplied text over the WF active title bar (#222222AA) over the WF background
/// (#1A1A1A), written as opaque RGB for inspection.
fn write_png(path: &str, rasters: &[&Raster]) {
    let w = rasters.iter().map(|r| r.w).max().unwrap();
    let gap = 4;
    let h: u32 = rasters.iter().map(|r| r.h + gap).sum();
    let bg = 0x1A as u32;
    let bar_a = 0xAA as u32;
    let bar = mul255(0x22, bar_a) + mul255(bg, 255 - bar_a);
    let mut rgb = vec![0x40u8; (w * h * 3) as usize];
    let mut y_off = 0;
    for r in rasters {
        for y in 0..r.h {
            for x in 0..w {
                let o = (((y_off + y) * w + x) * 3) as usize;
                if x >= r.w {
                    continue;
                }
                let i = ((y * r.w + x) * 4) as usize;
                let a = r.px[i + 3] as u32;
                for c in 0..3 {
                    rgb[o + c] = (r.px[i + c] as u32 + mul255(bar, 255 - a)).min(255) as u8;
                }
            }
        }
        y_off += r.h + gap;
    }
    let f = std::fs::File::create(path).unwrap();
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(&rgb).unwrap();
}

fn face_name(fs: &FontSystem, id: fontdb::ID) -> String {
    fs.db()
        .face(id)
        .map(|f| f.post_script_name.clone())
        .unwrap_or_else(|| "?".into())
}

fn segments(fs: &FontSystem, buf: &Buffer) -> (Vec<(String, String)>, usize) {
    let mut segs: Vec<(String, String)> = Vec::new();
    let mut notdef = 0;
    for run in buf.layout_runs() {
        for g in run.glyphs {
            if g.glyph_id == 0 {
                notdef += 1;
            }
            let name = face_name(fs, g.font_id);
            let t = run.text.get(g.start..g.end).unwrap_or("?");
            match segs.last_mut() {
                Some((n, s)) if *n == name => s.push_str(t),
                _ => segs.push((name, t.to_string())),
            }
        }
    }
    (segs, notdef)
}

fn visible_text(buf: &Buffer) -> String {
    let mut s = String::new();
    for run in buf.layout_runs() {
        for g in run.glyphs {
            s.push_str(run.text.get(g.start..g.end).unwrap_or("?"));
            s.push('|');
        }
    }
    s
}

fn stats(mut v: Vec<Duration>) -> (f64, f64, f64) {
    v.sort();
    let us = |d: Duration| d.as_secs_f64() * 1e6;
    let med = us(v[v.len() / 2]);
    let p99 = us(v[((v.len() as f64 * 0.99) as usize).min(v.len() - 1)]);
    (med, p99, us(*v.last().unwrap()))
}

fn diff(a: &Raster, b: &Raster) -> (usize, u8, i64) {
    let w = a.w.min(b.w);
    let h = a.h.min(b.h);
    let (mut n, mut m, mut ink) = (0usize, 0u8, 0i64);
    for y in 0..h {
        for x in 0..w {
            let ia = ((y * a.w + x) * 4 + 3) as usize;
            let ib = ((y * b.w + x) * 4 + 3) as usize;
            let d = a.px[ia].abs_diff(b.px[ib]);
            if d != 0 {
                n += 1;
                m = m.max(d);
            }
            ink += b.px[ib] as i64 - a.px[ia] as i64;
        }
    }
    (n, m, ink)
}

fn cache_bytes(c: &SwashCache) -> (usize, usize) {
    let n = c.image_cache.len();
    let b = c
        .image_cache
        .values()
        .map(|v| v.as_ref().map_or(0, |i| i.data.capacity()))
        .sum();
    (n, b)
}

fn main() {
    let mut r = String::new();
    let white = [255, 255, 255, 255];
    std::fs::create_dir_all(OUT).unwrap();
    writeln!(r, "# raw output").unwrap();
    writeln!(r, "env LANG={:?} LANGUAGE={:?} LC_ALL={:?}", std::env::var("LANG").ok(), std::env::var("LANGUAGE").ok(), std::env::var("LC_ALL").ok()).unwrap();
    writeln!(r, "start: heap {} / {}", mib(heap()), proc_mem()).unwrap();

    // 1. Font database scan (FontSystem::new == fontdb load_system_fonts via fontconfig dirs).
    let h0 = heap();
    let t = Instant::now();
    let fs0 = FontSystem::new();
    let scan1 = t.elapsed();
    let env_locale = fs0.locale().to_string();
    let faces = fs0.db().len();
    let h_db = heap() - h0;
    writeln!(r, "FontSystem::new #1: {:.1} ms, faces {}, locale {:?}, heap +{} ; {}", scan1.as_secs_f64() * 1e3, faces, env_locale, mib(h_db), proc_mem()).unwrap();
    let (_, db) = fs0.into_locale_and_db();
    let t = Instant::now();
    let fs_again = FontSystem::new();
    writeln!(r, "FontSystem::new #2: {:.1} ms", t.elapsed().as_secs_f64() * 1e3).unwrap();
    drop(fs_again);
    let t = Instant::now();
    let mut db2 = fontdb::Database::new();
    db2.load_system_fonts();
    writeln!(r, "fontdb load_system_fonts alone: {:.1} ms, faces {}, fontdb sans-serif from fontconfig alias = {:?} (cosmic-text FontSystem::new overrides it)", t.elapsed().as_secs_f64() * 1e3, db2.len(), db2.family_name(&Family::SansSerif)).unwrap();
    drop(db2);
    let fams = ["Open Sans", "Noto Sans", "Noto Sans CJK JP", "Noto Sans CJK SC", "Noto Color Emoji", "Noto Sans Hebrew", "Noto Sans Arabic", "Noto Sans Symbols", "Noto Sans Symbols2", "DejaVu Sans", "Hiragino Sans"];
    for f in fams {
        let n = db.faces().filter(|fi| fi.families.iter().any(|(n, _)| n == f)).count();
        writeln!(r, "  family {f:?}: {n} faces").unwrap();
    }

    // 2. First-ever shaping in a fresh FontSystem (font parse cost).
    {
        let mut fs = font_system(Setup::KokeJa, &db, &env_locale);
        let mut cache = SwashCache::new();
        writeln!(r, "\n## first use (C2)").unwrap();
        for (name, text) in [TITLES[0], TITLES[3], TITLES[5]] {
            let h1 = heap();
            let t = Instant::now();
            let buf = shape(&mut fs, text, &ShapeOpts::logical(Some(STRIP_W)));
            let ts = t.elapsed();
            let (w, h) = strip_size(STRIP_W, 1.5);
            let t = Instant::now();
            let _ = raster(&mut fs, &mut cache, &buf, 1.5, w, h, white);
            let tr = t.elapsed();
            writeln!(r, "first {name}: shape {:.2} ms, raster@1.5 {:.2} ms, heap +{} ; {}", ts.as_secs_f64() * 1e3, tr.as_secs_f64() * 1e3, mib(heap() - h1), proc_mem()).unwrap();
        }
    }

    // 3. Fallback chain per setup.
    writeln!(r, "\n## fallback (font per glyph run), logical layout at {FONT_PX}px").unwrap();
    let setups = [Setup::Stock, Setup::NotoSans, Setup::KokeJa, Setup::KokeEn];
    let mut kanji_rasters: Vec<Raster> = Vec::new();
    for s in setups {
        let mut fs = font_system(s, &db, &env_locale);
        let mut cache = SwashCache::new();
        writeln!(r, "### {}", s.name()).unwrap();
        for (name, text) in TITLES {
            let buf = shape(&mut fs, text, &ShapeOpts::logical(None));
            let (segs, notdef) = segments(&fs, &buf);
            let segs: Vec<String> = segs.iter().map(|(f, t)| format!("{f}[{t}]")).collect();
            writeln!(r, "{name}: w={:.1} notdef={notdef} rtl={:?} :: {}", line_w(&buf), buf.layout_runs().next().map(|r| r.rtl), segs.join(" ")).unwrap();
            if *name == "kanji" {
                let (w, h) = strip_size(line_w(&buf) + 4.0, 1.5);
                kanji_rasters.push(raster(&mut fs, &mut cache, &buf, 1.5, w, h, white).0);
            }
        }
    }
    let (n, m, ink) = diff(&kanji_rasters[1], &kanji_rasters[2]);
    writeln!(r, "kanji raster C1 (SC han) vs C2 (JP han) at 1.5: {n} px differ, max {m}, ink {ink:+}").unwrap();
    write_png(&format!("{OUT}/kanji_C0_C1_C2_C3_s1.5.png"), &kanji_rasters.iter().collect::<Vec<_>>());

    // The recommended setup for the rest.
    let mut fs = font_system(Setup::KokeJa, &db, &env_locale);

    // 4. Metrics: line box, baseline, ink overflow per scale.
    writeln!(r, "\n## line metrics and strips (C2, width {STRIP_W} logical)").unwrap();
    let mut cache = SwashCache::new();
    for scale in [1.0f32, 1.5] {
        let mut rasters = Vec::new();
        for (name, text) in TITLES {
            let buf = shape(&mut fs, text, &ShapeOpts::logical(Some(STRIP_W)));
            let run = buf.layout_runs().next().unwrap();
            let (w, h) = strip_size(STRIP_W, scale);
            let (ras, st) = raster(&mut fs, &mut cache, &buf, scale, w, h, white);
            writeln!(r, "s{scale} {name}: strip {w}x{h} ({} B), line_w {:.1}, line_y {:.2} (phys baseline {}), glyphs {}, color {} (straight src {}), max glyph img {}x{}, clipped px {}, subpixel {}, noimg {}",
                w * h * 4, run.line_w, run.line_y, (run.line_y * scale).trunc(), st.glyphs, st.color_glyphs, st.color_straight, st.max_glyph_px.0, st.max_glyph_px.1, st.clipped_px, st.subpixel_mask, st.missing_image).unwrap();
            let inked = ras.px.chunks_exact(4).filter(|p| p[3] != 0).count();
            let bad = ras.px.chunks_exact(4).filter(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]).count();
            let ink_right = (0..ras.w).rev().find(|&x| (0..ras.h).any(|y| ras.px[((y * ras.w + x) * 4 + 3) as usize] != 0)).map_or(0, |x| x + 1);
            writeln!(r, "    inked px {inked}, ink right edge {ink_right} px (line_w*scale {:.1}), premul violations {bad}", run.line_w * scale).unwrap();
            write_png(&format!("{OUT}/{name}_s{scale}.png"), &[&ras]);
            rasters.push(ras);
        }
        write_png(&format!("{OUT}/sheet_s{scale}.png"), &rasters.iter().collect::<Vec<_>>());
    }
    {
        let ac = fs.get_font_matches(&Attrs::new().family(Family::SansSerif));
        let _ = ac;
    }

    // 5. Ellipsis at several widths.
    writeln!(r, "\n## ellipsis (C2)").unwrap();
    let mut ell = Vec::new();
    for (name, text) in [TITLES[0], TITLES[7], TITLES[5], TITLES[6], TITLES[3]] {
        for width in [560.0f32, 300.0, 160.0, 90.0, 30.0] {
            let buf = shape(&mut fs, text, &ShapeOpts::logical(Some(width)));
            let lw = line_w(&buf);
            writeln!(r, "{name} width {width}: line_w {lw:.1} fits={} :: {}", lw <= width + 0.01, visible_text(&buf)).unwrap();
            if name == "rtl" || name == "bidi" {
                let pos: Vec<String> = buf.layout_runs().flat_map(|run| { let text = run.text; run.glyphs.iter().map(move |g| format!("{:.0}:{}", g.x, text.get(g.start..g.end).filter(|t| !t.is_empty()).unwrap_or("…"))) }).collect();
                writeln!(r, "    x:glyph {}", pos.join(" ")).unwrap();
            }
            if width == 160.0 || width == 300.0 {
                let (w, h) = strip_size(width, 1.5);
                ell.push(raster(&mut fs, &mut cache, &buf, 1.5, w, h, white).0);
            }
        }
    }
    write_png(&format!("{OUT}/ellipsis_s1.5.png"), &ell.iter().collect::<Vec<_>>());

    // 6. Layout-in-logical-then-scale (A) vs layout-in-physical (B), hinting.
    writeln!(r, "\n## A (logical layout, raster at scale, swash hint on) vs variants, alpha diff").unwrap();
    for scale in [1.0f32, 1.25, 1.5] {
        for (name, text) in [TITLES[0], TITLES[2], TITLES[8]] {
            let mut c = SwashCache::new();
            let (w, h) = strip_size(STRIP_W, scale);
            let a_buf = shape(&mut fs, text, &ShapeOpts::logical(Some(STRIP_W)));
            let (a, _) = raster(&mut fs, &mut c, &a_buf, scale, w, h, white);
            let nh_buf = shape(&mut fs, text, &ShapeOpts { flags: CacheKeyFlags::DISABLE_HINTING, ..ShapeOpts::logical(Some(STRIP_W)) });
            let (nh, _) = raster(&mut fs, &mut c, &nh_buf, scale, w, h, white);
            let b_opts = |hinting| ShapeOpts { font_px: FONT_PX * scale, line_h: TITLE_H * scale, width: Some(STRIP_W * scale), hinting, flags: CacheKeyFlags::empty() };
            let b_buf = shape(&mut fs, text, &b_opts(Hinting::Disabled));
            let (b, _) = raster(&mut fs, &mut c, &b_buf, 1.0, w, h, white);
            let bh_buf = shape(&mut fs, text, &b_opts(Hinting::Enabled));
            let (bh, _) = raster(&mut fs, &mut c, &bh_buf, 1.0, w, h, white);
            let fmt = |(n, m, ink): (usize, u8, i64)| format!("{n} px differ, max {m}, ink {ink:+}");
            writeln!(r, "s{scale} {name}: A w={:.2}; A vs A-nohint: {}; A vs B(phys,metrics-hint off) w={:.2}: {}; A vs B(phys,metrics-hint on) w={:.2}: {}",
                line_w(&a_buf) * scale, fmt(diff(&a, &nh)), line_w(&b_buf), fmt(diff(&a, &b)), line_w(&bh_buf), fmt(diff(&a, &bh))).unwrap();
            if scale == 1.5 && name == "latin" {
                write_png(&format!("{OUT}/hinting_latin_s1.5_A_Anohint_B_Bhint.png"), &[&a, &nh, &b, &bh]);
            }
            if scale == 1.5 && name == "kanji" {
                write_png(&format!("{OUT}/hinting_kanji_s1.5_A_Anohint_B_Bhint.png"), &[&a, &nh, &b, &bh]);
            }
        }
    }

    // 7. Timing per title and scale.
    writeln!(r, "\n## timing (C2, release, µs: median / p99 / max)").unwrap();
    writeln!(r, "| title | scale | shape+layout warm | raster cold glyph cache | raster warm | shape+raster warm | strip bytes |").unwrap();
    let mut all_cold = Vec::new();
    let mut all_warm = Vec::new();
    for scale in SCALES {
        let mut warm_cache = SwashCache::new();
        for (name, text) in TITLES {
            let (w, h) = strip_size(STRIP_W, scale);
            let mut shape_t = Vec::new();
            for _ in 0..200 {
                let t = Instant::now();
                let b = shape(&mut fs, text, &ShapeOpts::logical(Some(STRIP_W)));
                shape_t.push(t.elapsed());
                drop(b);
            }
            let buf = shape(&mut fs, text, &ShapeOpts::logical(Some(STRIP_W)));
            let mut cold_t = Vec::new();
            for _ in 0..20 {
                let mut c = SwashCache::new();
                let t = Instant::now();
                let _ = raster(&mut fs, &mut c, &buf, scale, w, h, white);
                cold_t.push(t.elapsed());
            }
            let _ = raster(&mut fs, &mut warm_cache, &buf, scale, w, h, white);
            let mut warm_t = Vec::new();
            for _ in 0..200 {
                let t = Instant::now();
                let _ = raster(&mut fs, &mut warm_cache, &buf, scale, w, h, white);
                warm_t.push(t.elapsed());
            }
            let mut both_t = Vec::new();
            for _ in 0..200 {
                let t = Instant::now();
                let b = shape(&mut fs, text, &ShapeOpts::logical(Some(STRIP_W)));
                let _ = raster(&mut fs, &mut warm_cache, &b, scale, w, h, white);
                both_t.push(t.elapsed());
            }
            let f = |(a, b, c): (f64, f64, f64)| format!("{a:.0} / {b:.0} / {c:.0}");
            let st = stats(shape_t);
            let cold = stats(cold_t);
            let warm = stats(warm_t);
            all_cold.push(cold.0 + st.0);
            all_warm.push(stats(both_t.clone()).0);
            writeln!(r, "| {name} | {scale} | {} | {} | {} | {} | {} |", f(st), f(cold), f(warm), f(stats(both_t)), w * h * 4).unwrap();
        }
        let (n, b) = cache_bytes(&warm_cache);
        writeln!(r, "glyph cache after all titles at {scale}: {n} entries, {} image bytes", b).unwrap();
    }
    let mx = |v: &Vec<f64>| v.iter().cloned().fold(0.0, f64::max);
    writeln!(r, "max median shape+cold raster {:.0} µs; max median warm shape+raster {:.0} µs", mx(&all_cold), mx(&all_warm)).unwrap();

    // 8. Subpixel bins: unique cache keys vs unique (font, glyph, size).
    {
        let mut c = SwashCache::new();
        let mut gl = HashSet::new();
        for scale in SCALES {
            for (_, text) in TITLES {
                let buf = shape(&mut fs, text, &ShapeOpts::logical(Some(STRIP_W)));
                let (w, h) = strip_size(STRIP_W, scale);
                let _ = raster(&mut fs, &mut c, &buf, scale, w, h, white);
                for run in buf.layout_runs() {
                    for g in run.glyphs {
                        gl.insert((g.font_id, g.glyph_id, (scale * 100.0) as u32));
                    }
                }
            }
        }
        let (n, b) = cache_bytes(&c);
        writeln!(r, "\n## glyph cache: all titles × {} scales: {n} cache keys ({} B images) for {} distinct (font, glyph, scale); avg {:.0} B/entry", SCALES.len(), b, gl.len(), b as f64 / n as f64).unwrap();
        let mut by_font: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for (k, v) in &c.image_cache {
            let e = by_font.entry(face_name(&fs, k.font_id)).or_default();
            e.0 += 1;
            e.1 += v.as_ref().map_or(0, |i| i.data.len());
        }
        for (f, (n, b)) in by_font {
            writeln!(r, "  {f}: {n} entries, {b} B").unwrap();
        }
    }

    // 9. A many-windows estimate: 100 distinct titles × 2 scales.
    {
        let h1 = heap();
        let t = Instant::now();
        let mut c = SwashCache::new();
        let mut keep = Vec::new();
        for i in 0..100 {
            let text = format!("{} #{i}", TITLES[i % TITLES.len()].1);
            let buf = shape(&mut fs, &text, &ShapeOpts::logical(Some(STRIP_W)));
            for scale in [1.0f32, 1.5] {
                let (w, h) = strip_size(STRIP_W, scale);
                keep.push(raster(&mut fs, &mut c, &buf, scale, w, h, white).0);
            }
            keep.len();
        }
        let el = t.elapsed();
        let ras_b: usize = keep.iter().map(|r| r.px.len()).sum();
        let (n, b) = cache_bytes(&c);
        writeln!(r, "\n## 100 titles × (1.0, 1.5): {:.1} ms total, rasters {} ({} each avg), glyph cache {n} entries {} ; heap +{} ; {}", el.as_secs_f64() * 1e3, mib(ras_b), ras_b / keep.len(), mib(b), mib(heap() - h1), proc_mem()).unwrap();
    }

    writeln!(r, "\nend: heap {} (peak {}) ; {}", mib(heap()), mib(PEAK.load(Ordering::Relaxed)), proc_mem()).unwrap();
    print!("{r}");
}

#[allow(dead_code)]
fn worker_bounds() {
    fn send<T: Send + 'static>() {}
    send::<FontSystem>();
    send::<SwashCache>();
    send::<Buffer>();
}
