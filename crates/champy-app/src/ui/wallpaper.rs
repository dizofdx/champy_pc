use champy_core::model::WallpaperFit;
use champy_win::mp4_decoder::Mp4LoopDecoder;
use egui::{pos2, ColorImage, Rect, TextureHandle, TextureOptions};
use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, DynamicImage, RgbaImage};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::{Duration, Instant};

const MAX_ANIM_FILE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_ANIM_W: u32 = 1280;
const MAX_ANIM_H: u32 = 720;
const MAX_ANIM_FRAMES: usize = 120;
const MAX_ANIM_RAM_BYTES: usize = 96 * 1024 * 1024;
const MIN_FRAME_MS: u64 = 42; // <= 24 fps

struct CachedAnimFrame {
    image: ColorImage,
    delay: Duration,
}

enum WallpaperKind {
    None,
    Static,
    AnimatedFrames {
        frames: Vec<CachedAnimFrame>,
        idx: usize,
        next_at: Instant,
    },
    Mp4 {
        decoder: Mp4LoopDecoder,
        last_poll: Instant,
    },
}

pub struct WallpaperEngine {
    loaded_path: Option<String>,
    loaded_blur: f32,
    pub main_tex: Option<TextureHandle>,
    pub blur_tex: Option<TextureHandle>,
    pub blur_needs_cpu: bool,
    pub main_size: [usize; 2],
    pub palette_extracted: Option<Vec<[u8; 3]>>,
    pub last_error: Option<String>,
    pub version_tick: u64,
    paused: bool,
    kind: WallpaperKind,
    slideshow_dir: Option<String>,
    slideshow_files: Vec<String>,
    slideshow_idx: usize,
    slideshow_next_at: Option<Instant>,
}

impl Default for WallpaperEngine {
    fn default() -> Self {
        Self {
            loaded_path: None,
            loaded_blur: 0.0,
            main_tex: None,
            blur_tex: None,
            blur_needs_cpu: false,
            main_size: [0, 0],
            palette_extracted: None,
            last_error: None,
            version_tick: 0,
            paused: false,
            kind: WallpaperKind::None,
            slideshow_dir: None,
            slideshow_files: Vec::new(),
            slideshow_idx: 0,
            slideshow_next_at: None,
        }
    }
}

