use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::{GUID, HSTRING};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFSourceReader, MFCreateAttributes, MFCreateMediaType,
    MFCreateSourceReaderFromURL, MFMediaType_Video, MFShutdown, MFStartup, MFVideoFormat_RGB32,
    MFSTARTUP_NOSOCKET, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

pub const MAX_MP4_FILE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_VIDEO_W: usize = 1280;
const MAX_VIDEO_H: usize = 720;
const MAX_VIDEO_FPS: f32 = 24.0;

pub struct DecodedVideoFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

struct SharedControl {
    paused: bool,
    stop: bool,
}

/// Native Windows Media Foundation looping MP4 decoder (`IMFSourceReader`).
/// - Zero FFmpeg binary bloat and zero external codecs.
/// - Automatically pauses via `Condvar` when the app is minimized or hidden in tray (`0%` CPU/GPU).
/// - Loops seamlessly on EOF via `SetCurrentPosition(0)`.
/// - Caps output size to `1280x720` and frame rate to `24 fps`.
pub struct Mp4LoopDecoder {
    control: Arc<(Mutex<SharedControl>, Condvar)>,
    latest_frame: Arc<Mutex<Option<DecodedVideoFrame>>>,
    error: Arc<Mutex<Option<String>>>,
    alive: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Mp4LoopDecoder {
    pub fn spawn(path: &Path) -> Result<Self, String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("Не удалось открыть MP4: {e}"))?;
        if meta.len() > MAX_MP4_FILE_BYTES {
            return Err("MP4 файл превышает лимит 50 МБ".to_string());
        }
        let path_owned: PathBuf = path.to_path_buf();
        let control = Arc::new((
            Mutex::new(SharedControl {
                paused: false,
                stop: false,
            }),
            Condvar::new(),
        ));
        let latest_frame = Arc::new(Mutex::new(None));
        let error = Arc::new(Mutex::new(None));
        let alive = Arc::new(AtomicBool::new(true));

        let ctl_t = control.clone();
        let frame_t = latest_frame.clone();
        let err_t = error.clone();
        let alive_t = alive.clone();

        let join = std::thread::Builder::new()
            .name("champy-mp4-mf".to_string())
            .spawn(move || {
                if let Err(e) = run_mf_loop(&path_owned, &ctl_t, &frame_t) {
                    if let Ok(mut g) = err_t.lock() {
                        *g = Some(e);
                    }
                }
                alive_t.store(false, Ordering::Release);
            })
            .map_err(|e| format!("spawn mp4 thread: {e}"))?;

        Ok(Self {
            control,
            latest_frame,
            error,
            alive,
            join: Some(join),
        })
    }

    pub fn set_paused(&self, paused: bool) {
        let (lock, cv) = &*self.control;
        if let Ok(mut st) = lock.lock() {
            if st.paused != paused {
                st.paused = paused;
                cv.notify_all();
            }
        }
    }

    pub fn take_frame(&self) -> Option<DecodedVideoFrame> {
        self.latest_frame.lock().ok()?.take()
    }

    pub fn take_error(&self) -> Option<String> {
        self.error.lock().ok()?.take()
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }
}

impl Drop for Mp4LoopDecoder {
    fn drop(&mut self) {
        let (lock, cv) = &*self.control;
        if let Ok(mut st) = lock.lock() {
            st.stop = true;
            st.paused = false;
            cv.notify_all();
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn run_mf_loop(
    path: &Path,
    control: &Arc<(Mutex<SharedControl>, Condvar)>,
    latest_frame: &Arc<Mutex<Option<DecodedVideoFrame>>>,
) -> Result<(), String> {
    unsafe {
        let _hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
        if !mf_ok {
            CoUninitialize();
            return Err("Не удалось инициализировать Windows Media Foundation".to_string());
        }

        let res = decode_loop_inner(path, control, latest_frame);

        let _ = MFShutdown();
        CoUninitialize();
        res
    }
}

unsafe fn decode_loop_inner(
    path: &Path,
    control: &Arc<(Mutex<SharedControl>, Condvar)>,
    latest_frame: &Arc<Mutex<Option<DecodedVideoFrame>>>,
) -> Result<(), String> {
    let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

    let mut attrs: Option<IMFAttributes> = None;
    unsafe {
        MFCreateAttributes(&mut attrs, 2).map_err(|e| format!("MFCreateAttributes: {e}"))?;
    }
    let attrs = attrs.ok_or_else(|| "MFCreateAttributes returned null".to_string())?;
    unsafe {
        let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
        let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
    }

    let url = HSTRING::from(path.as_os_str());
    let reader: IMFSourceReader = unsafe {
        MFCreateSourceReaderFromURL(&url, &attrs)
            .map_err(|e| format!("Media Foundation не смог открыть MP4: {e}"))?
    };

    let out_type = unsafe { MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))? };
    unsafe {
        out_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|e| format!("SetGUID major: {e}"))?;
        out_type
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(|e| format!("SetGUID subtype: {e}"))?;
        reader
            .SetCurrentMediaType(stream_idx, None, &out_type)
            .map_err(|e| format!("Видеокодек MP4 не поддерживается Windows MF: {e}"))?;
    }

