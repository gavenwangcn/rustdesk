use std::time::Duration;

pub const YOLO_INPUT: i32 = 640;
pub const YOLO_SCREEN_WIDTH: i32 = 1024;
pub const YOLO_SCREEN_HEIGHT: i32 = 768;
pub const YOLO_CONF: f32 = 0.25;
pub const YOLO_IOU: f32 = 0.45;
pub const YOLO_CLASSES: usize = 8;
pub const YOLO_ANCHORS: usize = 8400;

#[derive(Clone, Copy, Debug)]
pub struct Letterbox {
    pub gain: f32,
    pub pad_x: f32,
    pub pad_y: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct DetectBox {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub score: f32,
}

pub(crate) const MIN_VC_RUNTIME_MAJOR: u32 = 14;
pub(crate) const MIN_VC_RUNTIME_MINOR: u32 = 40;

pub(crate) fn vc_runtime_is_sufficient(major: u32, minor: u32) -> bool {
    major > MIN_VC_RUNTIME_MAJOR || (major == MIN_VC_RUNTIME_MAJOR && minor >= MIN_VC_RUNTIME_MINOR)
}

pub fn scale_error(err: i32, gain: f32) -> i32 {
    if err == 0 {
        return 0;
    }
    let step = (err as f32 * gain).round() as i32;
    if step == 0 {
        if err > 0 {
            1
        } else {
            -1
        }
    } else {
        step
    }
}

/// Driver relative units are not 1:1 with screen pixels. Divide the next
/// request by the last observed pixel/unit ratio so the cursor does not
/// overshoot and reverse.
pub fn compensate_relative(step: i32, scale: f32) -> i32 {
    if step == 0 {
        return 0;
    }
    let scale = if scale.is_finite() {
        scale.clamp(0.5, 3.0)
    } else {
        1.0
    };
    let out = (step as f32 / scale).round() as i32;
    if out == 0 {
        if step > 0 {
            1
        } else {
            -1
        }
    } else {
        out
    }
}

pub fn update_move_scale(scale: f32, requested: i32, observed: i32, at_edge: bool) -> f32 {
    let scale = if scale.is_finite() {
        scale.clamp(0.5, 3.0)
    } else {
        1.0
    };
    if at_edge || requested.abs() < 8 || observed == 0 {
        return scale;
    }
    if requested.signum() != observed.signum() {
        return scale;
    }
    let sample = observed as f32 / requested as f32;
    if !(0.4..=3.5).contains(&sample) {
        return scale;
    }
    sample.clamp(0.5, 3.0)
}

pub fn nudge_step_range(lost_count: i32) -> (i32, i32) {
    if lost_count <= 6 {
        (3, 6)
    } else {
        (5, 10)
    }
}

pub fn letterbox_params(width: i32, height: i32) -> Letterbox {
    let width = width.max(1) as f32;
    let height = height.max(1) as f32;
    let gain = (YOLO_INPUT as f32 / width).min(YOLO_INPUT as f32 / height);
    let new_w = (width * gain).round();
    let new_h = (height * gain).round();
    Letterbox {
        gain,
        pad_x: ((YOLO_INPUT as f32 - new_w) / 2.0).round(),
        pad_y: ((YOLO_INPUT as f32 - new_h) / 2.0).round(),
    }
}

pub fn map_box_to_image(cx: f32, cy: f32, w: f32, h: f32, lb: Letterbox) -> DetectBox {
    let gain = if lb.gain == 0.0 { 1.0 } else { lb.gain };
    DetectBox {
        x1: (cx - w / 2.0 - lb.pad_x) / gain,
        y1: (cy - h / 2.0 - lb.pad_y) / gain,
        x2: (cx + w / 2.0 - lb.pad_x) / gain,
        y2: (cy + h / 2.0 - lb.pad_y) / gain,
        score: 0.0,
    }
}

fn iou(a: DetectBox, b: DetectBox) -> f32 {
    let x1 = a.x1.max(b.x1);
    let y1 = a.y1.max(b.y1);
    let x2 = a.x2.min(b.x2);
    let y2 = a.y2.min(b.y2);
    let inter = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
    let area_a = (a.x2 - a.x1).max(0.0) * (a.y2 - a.y1).max(0.0);
    let area_b = (b.x2 - b.x1).max(0.0) * (b.y2 - b.y1).max(0.0);
    let union = area_a + area_b - inter;
    if union <= 0.0 {
        0.0
    } else {
        inter / union
    }
}

pub fn nms(mut boxes: Vec<DetectBox>, iou_thr: f32) -> Vec<DetectBox> {
    boxes.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    let mut kept = Vec::new();
    for cand in boxes {
        if kept.iter().all(|k| iou(*k, cand) < iou_thr) {
            kept.push(cand);
        }
    }
    kept
}

pub fn decode_yolo_output(output: &[f32], lb: Letterbox, conf: f32) -> Option<(i32, i32, f32)> {
    if output.len() < (4 + YOLO_CLASSES) * YOLO_ANCHORS {
        return None;
    }
    let mut boxes = Vec::new();
    for i in 0..YOLO_ANCHORS {
        let mut best = 0.0f32;
        for c in 0..YOLO_CLASSES {
            let score = output[(4 + c) * YOLO_ANCHORS + i];
            if score > best {
                best = score;
            }
        }
        if best < conf {
            continue;
        }
        let cx = output[i];
        let cy = output[YOLO_ANCHORS + i];
        let w = output[2 * YOLO_ANCHORS + i];
        let h = output[3 * YOLO_ANCHORS + i];
        let mut b = map_box_to_image(cx, cy, w, h, lb);
        b.score = best;
        boxes.push(b);
    }
    let kept = nms(boxes, YOLO_IOU);
    kept.first().map(|b| (b.x1.round() as i32, b.y1.round() as i32, b.score))
}

pub fn preload() {
    #[cfg(windows)]
    windows_impl::preload();
}

pub fn wait_ready(timeout: Duration) {
    #[cfg(windows)]
    windows_impl::wait_ready(timeout);
    #[cfg(not(windows))]
    let _ = timeout;
}

pub fn single_yolo_mode(mode: i32) -> bool {
    mode == 3
}

pub fn yolo_fix_logging(mode: i32) -> bool {
    mode == 2 || mode == 3
}

pub fn yolo_enabled_for_screen_wall_popup(mode: i32, popup: bool) -> bool {
    popup && yolo_fix_logging(mode)
}

pub fn single_yolo_for_screen_wall_popup(mode: i32, popup: bool) -> bool {
    popup && single_yolo_mode(mode)
}

pub fn skip_native_mouse_for_single_yolo(
    mode: i32,
    popup: bool,
    event_type: i32,
    buttons: i32,
) -> bool {
    if !single_yolo_for_screen_wall_popup(mode, popup) {
        return false;
    }
    if event_type == crate::input::MOUSE_TYPE_MOVE {
        return true;
    }
    (event_type == crate::input::MOUSE_TYPE_DOWN || event_type == crate::input::MOUSE_TYPE_UP)
        && (buttons == crate::input::MOUSE_BUTTON_LEFT
            || buttons == crate::input::MOUSE_BUTTON_RIGHT)
}

pub fn yolo_crop_rect(
    width: i32,
    height: i32,
    focus_x: i32,
    focus_y: i32,
    crop: i32,
) -> (i32, i32, i32, i32) {
    let crop_w = crop.min(width).max(1);
    let crop_h = crop.min(height).max(1);
    let mut x = focus_x - crop_w / 2;
    let mut y = focus_y - crop_h / 2;
    if x < 0 {
        x = 0;
    }
    if y < 0 {
        y = 0;
    }
    if x + crop_w > width {
        x = width - crop_w;
    }
    if y + crop_h > height {
        y = height - crop_h;
    }
    (x.max(0), y.max(0), crop_w, crop_h)
}

pub fn yolo_fix_log_stamp(now: chrono::DateTime<chrono::Local>) -> String {
    now.format("%Y-%m-%d-%H").to_string()
}

pub fn yolo_fix_log_filename(stamp: &str) -> String {
    format!("yolo-{stamp}.log")
}

pub fn append_yolo_fix_log_to(
    dir: &std::path::Path,
    now: chrono::DateTime<chrono::Local>,
    line: &str,
) -> std::io::Result<std::path::PathBuf> {
    use std::io::Write;
    let path = dir.join(yolo_fix_log_filename(&yolo_fix_log_stamp(now)));
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    writeln!(
        file,
        "{} {}",
        now.format("%Y-%m-%d %H:%M:%S%.3f"),
        line
    )?;
    file.flush()?;
    Ok(path)
}

pub fn yolo_center_test_point(
    origin_x: i32,
    origin_y: i32,
    width: i32,
    height: i32,
    rx: f32,
    ry: f32,
) -> (i32, i32) {
    let width = width.max(1);
    let height = height.max(1);
    let margin_x = (width / 5).max(80).min((width / 2).saturating_sub(1).max(1));
    let margin_y = (height / 5).max(80).min((height / 2).saturating_sub(1).max(1));
    let span_x = (width / 6).max(40).min((width / 2 - margin_x).max(1));
    let span_y = (height / 6).max(40).min((height / 2 - margin_y).max(1));
    let cx = origin_x + width / 2;
    let cy = origin_y + height / 2;
    let rx = rx.clamp(0.0, 1.0);
    let ry = ry.clamp(0.0, 1.0);
    let x = cx + ((rx * 2.0 - 1.0) * span_x as f32).round() as i32;
    let y = cy + ((ry * 2.0 - 1.0) * span_y as f32).round() as i32;
    let min_x = origin_x + margin_x;
    let max_x = origin_x + width - margin_x;
    let min_y = origin_y + margin_y;
    let max_y = origin_y + height - margin_y;
    (x.clamp(min_x, max_x.max(min_x)), y.clamp(min_y, max_y.max(min_y)))
}

pub fn yolo_test_should_click(button: i32) -> bool {
    button == 1 || button == 2
}

pub fn yolo_should_open_dxkm(is_server: bool, installed: bool) -> bool {
    is_server || !installed
}

pub fn start_move_test() {
    #[cfg(windows)]
    windows_impl::start_move_test();
}

pub fn move_test_log() -> String {
    #[cfg(windows)]
    {
        windows_impl::move_test_log()
    }
    #[cfg(not(windows))]
    {
        "yolo cursor move test is only available on Windows".to_string()
    }
}

pub fn move_test_busy() -> bool {
    #[cfg(windows)]
    {
        windows_impl::move_test_busy()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn yolo_fix_log_desktop_dir(home: &std::path::Path) -> std::path::PathBuf {
    let desktop = home.join("Desktop");
    if desktop.is_dir() {
        return desktop;
    }
    let onedrive = home.join("OneDrive").join("Desktop");
    if onedrive.is_dir() {
        return onedrive;
    }
    let localized = home.join("桌面");
    if localized.is_dir() {
        return localized;
    }
    desktop
}

pub fn log_fix_event(mode: i32, line: &str) {
    if !yolo_fix_logging(mode) {
        return;
    }
    #[cfg(windows)]
    windows_impl::write_fix_log(line);
    #[cfg(not(windows))]
    let _ = line;
}

pub fn request_fix(x: i32, y: i32, button: i32, mode: i32) {
    #[cfg(windows)]
    windows_impl::request_fix(x, y, button, mode);
    #[cfg(not(windows))]
    {
        let _ = (x, y, button, mode);
        hbb_common::log::warn!("yolo cursor fix is only available on Windows");
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use crate::server::dxkm;
    use hbb_common::log;
    use std::{
        ffi::{c_char, c_void, CStr, OsStr},
        os::windows::ffi::OsStrExt,
        path::PathBuf,
        ptr,
        sync::{
            atomic::{AtomicBool, Ordering},
            Condvar, Mutex, Once,
        },
        time::{Duration, Instant},
    };
    use windows::Win32::Storage::FileSystem::VS_FIXEDFILEINFO;
    use winapi::{
        shared::{
            minwindef::{DWORD, HMODULE},
            windef::HDC,
        },
        um::{
            libloaderapi::{GetModuleFileNameW, GetModuleHandleW, GetProcAddress, LoadLibraryW},
            wingdi::{
                BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC,
                DeleteObject, GetDIBits, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
                CAPTUREBLT, DIB_RGB_COLORS, HGDI_ERROR, RGBQUAD, SRCCOPY,
            },
            winuser::{
                DrawIconEx, GetCursorInfo, GetCursorPos, GetDC, GetIconInfo, GetSystemMetrics,
                MessageBoxW, ReleaseDC, CURSORINFO, CURSOR_SHOWING, ICONINFO,
                MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, SM_CXVIRTUALSCREEN,
                SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
            },
            winver::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
        },
    };

    const ORT_API_VERSION: u32 = 29;
    const ORT_LOGGING_LEVEL_WARNING: i32 = 2;
    const ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT: i32 = 1;
    const ORT_ARENA_ALLOCATOR: i32 = 1;
    const ORT_MEM_TYPE_DEFAULT: i32 = 0;

    const IDX_GET_ERROR_MESSAGE: usize = 2;
    const IDX_CREATE_ENV: usize = 3;
    const IDX_CREATE_SESSION: usize = 7;
    const IDX_RUN: usize = 9;
    const IDX_CREATE_SESSION_OPTIONS: usize = 10;
    const IDX_SESSION_GET_INPUT_NAME: usize = 36;
    const IDX_SESSION_GET_OUTPUT_NAME: usize = 37;
    const IDX_CREATE_TENSOR_WITH_DATA: usize = 49;
    const IDX_GET_TENSOR_MUTABLE_DATA: usize = 51;
    const IDX_GET_DIMENSIONS_COUNT: usize = 61;
    const IDX_GET_DIMENSIONS: usize = 62;
    const IDX_GET_TENSOR_TYPE_AND_SHAPE: usize = 65;
    const IDX_CREATE_CPU_MEMORY_INFO: usize = 69;
    const IDX_ALLOCATOR_FREE: usize = 76;
    const IDX_GET_ALLOCATOR_WITH_DEFAULT_OPTIONS: usize = 78;
    const IDX_RELEASE_ENV: usize = 92;
    const IDX_RELEASE_STATUS: usize = 93;
    const IDX_RELEASE_MEMORY_INFO: usize = 94;
    const IDX_RELEASE_SESSION: usize = 95;
    const IDX_RELEASE_VALUE: usize = 96;
    const IDX_RELEASE_TENSOR_TYPE_AND_SHAPE_INFO: usize = 99;
    const IDX_RELEASE_SESSION_OPTIONS: usize = 100;

    type OrtStatus = c_void;
    type OrtEnv = c_void;
    type OrtSession = c_void;
    type OrtSessionOptions = c_void;
    type OrtValue = c_void;
    type OrtMemoryInfo = c_void;
    type OrtAllocator = c_void;
    type OrtTensorTypeAndShapeInfo = c_void;
    type OrtRunOptions = c_void;

    #[repr(C)]
    struct OrtApiBase {
        get_api: unsafe extern "system" fn(u32) -> *const c_void,
        get_version_string: unsafe extern "system" fn() -> *const c_char,
    }

    struct Engine {
        api: *const c_void,
        env: *mut OrtEnv,
        session: *mut OrtSession,
        memory: *mut OrtMemoryInfo,
        input_name: Vec<u8>,
        output_name: Vec<u8>,
    }

    unsafe impl Send for Engine {}

    static START: Once = Once::new();
    static READY: Mutex<bool> = Mutex::new(false);
    static READY_CV: Condvar = Condvar::new();
    static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
    static BUSY: AtomicBool = AtomicBool::new(false);
    static PENDING_FIX: Mutex<Option<(i32, i32, i32, i32)>> = Mutex::new(None);
    static LOAD_FAILED: AtomicBool = AtomicBool::new(false);
    static FIX_LOG_LOCK: Mutex<()> = Mutex::new(());
    static TEST_BUSY: AtomicBool = AtomicBool::new(false);
    static TEST_CAPTURE: AtomicBool = AtomicBool::new(false);
    static TEST_LOG: Mutex<String> = Mutex::new(String::new());

    pub fn write_fix_log(line: &str) {
        let now = chrono::Local::now();
        if TEST_CAPTURE.load(Ordering::SeqCst) {
            if let Ok(mut buf) = TEST_LOG.lock() {
                if !buf.is_empty() {
                    buf.push('\n');
                }
                buf.push_str(&format!("{} {}", now.format("%Y-%m-%d %H:%M:%S%.3f"), line));
            }
        }
        let dir = match desktop_log_dir() {
            Some(dir) => dir,
            None => {
                log::error!("yolo: cannot resolve desktop dir for fix log");
                return;
            }
        };
        let _guard = FIX_LOG_LOCK.lock();
        if let Err(err) = append_yolo_fix_log_to(&dir, now, line) {
            log::error!("yolo: write fix log failed: {}", err);
        }
    }

    fn desktop_log_dir() -> Option<PathBuf> {
        if let Some(home) = crate::platform::get_active_user_home() {
            let dir = yolo_fix_log_desktop_dir(&home);
            if dir.is_dir() || std::fs::create_dir_all(&dir).is_ok() {
                return Some(dir);
            }
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let dir = yolo_fix_log_desktop_dir(std::path::Path::new(&profile));
            if dir.is_dir() || std::fs::create_dir_all(&dir).is_ok() {
                return Some(dir);
            }
        }
        let public = PathBuf::from(r"C:\Users\Public\Desktop");
        if public.is_dir() {
            Some(public)
        } else {
            None
        }
    }

    fn exe_dir() -> Option<PathBuf> {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    }

    fn wide(path: &std::path::Path) -> Vec<u16> {
        OsStr::new(path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    unsafe fn api_fn<T: Copy>(api: *const c_void, index: usize) -> T {
        let slot = (api as *const *const c_void).add(index);
        std::mem::transmute_copy(&*slot)
    }

    unsafe fn check(api: *const c_void, status: *mut OrtStatus) -> Result<(), String> {
        if status.is_null() {
            return Ok(());
        }
        let get_error: unsafe extern "system" fn(*const OrtStatus) -> *const c_char =
            api_fn(api, IDX_GET_ERROR_MESSAGE);
        let release: unsafe extern "system" fn(*mut OrtStatus) = api_fn(api, IDX_RELEASE_STATUS);
        let msg = get_error(status);
        let text = if msg.is_null() {
            "onnxruntime error".to_string()
        } else {
            CStr::from_ptr(msg).to_string_lossy().into_owned()
        };
        release(status);
        Err(text)
    }

    fn find_runtime_file(name: &str) -> Option<PathBuf> {
        let mut candidates = Vec::new();
        if let Some(dir) = exe_dir() {
            candidates.push(dir.join(name));
            candidates.push(dir.join("yolo").join(name));
        }
        candidates.push(PathBuf::from("res").join("yolo").join(name));
        candidates.push(PathBuf::from(r"c:\work\rustdesk\res\yolo").join(name));
        candidates.into_iter().find(|p| p.is_file())
    }

    fn wide_name(name: &str) -> Vec<u16> {
        OsStr::new(name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn file_version(path: &std::path::Path) -> Option<(u32, u32)> {
        let wide = wide(path);
        unsafe {
            let size = GetFileVersionInfoSizeW(wide.as_ptr(), ptr::null_mut());
            if size == 0 {
                return None;
            }
            let mut data = vec![0u8; size as usize];
            if GetFileVersionInfoW(wide.as_ptr(), 0, size, data.as_mut_ptr() as *mut _) == 0 {
                return None;
            }
            let mut value = ptr::null_mut();
            let mut len: DWORD = 0;
            let root = wide_name("\\");
            if VerQueryValueW(
                data.as_ptr() as *const _,
                root.as_ptr(),
                &mut value,
                &mut len,
            ) == 0
                || value.is_null()
                || (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
            {
                return None;
            }
            let info = &*(value as *const VS_FIXEDFILEINFO);
            Some((info.dwFileVersionMS >> 16, info.dwFileVersionMS & 0xffff))
        }
    }

    fn loaded_module_path(name: &str) -> Option<PathBuf> {
        let wide = wide_name(name);
        unsafe {
            let module = GetModuleHandleW(wide.as_ptr());
            if module.is_null() {
                return None;
            }
            let mut buf = vec![0u16; 512];
            let n = GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as DWORD);
            if n == 0 {
                return None;
            }
            Some(PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])))
        }
    }

    fn crt_dll_path(name: &str) -> Option<PathBuf> {
        if let Some(path) = loaded_module_path(name) {
            return Some(path);
        }
        if let Some(dir) = exe_dir() {
            let local = dir.join(name);
            if local.is_file() {
                return Some(local);
            }
        }
        let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let system = PathBuf::from(system_root).join("System32").join(name);
        if system.is_file() {
            Some(system)
        } else {
            None
        }
    }

    fn vc_redist_install_command() -> String {
        let (url, file) = if cfg!(target_arch = "aarch64") {
            (
                "https://aka.ms/vc14/vc_redist.arm64.exe",
                "vc_redist.arm64.exe",
            )
        } else {
            ("https://aka.ms/vc14/vc_redist.x64.exe", "vc_redist.x64.exe")
        };
        format!(
            "powershell -NoProfile -ExecutionPolicy Bypass -Command \"$out = Join-Path $env:TEMP '{file}'; Invoke-WebRequest -Uri '{url}' -OutFile $out; Start-Process -FilePath $out -ArgumentList '/install','/passive','/norestart' -Wait\""
        )
    }

    fn notify_yolo_vc_runtime_unavailable(detail: &str) {
        static SHOWN: Once = Once::new();
        SHOWN.call_once(|| {
            if crate::is_server() {
                return;
            }
            let title = crate::lang::translate("YOLO is unavailable".to_owned());
            let text = format!(
                "{}\n\n{}\n\n{}\n\n{}",
                crate::lang::translate("yolo-vc-runtime-tip".to_owned()),
                vc_redist_install_command(),
                crate::lang::translate("yolo-vc-runtime-restart-tip".to_owned()),
                detail
            );
            let text_w: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                MessageBoxW(
                    ptr::null_mut(),
                    text_w.as_ptr(),
                    title_w.as_ptr(),
                    MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST,
                );
            }
        });
    }

    fn ensure_onnx_vc_runtime() -> Result<(), String> {
        let path = crt_dll_path("msvcp140.dll").ok_or_else(|| {
            "msvcp140.dll not found; install Microsoft Visual C++ 2015-2022 Redistributable"
                .to_string()
        })?;
        let (major, minor) = file_version(&path).ok_or_else(|| {
            format!(
                "cannot read version of {}; install Microsoft Visual C++ 2015-2022 Redistributable",
                path.display()
            )
        })?;
        if !vc_runtime_is_sufficient(major, minor) {
            return Err(format!(
                "Visual C++ runtime {}.{} at {} is too old for onnxruntime; install Microsoft Visual C++ 2015-2022 Redistributable",
                major,
                minor,
                path.display()
            ));
        }
        Ok(())
    }

    fn load_engine() -> Result<Engine, String> {
        if let Err(err) = ensure_onnx_vc_runtime() {
            notify_yolo_vc_runtime_unavailable(&err);
            return Err(err);
        }
        let dll = find_runtime_file("onnxruntime.dll")
            .ok_or_else(|| "onnxruntime.dll not found beside the program".to_string())?;
        let model = find_runtime_file("yolo11s_best.onnx")
            .ok_or_else(|| "yolo11s_best.onnx not found beside the program".to_string())?;
        let dll_w = wide(&dll);
        let module: HMODULE = unsafe { LoadLibraryW(dll_w.as_ptr()) };
        if module.is_null() {
            return Err(format!("LoadLibrary failed: {}", dll.display()));
        }
        let get_api_base: unsafe extern "system" fn() -> *const OrtApiBase = unsafe {
            let proc = GetProcAddress(module, b"OrtGetApiBase\0".as_ptr() as *const i8);
            if proc.is_null() {
                return Err("OrtGetApiBase missing in onnxruntime.dll".to_string());
            }
            std::mem::transmute(proc)
        };
        let base = unsafe { get_api_base() };
        if base.is_null() {
            return Err("OrtGetApiBase returned null".to_string());
        }
        let version = unsafe {
            let p = ((*base).get_version_string)();
            if p.is_null() {
                "unknown".to_string()
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        };
        let api = unsafe { ((*base).get_api)(ORT_API_VERSION) };
        if api.is_null() {
            return Err(format!(
                "onnxruntime {} does not support API {}",
                version, ORT_API_VERSION
            ));
        }
        log::info!("yolo: onnxruntime {} loaded from {}", version, dll.display());

        unsafe {
            let create_env: unsafe extern "system" fn(
                i32,
                *const c_char,
                *mut *mut OrtEnv,
            ) -> *mut OrtStatus = api_fn(api, IDX_CREATE_ENV);
            let mut env = ptr::null_mut();
            check(
                api,
                create_env(
                    ORT_LOGGING_LEVEL_WARNING,
                    b"rustdesk-yolo\0".as_ptr() as *const c_char,
                    &mut env,
                ),
            )?;

            let create_opts: unsafe extern "system" fn(*mut *mut OrtSessionOptions) -> *mut OrtStatus =
                api_fn(api, IDX_CREATE_SESSION_OPTIONS);
            let mut opts = ptr::null_mut();
            check(api, create_opts(&mut opts))?;

            let create_session: unsafe extern "system" fn(
                *const OrtEnv,
                *const u16,
                *const OrtSessionOptions,
                *mut *mut OrtSession,
            ) -> *mut OrtStatus = api_fn(api, IDX_CREATE_SESSION);
            let mut session = ptr::null_mut();
            let model_w = wide(&model);
            let status = create_session(env, model_w.as_ptr(), opts, &mut session);
            let release_opts: unsafe extern "system" fn(*mut OrtSessionOptions) =
                api_fn(api, IDX_RELEASE_SESSION_OPTIONS);
            release_opts(opts);
            check(api, status)?;

            let create_mem: unsafe extern "system" fn(
                i32,
                i32,
                *mut *mut OrtMemoryInfo,
            ) -> *mut OrtStatus = api_fn(api, IDX_CREATE_CPU_MEMORY_INFO);
            let mut memory = ptr::null_mut();
            check(
                api,
                create_mem(ORT_ARENA_ALLOCATOR, ORT_MEM_TYPE_DEFAULT, &mut memory),
            )?;

            let get_alloc: unsafe extern "system" fn(*mut *mut OrtAllocator) -> *mut OrtStatus =
                api_fn(api, IDX_GET_ALLOCATOR_WITH_DEFAULT_OPTIONS);
            let mut allocator = ptr::null_mut();
            check(api, get_alloc(&mut allocator))?;

            let get_in_name: unsafe extern "system" fn(
                *const OrtSession,
                usize,
                *mut OrtAllocator,
                *mut *mut c_char,
            ) -> *mut OrtStatus = api_fn(api, IDX_SESSION_GET_INPUT_NAME);
            let get_out_name: unsafe extern "system" fn(
                *const OrtSession,
                usize,
                *mut OrtAllocator,
                *mut *mut c_char,
            ) -> *mut OrtStatus = api_fn(api, IDX_SESSION_GET_OUTPUT_NAME);
            let mut in_ptr = ptr::null_mut();
            let mut out_ptr = ptr::null_mut();
            check(api, get_in_name(session, 0, allocator, &mut in_ptr))?;
            check(api, get_out_name(session, 0, allocator, &mut out_ptr))?;
            let mut input_name = CStr::from_ptr(in_ptr).to_bytes_with_nul().to_vec();
            let mut output_name = CStr::from_ptr(out_ptr).to_bytes_with_nul().to_vec();
            if input_name.is_empty() {
                input_name = b"images\0".to_vec();
            }
            if output_name.is_empty() {
                output_name = b"output0\0".to_vec();
            }
            let alloc_free: unsafe extern "system" fn(*mut OrtAllocator, *mut c_void) -> *mut OrtStatus =
                api_fn(api, IDX_ALLOCATOR_FREE);
            let _ = alloc_free(allocator, in_ptr as *mut c_void);
            let _ = alloc_free(allocator, out_ptr as *mut c_void);

            log::info!(
                "yolo: model loaded {} input={} output={}",
                model.display(),
                String::from_utf8_lossy(&input_name[..input_name.len().saturating_sub(1)]),
                String::from_utf8_lossy(&output_name[..output_name.len().saturating_sub(1)])
            );
            Ok(Engine {
                api,
                env,
                session,
                memory,
                input_name,
                output_name,
            })
        }
    }

    fn mark_ready() {
        if let Ok(mut ready) = READY.lock() {
            *ready = true;
            READY_CV.notify_all();
        }
    }

    fn ensure_game_resolution(mode: Option<i32>) {
        if !crate::is_server() {
            return;
        }
        let displays = match scrap::Display::all() {
            Ok(displays) => displays,
            Err(err) => {
                log::warn!(
                    "yolo: cannot list displays for {YOLO_SCREEN_WIDTH}x{YOLO_SCREEN_HEIGHT}: {}",
                    err
                );
                if let Some(mode) = mode {
                    log_fix_event(
                        mode,
                        &format!(
                            "cannot list displays for {YOLO_SCREEN_WIDTH}x{YOLO_SCREEN_HEIGHT}: {err}"
                        ),
                    );
                }
                return;
            }
        };
        let Some(display) = displays
            .iter()
            .find(|display| display.is_primary())
            .or_else(|| displays.first())
        else {
            log::warn!("yolo: no display for {YOLO_SCREEN_WIDTH}x{YOLO_SCREEN_HEIGHT}");
            if let Some(mode) = mode {
                log_fix_event(
                    mode,
                    &format!("no display for {YOLO_SCREEN_WIDTH}x{YOLO_SCREEN_HEIGHT}"),
                );
            }
            return;
        };
        let name = display.name();
        let current = crate::platform::current_resolution(&name).ok();
        let before = current
            .as_ref()
            .map(|r| format!("{}x{}", r.width, r.height))
            .unwrap_or_else(|| format!("{}x{}", display.width(), display.height()));
        let virtual_w = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
        let virtual_h = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
        let read_line = format!(
            "read resolution display={name} current={before} capture={}x{} virtual={virtual_w}x{virtual_h} target={YOLO_SCREEN_WIDTH}x{YOLO_SCREEN_HEIGHT}",
            display.width(),
            display.height()
        );
        log::info!("yolo: {read_line}");
        if let Some(mode) = mode {
            log_fix_event(mode, &read_line);
        }
        if current.as_ref().is_some_and(|r| {
            r.width == YOLO_SCREEN_WIDTH && r.height == YOLO_SCREEN_HEIGHT
        }) {
            if let Some(mode) = mode {
                log_fix_event(
                    mode,
                    &format!("display {name} already {YOLO_SCREEN_WIDTH}x{YOLO_SCREEN_HEIGHT}"),
                );
            }
            return;
        }
        match crate::platform::change_resolution(
            &name,
            YOLO_SCREEN_WIDTH as usize,
            YOLO_SCREEN_HEIGHT as usize,
        ) {
            Ok(()) => {
                std::thread::sleep(Duration::from_millis(400));
                let after = crate::platform::current_resolution(&name)
                    .map(|r| format!("{}x{}", r.width, r.height))
                    .unwrap_or_else(|_| "unknown".to_string());
                let virtual_w = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
                let virtual_h = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
                log::info!(
                    "yolo: display {} resolution {} -> {}",
                    name,
                    before,
                    after
                );
                if let Some(mode) = mode {
                    log_fix_event(
                        mode,
                        &format!(
                            "display {name} resolution {before} -> {after} virtual={virtual_w}x{virtual_h}"
                        ),
                    );
                }
            }
            Err(err) => {
                log::error!(
                    "yolo: failed to set display {} to {}x{}: {}",
                    name,
                    YOLO_SCREEN_WIDTH,
                    YOLO_SCREEN_HEIGHT,
                    err
                );
                if let Some(mode) = mode {
                    log_fix_event(
                        mode,
                        &format!(
                            "failed to set display {name} to {YOLO_SCREEN_WIDTH}x{YOLO_SCREEN_HEIGHT}: {err}"
                        ),
                    );
                }
            }
        }
    }

    pub fn preload() {
        START.call_once(|| {
            if yolo_should_open_dxkm(crate::is_server(), crate::platform::is_installed()) {
                if let Err(err) = dxkm::ensure_ready() {
                    log::warn!("yolo: dxkm driver not ready at startup: {}", err);
                }
            }
            ensure_game_resolution(None);
            log::info!("yolo: start loading model");
            if let Err(err) = std::thread::Builder::new()
                .name("yolo-load".into())
                .spawn(|| match load_engine() {
                    Ok(engine) => {
                        if let Ok(mut slot) = ENGINE.lock() {
                            *slot = Some(engine);
                        }
                        log::info!("yolo: model ready");
                        mark_ready();
                    }
                    Err(err) => {
                        LOAD_FAILED.store(true, Ordering::SeqCst);
                        log::error!("yolo: model load failed: {}", err);
                        mark_ready();
                    }
                })
            {
                LOAD_FAILED.store(true, Ordering::SeqCst);
                log::error!("yolo: could not spawn loader: {}", err);
                mark_ready();
            }
        });
    }

    pub fn wait_ready(timeout: Duration) {
        preload();
        let deadline = Instant::now() + timeout;
        let mut ready = match READY.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        while !*ready {
            let now = Instant::now();
            if now >= deadline {
                log::error!("yolo: model load timed out");
                return;
            }
            let wait = deadline.saturating_duration_since(now);
            ready = match READY_CV.wait_timeout(ready, wait) {
                Ok((g, _)) => g,
                Err(_) => return,
            };
        }
        if LOAD_FAILED.load(Ordering::SeqCst) {
            log::error!("yolo: model is not available after startup load");
        } else {
            log::info!("yolo: startup load finished");
        }
    }

    #[derive(Clone)]
    struct Capture {
        bgra: Vec<u8>,
        width: i32,
        height: i32,
        origin_x: i32,
        origin_y: i32,
    }

    struct LocalCapturer {
        capturer: Option<scrap::Capturer>,
        origin_x: i32,
        origin_y: i32,
        width: i32,
        height: i32,
        last: Option<Capture>,
        method: &'static str,
    }

    fn copy_pixel_buffer(buf: &scrap::PixelBuffer) -> Result<(Vec<u8>, i32, i32), String> {
        use scrap::TraitPixelBuffer;
        let width = buf.width();
        let height = buf.height();
        if width == 0 || height == 0 {
            return Err("empty dxgi frame".to_string());
        }
        let stride = buf.stride().first().copied().unwrap_or(width * 4);
        let data = buf.data();
        let row = width * 4;
        let mut bgra = vec![0u8; row * height];
        for y in 0..height {
            let src = y * stride;
            let dst = y * row;
            if src + row > data.len() {
                return Err("dxgi frame stride overflow".to_string());
            }
            bgra[dst..dst + row].copy_from_slice(&data[src..src + row]);
        }
        Ok((bgra, width as i32, height as i32))
    }

    fn paint_cursor(cap: &mut Capture) {
        unsafe {
            let mut ci: CURSORINFO = std::mem::zeroed();
            ci.cbSize = std::mem::size_of::<CURSORINFO>() as _;
            if GetCursorInfo(&mut ci) == 0 || (ci.flags & CURSOR_SHOWING) == 0 {
                return;
            }
            let mut ii: ICONINFO = std::mem::zeroed();
            if GetIconInfo(ci.hCursor, &mut ii) == 0 {
                return;
            }
            let x = ci.ptScreenPos.x - ii.xHotspot as i32 - cap.origin_x;
            let y = ci.ptScreenPos.y - ii.yHotspot as i32 - cap.origin_y;
            let screen = GetDC(ptr::null_mut());
            if screen.is_null() {
                if !ii.hbmMask.is_null() {
                    DeleteObject(ii.hbmMask as _);
                }
                if !ii.hbmColor.is_null() {
                    DeleteObject(ii.hbmColor as _);
                }
                return;
            }
            let dc = CreateCompatibleDC(screen);
            let mut bits: *mut winapi::ctypes::c_void = ptr::null_mut();
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as _,
                    biWidth: cap.width,
                    biHeight: -cap.height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [RGBQUAD {
                    rgbBlue: 0,
                    rgbGreen: 0,
                    rgbRed: 0,
                    rgbReserved: 0,
                }],
            };
            let dib = if dc.is_null() {
                ptr::null_mut()
            } else {
                CreateDIBSection(
                    dc,
                    &bmi,
                    DIB_RGB_COLORS,
                    &mut bits,
                    ptr::null_mut(),
                    0,
                )
            };
            if !dib.is_null() && !bits.is_null() {
                ptr::copy_nonoverlapping(cap.bgra.as_ptr(), bits as *mut u8, cap.bgra.len());
                let old = SelectObject(dc, dib as _);
                DrawIconEx(
                    dc,
                    x,
                    y,
                    ci.hCursor,
                    0,
                    0,
                    0,
                    ptr::null_mut(),
                    0x0003,
                );
                ptr::copy_nonoverlapping(bits as *const u8, cap.bgra.as_mut_ptr(), cap.bgra.len());
                if !old.is_null() && old != HGDI_ERROR {
                    SelectObject(dc, old);
                }
            }
            if !dib.is_null() {
                DeleteObject(dib as _);
            }
            if !dc.is_null() {
                DeleteDC(dc);
            }
            ReleaseDC(ptr::null_mut(), screen);
            if !ii.hbmMask.is_null() {
                DeleteObject(ii.hbmMask as _);
            }
            if !ii.hbmColor.is_null() {
                DeleteObject(ii.hbmColor as _);
            }
        }
    }

    fn cursor_pos() -> Option<(i32, i32)> {
        unsafe {
            let mut pt = winapi::shared::windef::POINT { x: 0, y: 0 };
            if GetCursorPos(&mut pt) == 0 {
                None
            } else {
                Some((pt.x, pt.y))
            }
        }
    }

    impl LocalCapturer {
        fn open(focus_x: i32, focus_y: i32) -> Self {
            if let Ok(displays) = scrap::Display::all() {
                let idx = displays
                    .iter()
                    .position(|d| {
                        let (ox, oy) = d.origin();
                        focus_x >= ox
                            && focus_y >= oy
                            && focus_x < ox + d.width() as i32
                            && focus_y < oy + d.height() as i32
                    })
                    .unwrap_or(0);
                if let Some(display) = displays.into_iter().nth(idx) {
                    let origin = display.origin();
                    let width = display.width() as i32;
                    let height = display.height() as i32;
                    match scrap::Capturer::new(display) {
                        Ok(capturer) => {
                            use scrap::TraitCapturer;
                            if capturer.is_gdi() {
                                log::warn!("yolo: dxgi unavailable, use gdi full-screen capture");
                                return Self {
                                    capturer: None,
                                    origin_x: origin.0,
                                    origin_y: origin.1,
                                    width,
                                    height,
                                    last: None,
                                    method: "gdi-full",
                                };
                            }
                            return Self {
                                capturer: Some(capturer),
                                origin_x: origin.0,
                                origin_y: origin.1,
                                width,
                                height,
                                last: None,
                                method: "dxgi",
                            };
                        }
                        Err(err) => {
                            log::warn!("yolo: local capturer open failed: {}", err);
                        }
                    }
                }
            }
            let origin_x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
            let origin_y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
            let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
            let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
            Self {
                capturer: None,
                origin_x,
                origin_y,
                width,
                height,
                last: None,
                method: "gdi-full",
            }
        }

        fn grab_yolo(&mut self, _focus_x: i32, _focus_y: i32) -> Result<Capture, String> {
            if self.capturer.is_some() {
                match self.grab() {
                    Ok(mut full) => {
                        paint_cursor(&mut full);
                        return Ok(full);
                    }
                    Err(err) => {
                        log::warn!("yolo: dxgi grab failed, fallback to gdi full screen: {}", err);
                        self.capturer = None;
                        self.method = "gdi-full";
                    }
                }
            }
            self.method = "gdi-full";
            match capture_gdi_rect(self.origin_x, self.origin_y, self.width, self.height) {
                Ok(mut full) => {
                    paint_cursor(&mut full);
                    Ok(full)
                }
                Err(err) => {
                    log::warn!("yolo: gdi full screen failed, fallback to virtual screen: {}", err);
                    self.method = "gdi-virtual";
                    match capture_virtual_screen() {
                        Ok(mut full) => {
                            paint_cursor(&mut full);
                            Ok(full)
                        }
                        Err(err) => Err(err),
                    }
                }
            }
        }

        fn grab(&mut self) -> Result<Capture, String> {
            use scrap::{Frame, TraitCapturer};
            if let Some(capturer) = self.capturer.as_mut() {
                for _ in 0..8 {
                    match capturer.frame(Duration::from_millis(30)) {
                        Ok(Frame::PixelBuffer(buf)) => {
                            let (bgra, width, height) = copy_pixel_buffer(&buf)?;
                            let cap = Capture {
                                bgra,
                                width,
                                height,
                                origin_x: self.origin_x,
                                origin_y: self.origin_y,
                            };
                            self.method = if capturer.is_gdi() { "gdi" } else { "dxgi" };
                            self.width = width;
                            self.height = height;
                            self.last = Some(cap.clone());
                            return Ok(cap);
                        }
                        Ok(_) => {}
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            if let Some(last) = self.last.clone() {
                                self.method = if capturer.is_gdi() { "gdi" } else { "dxgi" };
                                return Ok(last);
                            }
                        }
                        Err(err) => {
                            log::warn!("yolo: local capture frame failed: {}", err);
                            return Err(err.to_string());
                        }
                    }
                }
            }
            Err("dxgi frame unavailable".to_string())
        }
    }

    fn capture_gdi_rect(
        origin_x: i32,
        origin_y: i32,
        width: i32,
        height: i32,
    ) -> Result<Capture, String> {
        unsafe {
            if width <= 0 || height <= 0 {
                return Err("gdi crop size is empty".to_string());
            }
            let screen: HDC = GetDC(ptr::null_mut());
            if screen.is_null() {
                return Err("GetDC failed".to_string());
            }
            let dc = CreateCompatibleDC(screen);
            if dc.is_null() {
                ReleaseDC(ptr::null_mut(), screen);
                return Err("CreateCompatibleDC failed".to_string());
            }
            let bmp = CreateCompatibleBitmap(screen, width, height);
            if bmp.is_null() {
                DeleteDC(dc);
                ReleaseDC(ptr::null_mut(), screen);
                return Err("CreateCompatibleBitmap failed".to_string());
            }
            let old = SelectObject(dc, bmp as _);
            if old.is_null() || old == HGDI_ERROR {
                DeleteObject(bmp as _);
                DeleteDC(dc);
                ReleaseDC(ptr::null_mut(), screen);
                return Err("SelectObject failed".to_string());
            }
            let blit = BitBlt(
                dc,
                0,
                0,
                width,
                height,
                screen,
                origin_x,
                origin_y,
                SRCCOPY | CAPTUREBLT,
            );
            if blit == 0 {
                SelectObject(dc, old);
                DeleteObject(bmp as _);
                DeleteDC(dc);
                ReleaseDC(ptr::null_mut(), screen);
                return Err("BitBlt failed".to_string());
            }
            let stride = width * 4;
            let size = (stride * height) as usize;
            let mut bgra = vec![0u8; size];
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as _,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: size as DWORD,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [RGBQUAD {
                    rgbBlue: 0,
                    rgbGreen: 0,
                    rgbRed: 0,
                    rgbReserved: 0,
                }],
            };
            let got = GetDIBits(
                dc,
                bmp,
                0,
                height as _,
                bgra.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            );
            SelectObject(dc, old);
            DeleteObject(bmp as _);
            DeleteDC(dc);
            ReleaseDC(ptr::null_mut(), screen);
            if got == 0 {
                return Err("GetDIBits failed".to_string());
            }
            Ok(Capture {
                bgra,
                width,
                height,
                origin_x,
                origin_y,
            })
        }
    }

    fn capture_virtual_screen() -> Result<Capture, String> {
        unsafe {
            let origin_x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let origin_y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if width <= 0 || height <= 0 {
                return Err("virtual screen size is empty".to_string());
            }
            let screen: HDC = GetDC(ptr::null_mut());
            if screen.is_null() {
                return Err("GetDC failed".to_string());
            }
            let dc = CreateCompatibleDC(screen);
            if dc.is_null() {
                ReleaseDC(ptr::null_mut(), screen);
                return Err("CreateCompatibleDC failed".to_string());
            }
            let bmp = CreateCompatibleBitmap(screen, width, height);
            if bmp.is_null() {
                DeleteDC(dc);
                ReleaseDC(ptr::null_mut(), screen);
                return Err("CreateCompatibleBitmap failed".to_string());
            }
            let old = SelectObject(dc, bmp as _);
            if old.is_null() || old == HGDI_ERROR {
                DeleteObject(bmp as _);
                DeleteDC(dc);
                ReleaseDC(ptr::null_mut(), screen);
                return Err("SelectObject failed".to_string());
            }
            let blit = BitBlt(
                dc,
                0,
                0,
                width,
                height,
                screen,
                origin_x,
                origin_y,
                SRCCOPY | CAPTUREBLT,
            );
            if blit == 0 {
                SelectObject(dc, old);
                DeleteObject(bmp as _);
                DeleteDC(dc);
                ReleaseDC(ptr::null_mut(), screen);
                return Err("BitBlt failed".to_string());
            }
            let stride = width * 4;
            let size = (stride * height) as usize;
            let mut bgra = vec![0u8; size];
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as _,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: size as DWORD,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [RGBQUAD {
                    rgbBlue: 0,
                    rgbGreen: 0,
                    rgbRed: 0,
                    rgbReserved: 0,
                }],
            };
            let got = GetDIBits(
                dc,
                bmp,
                0,
                height as _,
                bgra.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            );
            SelectObject(dc, old);
            DeleteObject(bmp as _);
            DeleteDC(dc);
            ReleaseDC(ptr::null_mut(), screen);
            if got == 0 {
                return Err("GetDIBits failed".to_string());
            }
            Ok(Capture {
                bgra,
                width,
                height,
                origin_x,
                origin_y,
            })
        }
    }

    fn letterbox_nchw(cap: &Capture) -> (Vec<f32>, Letterbox) {
        let lb = letterbox_params(cap.width, cap.height);
        let new_w = (cap.width as f32 * lb.gain).round() as i32;
        let new_h = (cap.height as f32 * lb.gain).round() as i32;
        let pad_x = lb.pad_x as i32;
        let pad_y = lb.pad_y as i32;
        let mut input = vec![114.0 / 255.0; 3 * (YOLO_INPUT as usize) * (YOLO_INPUT as usize)];
        let plane = (YOLO_INPUT * YOLO_INPUT) as usize;
        for y in 0..new_h {
            let src_y = ((y as f32 + 0.5) / lb.gain - 0.5)
                .round()
                .clamp(0.0, (cap.height - 1) as f32) as i32;
            for x in 0..new_w {
                let src_x = ((x as f32 + 0.5) / lb.gain - 0.5)
                    .round()
                    .clamp(0.0, (cap.width - 1) as f32) as i32;
                let si = ((src_y * cap.width + src_x) * 4) as usize;
                let dx = x + pad_x;
                let dy = y + pad_y;
                if dx < 0 || dy < 0 || dx >= YOLO_INPUT || dy >= YOLO_INPUT {
                    continue;
                }
                let di = (dy * YOLO_INPUT + dx) as usize;
                input[di] = cap.bgra[si + 2] as f32 / 255.0;
                input[plane + di] = cap.bgra[si + 1] as f32 / 255.0;
                input[plane * 2 + di] = cap.bgra[si] as f32 / 255.0;
            }
        }
        (input, lb)
    }

    fn detect(engine: &Engine, cap: &Capture) -> Result<Option<(i32, i32, f32)>, String> {
        let (mut input, lb) = letterbox_nchw(cap);
        let shape: [i64; 4] = [1, 3, YOLO_INPUT as i64, YOLO_INPUT as i64];
        unsafe {
            let create_tensor: unsafe extern "system" fn(
                *const OrtMemoryInfo,
                *mut c_void,
                usize,
                *const i64,
                usize,
                i32,
                *mut *mut OrtValue,
            ) -> *mut OrtStatus = api_fn(engine.api, IDX_CREATE_TENSOR_WITH_DATA);
            let mut tensor = ptr::null_mut();
            check(
                engine.api,
                create_tensor(
                    engine.memory,
                    input.as_mut_ptr() as *mut c_void,
                    input.len() * 4,
                    shape.as_ptr(),
                    4,
                    ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT,
                    &mut tensor,
                ),
            )?;
            let run: unsafe extern "system" fn(
                *mut OrtSession,
                *const OrtRunOptions,
                *const *const c_char,
                *const *const OrtValue,
                usize,
                *const *const c_char,
                usize,
                *mut *mut OrtValue,
            ) -> *mut OrtStatus = api_fn(engine.api, IDX_RUN);
            let in_name = engine.input_name.as_ptr() as *const c_char;
            let out_name = engine.output_name.as_ptr() as *const c_char;
            let inputs = [tensor as *const OrtValue];
            let mut output = ptr::null_mut();
            let status = run(
                engine.session,
                ptr::null(),
                &in_name,
                inputs.as_ptr(),
                1,
                &out_name,
                1,
                &mut output,
            );
            let release_value: unsafe extern "system" fn(*mut OrtValue) =
                api_fn(engine.api, IDX_RELEASE_VALUE);
            release_value(tensor);
            check(engine.api, status)?;
            if output.is_null() {
                return Err("onnxruntime returned empty output".to_string());
            }
            let get_shape: unsafe extern "system" fn(
                *const OrtValue,
                *mut *mut OrtTensorTypeAndShapeInfo,
            ) -> *mut OrtStatus = api_fn(engine.api, IDX_GET_TENSOR_TYPE_AND_SHAPE);
            let mut info = ptr::null_mut();
            check(engine.api, get_shape(output, &mut info))?;
            let get_count: unsafe extern "system" fn(
                *const OrtTensorTypeAndShapeInfo,
                *mut usize,
            ) -> *mut OrtStatus = api_fn(engine.api, IDX_GET_DIMENSIONS_COUNT);
            let mut dims_n = 0usize;
            check(engine.api, get_count(info, &mut dims_n))?;
            let mut dims = vec![0i64; dims_n];
            let get_dims: unsafe extern "system" fn(
                *const OrtTensorTypeAndShapeInfo,
                *mut i64,
                usize,
            ) -> *mut OrtStatus = api_fn(engine.api, IDX_GET_DIMENSIONS);
            check(engine.api, get_dims(info, dims.as_mut_ptr(), dims_n))?;
            let release_info: unsafe extern "system" fn(*mut OrtTensorTypeAndShapeInfo) =
                api_fn(engine.api, IDX_RELEASE_TENSOR_TYPE_AND_SHAPE_INFO);
            release_info(info);
            let mut data_ptr = ptr::null_mut();
            let get_data: unsafe extern "system" fn(*mut OrtValue, *mut *mut c_void) -> *mut OrtStatus =
                api_fn(engine.api, IDX_GET_TENSOR_MUTABLE_DATA);
            check(engine.api, get_data(output, &mut data_ptr))?;
            let count = dims.iter().product::<i64>().max(0) as usize;
            let slice = std::slice::from_raw_parts(data_ptr as *const f32, count);
            let hit = decode_yolo_output(slice, lb, YOLO_CONF);
            release_value(output);
            Ok(hit)
        }
    }

    struct Rng(u64);

    impl Rng {
        fn new() -> Self {
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(1);
            Self(seed | 1)
        }
        fn next_u32(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 as u32
        }
        fn randint(&mut self, lo: i32, hi: i32) -> i32 {
            if hi <= lo {
                return lo;
            }
            lo + (self.next_u32() as i32).rem_euclid(hi - lo + 1)
        }
        fn gain(&mut self) -> f32 {
            0.6 + (self.next_u32() % 301) as f32 / 1000.0
        }
    }

    fn nudge_into_window(
        last_x: i32,
        last_y: i32,
        width: i32,
        height: i32,
        rng: &mut Rng,
        step_min: i32,
        step_max: i32,
    ) -> Vec<(i32, i32)> {
        let width = width.max(1);
        let height = height.max(1);
        let lo = step_min.max(1);
        let hi = step_max.max(lo);
        let idle = lo + 1;
        let mut steps = Vec::new();
        let outside = last_x < 0 || last_y < 0 || last_x >= width || last_y >= height;
        if outside {
            if last_y < 0 {
                steps.push((rng.randint(-1, 1), rng.randint(lo, hi)));
            } else if last_y >= height {
                steps.push((rng.randint(-1, 1), -rng.randint(lo, hi)));
            }
            if last_x < 0 {
                steps.push((rng.randint(lo, hi), rng.randint(-1, 1)));
            } else if last_x >= width {
                steps.push((-rng.randint(lo, hi), rng.randint(-1, 1)));
            }
            if steps.is_empty() {
                steps.push((0, idle));
            }
            return steps;
        }
        if last_y < height / 2 {
            steps.push((rng.randint(-1, 1), rng.randint(lo, hi)));
        } else if last_y > height / 2 {
            steps.push((rng.randint(-1, 1), -rng.randint(lo, hi)));
        }
        if last_x < width / 2 {
            steps.push((rng.randint(lo, hi), rng.randint(-1, 1)));
        } else if last_x > width / 2 {
            steps.push((-rng.randint(lo, hi), rng.randint(-1, 1)));
        }
        if steps.is_empty() {
            steps.push((0, idle));
        }
        steps
    }

    fn click_button(button: i32, mode: i32) -> bool {
        match dxkm::click(button) {
            Ok(()) => {
                log_fix_event(mode, &format!("dxkm click ok button={button}"));
                true
            }
            Err(err) => {
                log::error!("yolo: dxkm click failed: {}", err);
                log_fix_event(mode, &format!("dxkm click failed: {err}"));
                false
            }
        }
    }

    fn run_fix(x: i32, y: i32, button: i32, mode: i32) {
        log_fix_event(
            mode,
            &format!("correction begin target=({x}, {y}) button={button} mode={mode}"),
        );
        log_fix_event(mode, "wait model ready");
        wait_ready(Duration::from_secs(60));
        log_fix_event(mode, "model wait finished");
        if LOAD_FAILED.load(Ordering::SeqCst) {
            log::error!("yolo: skip correction, model is not loaded");
            log_fix_event(mode, "skip correction, model is not loaded");
            return;
        }
        if let Err(err) = dxkm::ensure_ready() {
            log::error!("yolo: dxkm driver is not ready: {}", err);
            log_fix_event(mode, &format!("dxkm driver is not ready: {err}"));
            return;
        }
        log::info!("yolo: correction start target=({}, {}) button={}", x, y, button);
        log_fix_event(
            mode,
            &format!("correction start target=({x}, {y}) button={button}"),
        );
        ensure_game_resolution(Some(mode));
        let mut capturer = LocalCapturer::open(x, y);
        log_fix_event(
            mode,
            &format!(
                "local capturer method={} origin=({}, {}) size={}x{} target={}x{}",
                capturer.method,
                capturer.origin_x,
                capturer.origin_y,
                capturer.width,
                capturer.height,
                YOLO_SCREEN_WIDTH,
                YOLO_SCREEN_HEIGHT
            ),
        );
        log_fix_event(mode, &format!("dxkm mouse_move_to({x}, {y})"));
        if let Err(err) = dxkm::mouse_move_to(x, y) {
            log::error!("yolo: dxkm move failed: {}", err);
            log_fix_event(mode, &format!("dxkm move to target failed: {err}"));
            return;
        }
        if let Some((cx, cy)) = cursor_pos() {
            log_fix_event(mode, &format!("after mouse_move_to cursor=({cx}, {cy})"));
        }
        log_fix_event(mode, &format!("moved to target ({x}, {y}), wait 500ms"));
        std::thread::sleep(Duration::from_millis(500));
        let mut last_x = x;
        let mut last_y = y;
        let mut lost = 0;
        let mut lost_total = 0;
        let mut seen = 0;
        let mut rng = Rng::new();
        let mut scale_x = 1.0f32;
        let mut scale_y = 1.0f32;
        let mut pending_move: Option<(i32, i32, i32, i32)> = None;
        let limit = 20 + 30 + 8 + 8;
        for step in 0..limit {
            let started = Instant::now();
            let cap = match capturer.grab_yolo(last_x, last_y) {
                Ok(c) => c,
                Err(err) => {
                    log::error!("yolo: capture failed: {}", err);
                    log_fix_event(mode, &format!("capture failed: {err}"));
                    return;
                }
            };
            let live = cursor_pos();
            if let (Some((rx, ry, bx, by)), Some((cx, cy))) = (pending_move.take(), live) {
                let at_edge = cx <= cap.origin_x
                    || cy <= cap.origin_y
                    || cx >= cap.origin_x + cap.width - 1
                    || cy >= cap.origin_y + cap.height - 1;
                scale_x = update_move_scale(scale_x, rx, cx - bx, at_edge);
                scale_y = update_move_scale(scale_y, ry, cy - by, at_edge);
                log_fix_event(
                    mode,
                    &format!(
                        "move scale=({scale_x:.2}, {scale_y:.2}) requested=({rx}, {ry}) observed=({}, {})",
                        cx - bx,
                        cy - by
                    ),
                );
            }
            let cursor = live
                .map(|(cx, cy)| format!("({cx}, {cy})"))
                .unwrap_or_else(|| "unknown".to_string());
            log_fix_event(
                mode,
                &format!(
                    "capture step={} method={} full={}x{} origin=({}, {}) focus=({}, {}) cursor={} cost={}ms",
                    step,
                    capturer.method,
                    cap.width,
                    cap.height,
                    cap.origin_x,
                    cap.origin_y,
                    last_x,
                    last_y,
                    cursor,
                    started.elapsed().as_millis()
                ),
            );
            let detect_started = Instant::now();
            let detect_hit = {
                let guard = match ENGINE.lock() {
                    Ok(g) => g,
                    Err(_) => {
                        log::error!("yolo: engine lock poisoned");
                        log_fix_event(mode, "engine lock poisoned");
                        return;
                    }
                };
                match guard.as_ref() {
                    Some(engine) => detect(engine, &cap),
                    None => {
                        log::error!("yolo: engine missing during correction");
                        log_fix_event(mode, "engine missing during correction");
                        return;
                    }
                }
            };
            log_fix_event(
                mode,
                &format!("detect step={step} cost={}ms", detect_started.elapsed().as_millis()),
            );
            match detect_hit {
                Ok(Some((px, py, score))) => {
                    lost = 0;
                    seen += 1;
                    let sx = px + cap.origin_x;
                    let sy = py + cap.origin_y;
                    last_x = sx;
                    last_y = sy;
                    let err_x = x - sx;
                    let err_y = y - sy;
                    log::info!(
                        "yolo: detect ({}, {}) score={:.3} error=({}, {})",
                        sx,
                        sy,
                        score,
                        err_x,
                        err_y
                    );
                    log_fix_event(
                        mode,
                        &format!(
                            "detect ({sx}, {sy}) score={score:.3} error=({err_x}, {err_y}) seen={seen}"
                        ),
                    );
                    if err_x.abs() <= 5 && err_y.abs() <= 5 {
                        if !yolo_test_should_click(button) {
                            log::info!("yolo: correction move done at ({}, {})", sx, sy);
                            log_fix_event(
                                mode,
                                &format!("correction move done at ({sx}, {sy})"),
                            );
                            return;
                        }
                        log_fix_event(
                            mode,
                            &format!("dxkm click button={button} at detect=({sx}, {sy})"),
                        );
                        if click_button(button, mode) {
                            log::info!("yolo: correction click done at ({}, {})", sx, sy);
                            log_fix_event(
                                mode,
                                &format!("correction click done at ({sx}, {sy}) button={button}"),
                            );
                        } else {
                            log_fix_event(mode, "correction stopped, dxkm click failed");
                        }
                        return;
                    }
                    if seen > 20 {
                        log::error!(
                            "yolo: correction gave up, last error=({}, {})",
                            err_x,
                            err_y
                        );
                        log_fix_event(
                            mode,
                            &format!("correction gave up, last error=({err_x}, {err_y})"),
                        );
                        return;
                    }
                    let gain = rng.gain();
                    let step_x = scale_error(err_x, gain);
                    let step_y = scale_error(err_y, gain);
                    let send_x = compensate_relative(step_x, scale_x);
                    let send_y = compensate_relative(step_y, scale_y);
                    log_fix_event(
                        mode,
                        &format!(
                            "dxkm mouse_move_relative({send_x}, {send_y}) gain={gain:.2} want=({step_x}, {step_y}) scale=({scale_x:.2}, {scale_y:.2})"
                        ),
                    );
                    let before = cursor_pos();
                    if let Err(err) = dxkm::mouse_move_relative(send_x, send_y) {
                        log::error!("yolo: dxkm relative move failed: {}", err);
                        log_fix_event(mode, &format!("dxkm relative move failed: {err}"));
                        return;
                    }
                    if let Some((bx, by)) = before {
                        pending_move = Some((send_x, send_y, bx, by));
                    }
                    if let Some((cx, cy)) = cursor_pos() {
                        log_fix_event(mode, &format!("after relative move cursor=({cx}, {cy})"));
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
                Ok(None) => {
                    lost += 1;
                    lost_total += 1;
                    log::warn!("yolo: cursor not found, lost={}", lost);
                    log_fix_event(
                        mode,
                        &format!("cursor not found, lost={lost} lost_total={lost_total}"),
                    );
                    if lost > 30 {
                        log::error!("yolo: cursor lost too many times");
                        log_fix_event(mode, "cursor lost too many times");
                        return;
                    }
                    if lost % 5 == 0 {
                        let cx = cap.origin_x + cap.width / 2;
                        let cy = cap.origin_y + cap.height / 2;
                        log::warn!("yolo: move to screen center ({}, {})", cx, cy);
                        log_fix_event(mode, &format!("dxkm mouse_move_to center ({cx}, {cy})"));
                        if let Err(err) = dxkm::mouse_move_to(cx, cy) {
                            log::error!("yolo: dxkm center move failed: {}", err);
                            log_fix_event(mode, &format!("dxkm center move failed: {err}"));
                            return;
                        }
                        if let Some((px, py)) = cursor_pos() {
                            log_fix_event(mode, &format!("after center move cursor=({px}, {py})"));
                        }
                        last_x = cx;
                        last_y = cy;
                        std::thread::sleep(Duration::from_millis(500));
                        continue;
                    }
                    let (step_min, step_max) = nudge_step_range(lost_total);
                    let base_x = last_x - cap.origin_x;
                    let base_y = last_y - cap.origin_y;
                    let steps = nudge_into_window(
                        base_x,
                        base_y,
                        cap.width,
                        cap.height,
                        &mut rng,
                        step_min,
                        step_max,
                    );
                    log_fix_event(mode, &format!("nudge steps={steps:?}"));
                    for (dx, dy) in steps {
                        let send_x = compensate_relative(dx, scale_x);
                        let send_y = compensate_relative(dy, scale_y);
                        log_fix_event(
                            mode,
                            &format!("dxkm mouse_move_relative nudge({send_x}, {send_y})"),
                        );
                        if let Err(err) = dxkm::mouse_move_relative(send_x, send_y) {
                            log::error!("yolo: dxkm nudge failed: {}", err);
                            log_fix_event(mode, &format!("dxkm nudge failed: {err}"));
                            return;
                        }
                    }
                    if let Some((cx, cy)) = cursor_pos() {
                        log_fix_event(mode, &format!("after nudge cursor=({cx}, {cy})"));
                    }
                    std::thread::sleep(Duration::from_millis(300));
                }
                Err(err) => {
                    log::error!("yolo: detect failed: {}", err);
                    log_fix_event(mode, &format!("detect failed: {err}"));
                    return;
                }
            }
        }
        log::error!("yolo: correction loop ended without reaching target");
        log_fix_event(mode, "correction loop ended without reaching target");
    }

    pub fn request_fix(x: i32, y: i32, button: i32, mode: i32) {
        log_fix_event(
            mode,
            &format!("received cursor fix ({x}, {y}) button={button} mode={mode}"),
        );
        if BUSY.swap(true, Ordering::SeqCst) {
            if let Ok(mut pending) = PENDING_FIX.lock() {
                *pending = Some((x, y, button, mode));
            }
            log::warn!("yolo: correction already running, queue ({}, {})", x, y);
            log_fix_event(
                mode,
                &format!("correction already running, queue ({x}, {y})"),
            );
            return;
        }
        if let Err(err) = std::thread::Builder::new()
            .name("yolo-fix".into())
            .spawn(move || {
                let mut job = (x, y, button, mode);
                loop {
                    run_fix(job.0, job.1, job.2, job.3);
                    let next = PENDING_FIX.lock().ok().and_then(|mut pending| pending.take());
                    if let Some(next) = next {
                        job = next;
                        continue;
                    }
                    BUSY.store(false, Ordering::SeqCst);
                    let queued = PENDING_FIX
                        .lock()
                        .ok()
                        .map(|pending| pending.is_some())
                        .unwrap_or(false);
                    if queued && !BUSY.swap(true, Ordering::SeqCst) {
                        if let Some(next) =
                            PENDING_FIX.lock().ok().and_then(|mut pending| pending.take())
                        {
                            job = next;
                            continue;
                        }
                        BUSY.store(false, Ordering::SeqCst);
                    }
                    break;
                }
            })
        {
            BUSY.store(false, Ordering::SeqCst);
            log::error!("yolo: could not spawn correction thread: {}", err);
            log_fix_event(mode, &format!("could not spawn correction thread: {err}"));
        }
    }

    pub fn start_move_test() {
        if TEST_BUSY.swap(true, Ordering::SeqCst) {
            log_fix_event(3, "move test already running");
            return;
        }
        if let Ok(mut buf) = TEST_LOG.lock() {
            buf.clear();
        }
        TEST_CAPTURE.store(true, Ordering::SeqCst);
        if let Err(err) = std::thread::Builder::new()
            .name("yolo-move-test".into())
            .spawn(|| {
                run_move_test();
                TEST_CAPTURE.store(false, Ordering::SeqCst);
                TEST_BUSY.store(false, Ordering::SeqCst);
            })
        {
            TEST_CAPTURE.store(false, Ordering::SeqCst);
            TEST_BUSY.store(false, Ordering::SeqCst);
            log::error!("yolo: could not spawn move test thread: {}", err);
        }
    }

    pub fn move_test_log() -> String {
        TEST_LOG
            .lock()
            .map(|buf| buf.clone())
            .unwrap_or_else(|_| "move test log lock failed".to_string())
    }

    pub fn move_test_busy() -> bool {
        TEST_BUSY.load(Ordering::SeqCst)
    }

    fn run_move_test() {
        ensure_game_resolution(Some(3));
        let origin_x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
        let origin_y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
        let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
        let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(1);
        let rx = ((seed % 1000) as f32) / 999.0;
        let ry = (((seed / 1000) % 1000) as f32) / 999.0;
        let (x, y) = yolo_center_test_point(origin_x, origin_y, width, height, rx, ry);
        log_fix_event(
            3,
            &format!(
                "move test begin screen=({origin_x},{origin_y}) {width}x{height} target=({x},{y})"
            ),
        );
        if BUSY.swap(true, Ordering::SeqCst) {
            log_fix_event(3, "correction already running, skip move test");
            return;
        }
        run_fix(x, y, 0, 3);
        BUSY.store(false, Ordering::SeqCst);
        if let Some((px, py, button, mode)) =
            PENDING_FIX.lock().ok().and_then(|mut pending| pending.take())
        {
            request_fix(px, py, button, mode);
        }
        log_fix_event(3, "move test finished");
    }

    impl Drop for Engine {
        fn drop(&mut self) {
            unsafe {
                if !self.session.is_null() {
                    let release: unsafe extern "system" fn(*mut OrtSession) =
                        api_fn(self.api, IDX_RELEASE_SESSION);
                    release(self.session);
                }
                if !self.memory.is_null() {
                    let release: unsafe extern "system" fn(*mut OrtMemoryInfo) =
                        api_fn(self.api, IDX_RELEASE_MEMORY_INFO);
                    release(self.memory);
                }
                if !self.env.is_null() {
                    let release: unsafe extern "system" fn(*mut OrtEnv) =
                        api_fn(self.api, IDX_RELEASE_ENV);
                    release(self.env);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_error_keeps_direction() {
        assert_eq!(scale_error(10, 0.6), 6);
        assert_eq!(scale_error(1, 0.2), 1);
        assert_eq!(scale_error(-1, 0.2), -1);
        assert_eq!(scale_error(0, 0.9), 0);
    }

    #[test]
    fn relative_move_is_divided_by_observed_scale() {
        assert_eq!(compensate_relative(-77, 1.0), -77);
        assert_eq!(compensate_relative(-77, 1.84), -42);
        assert_eq!(compensate_relative(1, 2.0), 1);
        assert_eq!(compensate_relative(-1, 2.0), -1);
        assert_eq!(compensate_relative(0, 2.0), 0);
    }

    #[test]
    fn move_scale_follows_observed_ratio_and_ignores_edge() {
        let scale = update_move_scale(1.0, -77, -142, false);
        assert!((scale - 142.0 / 77.0).abs() < 0.01);
        assert_eq!(update_move_scale(1.5, -77, -142, true), 1.5);
        assert_eq!(update_move_scale(1.5, 2, 4, false), 1.5);
        assert_eq!(update_move_scale(1.5, -20, 30, false), 1.5);
    }

    #[test]
    fn letterbox_maps_box_back_to_image() {
        let lb = letterbox_params(1920, 1080);
        assert!(lb.gain > 0.0);
        let mapped = map_box_to_image(320.0, 320.0, 20.0, 20.0, lb);
        assert!(mapped.x1 < mapped.x2);
        assert!(mapped.y1 < mapped.y2);
    }

    #[test]
    fn decode_picks_highest_score_box() {
        let mut output = vec![0.0f32; 12 * YOLO_ANCHORS];
        output[0] = 100.0;
        output[YOLO_ANCHORS] = 80.0;
        output[2 * YOLO_ANCHORS] = 20.0;
        output[3 * YOLO_ANCHORS] = 10.0;
        output[4 * YOLO_ANCHORS] = 0.9;
        let lb = Letterbox {
            gain: 1.0,
            pad_x: 0.0,
            pad_y: 0.0,
        };
        let hit = decode_yolo_output(&output, lb, 0.25).expect("box");
        assert_eq!(hit.0, 90);
        assert_eq!(hit.1, 75);
    }

    #[test]
    fn vc_runtime_rejects_2019_14_22() {
        assert!(!vc_runtime_is_sufficient(14, 22));
        assert!(!vc_runtime_is_sufficient(14, 29));
    }

    #[test]
    fn vc_runtime_accepts_vs2022_runtime() {
        assert!(vc_runtime_is_sufficient(14, 40));
        assert!(vc_runtime_is_sufficient(14, 52));
        assert!(vc_runtime_is_sufficient(15, 0));
    }

    #[test]
    fn single_yolo_mode_is_only_3() {
        assert!(single_yolo_mode(3));
        assert!(!single_yolo_mode(2));
        assert!(!single_yolo_mode(1));
        assert!(!single_yolo_mode(0));
    }

    #[test]
    fn yolo_fix_logging_covers_correction_modes() {
        assert!(yolo_fix_logging(2));
        assert!(yolo_fix_logging(3));
        assert!(!yolo_fix_logging(1));
    }

    #[test]
    fn yolo_mouse_mode_only_applies_to_screen_wall_popup() {
        assert!(yolo_enabled_for_screen_wall_popup(2, true));
        assert!(yolo_enabled_for_screen_wall_popup(3, true));
        assert!(!yolo_enabled_for_screen_wall_popup(2, false));
        assert!(!yolo_enabled_for_screen_wall_popup(3, false));
        assert!(!yolo_enabled_for_screen_wall_popup(1, true));
        assert!(single_yolo_for_screen_wall_popup(3, true));
        assert!(!single_yolo_for_screen_wall_popup(3, false));
        assert!(!single_yolo_for_screen_wall_popup(2, true));
        assert!(skip_native_mouse_for_single_yolo(3, true, 0, 0));
        assert!(skip_native_mouse_for_single_yolo(3, true, 1, 1));
        assert!(skip_native_mouse_for_single_yolo(3, true, 2, 2));
        assert!(!skip_native_mouse_for_single_yolo(3, true, 3, 4));
        assert!(!skip_native_mouse_for_single_yolo(2, true, 0, 0));
        assert!(!skip_native_mouse_for_single_yolo(3, false, 0, 0));
    }

    #[test]
    fn yolo_center_test_point_stays_near_center_and_off_edges() {
        let (x, y) = yolo_center_test_point(0, 0, 1280, 960, 0.0, 0.0);
        assert!(x >= 80 && x <= 1200);
        assert!(y >= 80 && y <= 880);
        assert!((x - 640).abs() <= 1280 / 6 + 1);
        assert!((y - 480).abs() <= 960 / 6 + 1);
        let (x, y) = yolo_center_test_point(0, 0, 1280, 960, 1.0, 1.0);
        assert!(x >= 80 && x <= 1200);
        assert!(y >= 80 && y <= 880);
        assert!(!yolo_test_should_click(0));
        assert!(yolo_test_should_click(1));
        assert!(yolo_should_open_dxkm(true, true));
        assert!(!yolo_should_open_dxkm(false, true));
        assert!(yolo_should_open_dxkm(false, false));
    }

    #[test]
    fn yolo_crop_keeps_focus_inside_640() {
        let (x, y, w, h) = yolo_crop_rect(1920, 1080, 100, 80, 640);
        assert_eq!((w, h), (640, 640));
        assert_eq!((x, y), (0, 0));
        let (x, y, w, h) = yolo_crop_rect(1920, 1080, 1800, 1000, 640);
        assert_eq!((w, h), (640, 640));
        assert_eq!((x, y), (1280, 440));
        let (x, y, w, h) = yolo_crop_rect(800, 600, 400, 300, 640);
        assert_eq!((x, y, w, h), (80, 0, 640, 600));
    }

    #[test]
    fn letterbox_covers_1024x768_full_screen() {
        let lb = letterbox_params(YOLO_SCREEN_WIDTH, YOLO_SCREEN_HEIGHT);
        assert!((lb.gain - 0.625).abs() < 0.001);
        let mapped = map_box_to_image(320.0, 240.0, 20.0, 20.0, lb);
        assert!(mapped.x1 >= 0.0 && mapped.x2 <= YOLO_SCREEN_WIDTH as f32);
        assert!(mapped.y1 >= 0.0 && mapped.y2 <= YOLO_SCREEN_HEIGHT as f32);
    }

    #[test]
    fn yolo_fix_log_uses_hourly_filename() {
        assert_eq!(yolo_fix_log_filename("2026-12-30-22"), "yolo-2026-12-30-22.log");
    }

    #[test]
    fn yolo_fix_log_prefers_user_desktop() {
        let home = std::env::temp_dir().join(format!(
            "yolo-fix-desktop-{}-{}",
            std::process::id(),
            chrono::Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let desktop = home.join("Desktop");
        std::fs::create_dir_all(&desktop).expect("desktop");
        assert_eq!(yolo_fix_log_desktop_dir(&home), desktop);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn yolo_fix_log_appends_into_hourly_file() {
        let dir = std::env::temp_dir().join(format!(
            "yolo-fix-log-{}-{}",
            std::process::id(),
            chrono::Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let now = chrono::Local::now();
        let path = append_yolo_fix_log_to(&dir, now, "correction start target=(10, 20) button=1")
            .expect("write");
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some(yolo_fix_log_filename(&yolo_fix_log_stamp(now)).as_str())
        );
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.contains("correction start target=(10, 20) button=1"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