impl WallpaperEngine {
    /// Updates folder slideshow state and returns a path to display when a slideshow folder is active.
    /// Strict autopause: never advances while `self.paused == true`.
    pub fn resolve_slideshow_path(&mut self, dir: Option<&str>, interval_minutes: u32) -> Option<String> {
        let Some(d) = dir.filter(|s| !s.trim().is_empty()) else {
            self.slideshow_dir = None;
            self.slideshow_files.clear();
            self.slideshow_next_at = None;
            return None;
        };
        if self.slideshow_dir.as_deref() != Some(d) {
            self.slideshow_dir = Some(d.to_string());
            let mut files = Vec::new();
            if let Ok(rd) = std::fs::read_dir(d) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_file() {
                        if let Some(ext) = p.extension().and_then(|x| x.to_str()).map(|x| x.to_ascii_lowercase()) {
                            if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "mp4") {
                                files.push(p.to_string_lossy().into_owned());
                            }
                        }
                    }
                }
            }
            files.sort();
            self.slideshow_files = files;
            self.slideshow_idx = 0;
            self.slideshow_next_at = Some(Instant::now() + Duration::from_secs(interval_minutes.clamp(1, 60) as u64 * 60));
        }
        if self.slideshow_files.is_empty() {
            return None;
        }
        if !self.paused && self.slideshow_files.len() > 1 {
            if let Some(next_at) = self.slideshow_next_at {
                if Instant::now() >= next_at {
                    self.slideshow_idx = (self.slideshow_idx + 1) % self.slideshow_files.len();
                    self.slideshow_next_at = Some(Instant::now() + Duration::from_secs(interval_minutes.clamp(1, 60) as u64 * 60));
                }
            }
        }
        self.slideshow_files.get(self.slideshow_idx).cloned()
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if let WallpaperKind::Mp4 { decoder, .. } = &self.kind {
            decoder.set_paused(paused);
        }
    }

    pub fn is_animated(&self) -> bool {
        matches!(self.kind, WallpaperKind::AnimatedFrames { .. } | WallpaperKind::Mp4 { .. })
    }

    pub fn clear(&mut self) {
        self.loaded_path = None;
        self.main_tex = None;
        self.blur_tex = None;
        self.main_size = [0, 0];
        self.kind = WallpaperKind::None;
        self.version_tick = self.version_tick.wrapping_add(1);
    }

    pub fn ensure_loaded(&mut self, ctx: &egui::Context, path: Option<&str>, blur_strength: f32, use_gpu_blur: bool) {
        let sigma = blur_strength.clamp(2.0, 24.0);
        let same_path = self.loaded_path.as_deref() == path;
        let same_blur = (self.loaded_blur - sigma).abs() < 0.75;
        if same_path && same_blur {
            return;
        }
        let path_changed = !same_path;
        self.loaded_path = path.map(str::to_string);
        self.loaded_blur = sigma;

        if path_changed {
            self.main_tex = None;
            self.blur_tex = None;
            self.main_size = [0, 0];
            self.kind = WallpaperKind::None;
            self.palette_extracted = None;
            self.last_error = None;
        }

        let Some(p_str) = path.filter(|s| !s.trim().is_empty()) else {
            return;
        };
        let p = Path::new(p_str);
        if !p.exists() {
            if path_changed {
                self.last_error = Some("Файл обоев не найден".to_string());
            }
            return;
        }

        if !path_changed {
            // Only blur strength changed on existing static wallpaper.
            if !use_gpu_blur {
                self.blur_needs_cpu = true;
            }
            self.version_tick = self.version_tick.wrapping_add(1);
            return;
        }

        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        if ext == "mp4" {
            match Mp4LoopDecoder::spawn(p) {
                Ok(decoder) => {
                    decoder.set_paused(self.paused);
                    self.kind = WallpaperKind::Mp4 {
                        decoder,
                        last_poll: Instant::now(),
                    };
                    self.blur_needs_cpu = !use_gpu_blur;
                    self.version_tick = self.version_tick.wrapping_add(1);
                }
                Err(e) => {
                    self.last_error = Some(e);
                }
            }
            return;
        }

        if matches!(ext.as_str(), "gif" | "webp") {
            if let Ok(Some(frames)) = try_load_animated_frames(p, &ext) {
                if let Some(first) = frames.first() {
                    let sz = first.image.resolution();
                    self.main_size = sz;
                    self.main_tex = Some(ctx.load_texture("app_wallpaper", first.image.clone(), TextureOptions::LINEAR));
                    let rgba = color_image_to_rgba(&first.image);
                    self.palette_extracted = Some(extract_dominant_palette(&rgba));
                    self.upload_blur_texture(ctx, &rgba, sigma, use_gpu_blur);
                    let delay = first.delay;
                    self.kind = WallpaperKind::AnimatedFrames {
                        frames,
                        idx: 0,
                        next_at: Instant::now() + delay,
                    };
                    self.version_tick = self.version_tick.wrapping_add(1);
                    return;
                }
            }
        }

        // Static fallback (PNG / JPG / JPEG / static WebP / single-frame GIF)
        let Ok(img) = image::open(p) else {
            self.last_error = Some("Не удалось загрузить изображение обоев".to_string());
            return;
        };
        let resized = if img.width() > 1600 || img.height() > 1000 {
            img.resize(1600, 1000, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        let rgba = resized.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        self.main_size = size;
        let color_img = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        self.main_tex = Some(ctx.load_texture("app_wallpaper", color_img, TextureOptions::LINEAR));
        self.palette_extracted = Some(extract_dominant_palette(&rgba));
        self.upload_blur_texture(ctx, &rgba, sigma, use_gpu_blur);
        self.kind = WallpaperKind::Static;
        self.version_tick = self.version_tick.wrapping_add(1);
    }

    fn upload_blur_texture(&mut self, ctx: &egui::Context, rgba: &RgbaImage, sigma: f32, use_gpu_blur: bool) {
        let dyn_img = DynamicImage::ImageRgba8(rgba.clone());
        let small = dyn_img.resize(320, 180, image::imageops::FilterType::Triangle);
        let b_rgba = if use_gpu_blur {
            small.to_rgba8()
        } else {
            image::imageops::blur(&small, (sigma * 0.45).clamp(1.2, 10.0))
        };
        let bsize = [b_rgba.width() as usize, b_rgba.height() as usize];
        let bimg = ColorImage::from_rgba_unmultiplied(bsize, b_rgba.as_raw());
        if let Some(tex) = &mut self.blur_tex {
            tex.set(bimg, TextureOptions::LINEAR);
        } else {
            self.blur_tex = Some(ctx.load_texture("app_wallpaper_blur", bimg, TextureOptions::LINEAR));
        }
        self.blur_needs_cpu = false;
    }

    /// Advances live wallpaper frame if active and not paused.
    /// Strict autopause: when `self.paused == true`, zero CPU/GPU work and zero repaint requests.
    pub fn tick(&mut self, ctx: &egui::Context, use_gpu_blur: bool) {
        if self.paused {
            return;
        }
        let sigma = self.loaded_blur;
        let now = Instant::now();
        let mut extracted_pal: Option<Vec<[u8; 3]>> = None;
        let mut first_blur_rgba: Option<RgbaImage> = None;

        match &mut self.kind {
            WallpaperKind::None | WallpaperKind::Static => {}
            WallpaperKind::AnimatedFrames {
                frames,
                idx,
                next_at,
            } => {
                if frames.len() > 1 {
                    if now >= *next_at {
                        *idx = (*idx + 1) % frames.len();
                        let fr = &frames[*idx];
                        if let Some(tex) = &mut self.main_tex {
                            tex.set(fr.image.clone(), TextureOptions::LINEAR);
                        } else {
                            self.main_tex = Some(ctx.load_texture("app_wallpaper", fr.image.clone(), TextureOptions::LINEAR));
                        }
                        self.main_size = fr.image.resolution();
                        *next_at = now + fr.delay;
                        self.version_tick = self.version_tick.wrapping_add(1);
                    }
                    let wait = next_at.saturating_duration_since(now).max(Duration::from_millis(16));
                    ctx.request_repaint_after(wait);
                }
            }
            WallpaperKind::Mp4 { decoder, last_poll } => {
                if let Some(err) = decoder.take_error() {
                    self.last_error = Some(err);
                    self.kind = WallpaperKind::None;
                    return;
                }
                if let Some(frame) = decoder.take_frame() {
                    let size = [frame.width, frame.height];
                    let color_img = ColorImage::from_rgba_unmultiplied(size, &frame.rgba);
                    let need_init = self.main_tex.is_none();
                    if let Some(tex) = &mut self.main_tex {
                        tex.set(color_img, TextureOptions::LINEAR);
                    } else {
                        self.main_tex = Some(ctx.load_texture("app_wallpaper", color_img, TextureOptions::LINEAR));
                    }
                    self.main_size = size;
                    if need_init {
                        if let Some(rgba) = RgbaImage::from_raw(frame.width as u32, frame.height as u32, frame.rgba) {
                            extracted_pal = Some(extract_dominant_palette(&rgba));
                            first_blur_rgba = Some(rgba);
                        }
                    }
                    self.version_tick = self.version_tick.wrapping_add(1);
                }
                if decoder.is_alive() {
                    *last_poll = now;
                    ctx.request_repaint_after(Duration::from_millis(MIN_FRAME_MS));
                }
            }
        }

        if let Some(pal) = extracted_pal {
            self.palette_extracted = Some(pal);
        }
        if let Some(rgba) = first_blur_rgba {
            self.upload_blur_texture(ctx, &rgba, sigma, use_gpu_blur);
        }
    }

    pub fn compute_uv(&self, full_rect: Rect, fit: WallpaperFit, focal: [f32; 2]) -> Option<(Rect, Rect)> {
        let tex = self.main_tex.as_ref()?;
        let tex_sz = tex.resolution_vec2();
        if tex_sz.x <= 0.0 || tex_sz.y <= 0.0 {
            return None;
        }
        let rect_ar = full_rect.width() / full_rect.height().max(1.0);
        let tex_ar = tex_sz.x / tex_sz.y;
        let fx = focal[0].clamp(0.0, 1.0);
        let fy = focal[1].clamp(0.0, 1.0);
        match fit {
            WallpaperFit::Cover => {
                let uv = if rect_ar > tex_ar {
                    let h = tex_ar / rect_ar;
                    let y0 = (1.0 - h) * fy;
                    Rect::from_min_max(pos2(0.0, y0), pos2(1.0, y0 + h))
                } else {
                    let w = rect_ar / tex_ar;
                    let x0 = (1.0 - w) * fx;
                    Rect::from_min_max(pos2(x0, 0.0), pos2(x0 + w, 1.0))
                };
                Some((full_rect, uv))
            }
            WallpaperFit::Contain => {
                let draw_rect = if rect_ar > tex_ar {
                    let w = full_rect.height() * tex_ar;
                    let x0 = full_rect.left() + (full_rect.width() - w) * fx;
                    Rect::from_min_max(pos2(x0, full_rect.top()), pos2(x0 + w, full_rect.bottom()))
                } else {
                    let h = full_rect.width() / tex_ar;
                    let y0 = full_rect.top() + (full_rect.height() - h) * fy;
                    Rect::from_min_max(pos2(full_rect.left(), y0), pos2(full_rect.right(), y0 + h))
                };
                Some((draw_rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))))
            }
        }
    }
}