    let cur_type = unsafe {
        reader
            .GetCurrentMediaType(stream_idx)
            .map_err(|e| format!("GetCurrentMediaType: {e}"))?
    };
    let frame_size = unsafe {
        cur_type
            .GetUINT64(&MF_MT_FRAME_SIZE)
            .map_err(|e| format!("GetUINT64(frame_size): {e}"))?
    };
    let src_w = ((frame_size >> 32) as usize).max(1);
    let src_h = ((frame_size & 0xFFFF_FFFF) as usize).max(1);
    let raw_stride = unsafe { cur_type.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or((src_w * 4) as u32) };
    let stride_signed = raw_stride as i32;
    let abs_stride = stride_signed.unsigned_abs() as usize;
    let bottom_up = stride_signed < 0;

    let (dst_w, dst_h) = fit_dimensions(src_w, src_h, MAX_VIDEO_W, MAX_VIDEO_H);
    let min_frame_dt = Duration::from_secs_f32(1.0 / MAX_VIDEO_FPS);
    let mut last_emit = Instant::now() - min_frame_dt;

    loop {
        // Cooperative pause/stop without busy waiting.
        {
            let (lock, cv) = &**control;
            let mut st = lock.lock().map_err(|_| "control lock poisoned".to_string())?;
            while st.paused && !st.stop {
                st = cv.wait(st).map_err(|_| "condvar poisoned".to_string())?;
            }
            if st.stop {
                break;
            }
        }

        let mut flags: u32 = 0;
        let mut ts_100ns: i64 = 0;
        let mut sample_opt = None;
        let rr = unsafe {
            reader.ReadSample(
                stream_idx,
                0,
                None,
                Some(&mut flags),
                Some(&mut ts_100ns),
                Some(&mut sample_opt),
            )
        };
        if let Err(e) = rr {
            return Err(format!("ReadSample error: {e}"));
        }

        if (flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32)) != 0 {
            let zero = PROPVARIANT::from(0i64);
            let _ = unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &zero) };
            std::thread::sleep(Duration::from_millis(16));
            continue;
        }

        let Some(sample) = sample_opt else {
            continue;
        };

        let elapsed = last_emit.elapsed();
        if elapsed < min_frame_dt {
            std::thread::sleep(min_frame_dt - elapsed);
        }
        last_emit = Instant::now();

        let Ok(buf) = (unsafe { sample.ConvertToContiguousBuffer() }) else {
            continue;
        };
        let mut data_ptr: *mut u8 = std::ptr::null_mut();
        let mut max_len: u32 = 0;
        let mut cur_len: u32 = 0;
        if unsafe { buf.Lock(&mut data_ptr, Some(&mut max_len), Some(&mut cur_len)) }.is_err() {
            continue;
        }
        let slice_len = cur_len as usize;
        let row_bytes = if abs_stride >= src_w * 4 {
            abs_stride
        } else {
            src_w * 4
        };
        if slice_len >= row_bytes * src_h && !data_ptr.is_null() {
            let src_slice = unsafe { std::slice::from_raw_parts(data_ptr, slice_len) };
            let rgba = convert_bgra_resize(src_slice, src_w, src_h, row_bytes, bottom_up, dst_w, dst_h);
            if let Ok(mut g) = latest_frame.lock() {
                *g = Some(DecodedVideoFrame {
                    width: dst_w,
                    height: dst_h,
                    rgba,
                });
            }
        }
        let _ = unsafe { buf.Unlock() };
    }
    Ok(())
}

fn fit_dimensions(sw: usize, sh: usize, max_w: usize, max_h: usize) -> (usize, usize) {
    if sw <= max_w && sh <= max_h {
        return (sw, sh);
    }
    let scale = (max_w as f32 / sw as f32).min(max_h as f32 / sh as f32);
    (
        ((sw as f32 * scale).round() as usize).max(1),
        ((sh as f32 * scale).round() as usize).max(1),
    )
}

fn convert_bgra_resize(
    src: &[u8],
    sw: usize,
    sh: usize,
    stride: usize,
    bottom_up: bool,
    dw: usize,
    dh: usize,
) -> Vec<u8> {
    let mut out = vec![0u8; dw * dh * 4];
    for dy in 0..dh {
        let sy_raw = if dh == sh {
            dy
        } else {
            (dy * sh) / dh
        };
        let sy = if bottom_up { sh - 1 - sy_raw } else { sy_raw };
        let row_off = sy * stride;
        for dx in 0..dw {
            let sx = if dw == sw {
                dx
            } else {
                (dx * sw) / dw
            };
            let si = row_off + sx * 4;
            let di = (dy * dw + dx) * 4;
            out[di] = src[si + 2];     // R
            out[di + 1] = src[si + 1]; // G
            out[di + 2] = src[si];     // B
            out[di + 3] = 255;         // A opaque
        }
    }
    out
}