fn try_load_animated_frames(path: &Path, ext: &str) -> Result<Option<Vec<CachedAnimFrame>>, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_ANIM_FILE_BYTES {
        return Err("Анимированный файл обоев превышает лимит 20 МБ".to_string());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    let reader = BufReader::new(file);

    let iter: image::Frames<'_> = match ext {
        "gif" => {
            let dec = GifDecoder::new(reader).map_err(|e| e.to_string())?;
            dec.into_frames()
        }
        "webp" => {
            let dec = WebPDecoder::new(reader).map_err(|e| e.to_string())?;
            if !dec.has_animation() {
                return Ok(None);
            }
            dec.into_frames()
        }
        _ => return Ok(None),
    };

    let mut out = Vec::new();
    let mut ram_used = 0usize;
    for fr_res in iter.take(MAX_ANIM_FRAMES) {
        let Ok(fr) = fr_res else { break };
        let delay_raw: Duration = fr.delay().into();
        let delay = delay_raw.max(Duration::from_millis(MIN_FRAME_MS));
        let buf = fr.into_buffer();
        let resized = if buf.width() > MAX_ANIM_W || buf.height() > MAX_ANIM_H {
            DynamicImage::ImageRgba8(buf)
                .resize(MAX_ANIM_W, MAX_ANIM_H, image::imageops::FilterType::Triangle)
                .to_rgba8()
        } else {
            buf
        };
        let bytes = resized.as_raw().len();
        if ram_used + bytes > MAX_ANIM_RAM_BYTES {
            break;
        }
        ram_used += bytes;
        let sz = [resized.width() as usize, resized.height() as usize];
        out.push(CachedAnimFrame {
            image: ColorImage::from_rgba_unmultiplied(sz, resized.as_raw()),
            delay,
        });
    }
    if out.len() <= 1 {
        Ok(None)
    } else {
        Ok(Some(out))
    }
}

fn color_image_to_rgba(ci: &ColorImage) -> RgbaImage {
    let pixels = ci.pixels();
    let sz = ci.resolution();
    let mut raw = Vec::with_capacity(pixels.len() * 4);
    for px in pixels {
        let [r, g, b, a] = px.to_srgba_unmultiplied();
        raw.extend_from_slice(&[r, g, b, a]);
    }
    RgbaImage::from_raw(sz[0] as u32, sz[1] as u32, raw)
        .unwrap_or_else(|| RgbaImage::new(1, 1))
}

/// Fast OKLab k-means (k=4) on a 64x64 downscale (`< 2 ms`) returning 3-4 distinct dominant RGB colors.
/// Discards near-black, near-white, and near-gray pixels so extracted accents stay vivid yet balanced.
pub fn extract_dominant_palette(img: &RgbaImage) -> Vec<[u8; 3]> {
    let thumb = DynamicImage::ImageRgba8(img.clone())
        .resize_exact(64, 64, image::imageops::FilterType::Triangle)
        .to_rgba8();

    let mut samples: Vec<[f32; 3]> = Vec::with_capacity(4096);
    for px in thumb.pixels() {
        if px[3] < 128 {
            continue;
        }
        let lab = rgb_to_oklab(px[0], px[1], px[2]);
        let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
        if lab[0] > 0.14 && lab[0] < 0.93 && chroma > 0.035 {
            samples.push(lab);
        }
    }
    if samples.len() < 8 {
        return vec![[0xC8, 0xDA, 0x9B], [0x76, 0xA8, 0xC8], [0xD4, 0x98, 0x7A]];
    }

    let k = 4usize.min(samples.len());
    // Spread initial centroids deterministically across hue order
    samples.sort_by(|a, b| {
        a[2].atan2(a[1])
            .partial_cmp(&b[2].atan2(b[1]))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut centers: Vec<[f32; 3]> = (0..k)
        .map(|i| samples[(i * samples.len()) / k])
        .collect();
    let mut counts = vec![0usize; k];

    for _ in 0..8 {
        let mut sums = vec![[0.0f32; 3]; k];
        counts.fill(0);
        for s in &samples {
            let mut best = 0;
            let mut best_d = f32::MAX;
            for (ci, c) in centers.iter().enumerate() {
                let dl = s[0] - c[0];
                let da = s[1] - c[1];
                let db = s[2] - c[2];
                let d = dl * dl + da * da * 1.4 + db * db * 1.4;
                if d < best_d {
                    best_d = d;
                    best = ci;
                }
            }
            sums[best][0] += s[0];
            sums[best][1] += s[1];
            sums[best][2] += s[2];
            counts[best] += 1;
        }
        for ci in 0..k {
            if counts[ci] > 0 {
                let inv = 1.0 / counts[ci] as f32;
                centers[ci] = [sums[ci][0] * inv, sums[ci][1] * inv, sums[ci][2] * inv];
            }
        }
    }

    let mut ranked: Vec<(usize, [f32; 3])> = counts.into_iter().zip(centers).collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0));

    let mut out: Vec<[u8; 3]> = Vec::new();
    for (cnt, lab) in ranked {
        if cnt == 0 {
            continue;
        }
        let rgb = oklab_to_rgb(lab[0].clamp(0.45, 0.78), lab[1], lab[2]);
        let too_close = out.iter().any(|prev| {
            let dr = prev[0] as i32 - rgb[0] as i32;
            let dg = prev[1] as i32 - rgb[1] as i32;
            let db = prev[2] as i32 - rgb[2] as i32;
            dr * dr + dg * dg + db * db < 1200
        });
        if !too_close {
            out.push(rgb);
        }
    }
    if out.is_empty() {
        out.push([0xC8, 0xDA, 0x9B]);
    }
    out
}

fn srgb_to_lin(u: u8) -> f32 {
    let c = u as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn lin_to_srgb(x: f32) -> u8 {
    let c = x.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn rgb_to_oklab(r: u8, g: u8, b: u8) -> [f32; 3] {
    let rl = srgb_to_lin(r);
    let gl = srgb_to_lin(g);
    let bl = srgb_to_lin(b);
    let l = (0.4122214708 * rl + 0.5363325363 * gl + 0.0514459929 * bl).cbrt();
    let m = (0.2119034982 * rl + 0.6806995451 * gl + 0.1073969566 * bl).cbrt();
    let s = (0.0883024619 * rl + 0.2817188376 * gl + 0.6299787005 * bl).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

fn oklab_to_rgb(l: f32, a: f32, b: f32) -> [u8; 3] {
    let l_ = l + 0.3963377774 * a + 0.2158037573 * b;
    let m_ = l - 0.1055613458 * a - 0.0638541728 * b;
    let s_ = l - 0.0894841775 * a - 1.2914855480 * b;
    let l3 = l_ * l_ * l_;
    let m3 = m_ * m_ * m_;
    let s3 = s_ * s_ * s_;
    [
        lin_to_srgb(4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3),
        lin_to_srgb(-1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3),
        lin_to_srgb(-0.0041960863 * l3 - 0.7034186147 * m3 + 1.7076147010 * s3),
    ]
}
