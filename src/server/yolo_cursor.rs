use std::time::Duration;

pub const YOLO_INPUT: i32 = 640;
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

pub fn request_fix(x: i32, y: i32, button: i32) {
    #[cfg(windows)]
    windows_impl::request_fix(x, y, button);
    #[cfg(not(windows))]
    {
        let _ = (x, y, button);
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
    use winapi::{
        shared::{
            minwindef::{DWORD, HMODULE},
            windef::HDC,
        },
        um::{
            libloaderapi::{GetModuleFileNameW, GetModuleHandleW, GetProcAddress, LoadLibraryW},
            wingdi::{
                BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
                GetDIBits, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT,
                DIB_RGB_COLORS, HGDI_ERROR, RGBQUAD, SRCCOPY,
            },
            winuser::{
                GetDC, GetSystemMetrics, MessageBoxW, ReleaseDC, MB_ICONWARNING, MB_OK,
                MB_SETFOREGROUND, MB_TOPMOST, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
                SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
            },
            winver::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO},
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
    static LOAD_FAILED: AtomicBool = AtomicBool::new(false);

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

    pub fn preload() {
        START.call_once(|| {
            if let Err(err) = dxkm::ensure_ready() {
                log::warn!("yolo: dxkm driver not ready at startup: {}", err);
            }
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

    struct Capture {
        bgra: Vec<u8>,
        width: i32,
        height: i32,
        origin_x: i32,
        origin_y: i32,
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

    fn click_button(button: i32) {
        if let Err(err) = dxkm::click(button) {
            log::error!("yolo: dxkm click failed: {}", err);
        }
    }

    fn run_fix(x: i32, y: i32, button: i32) {
        wait_ready(Duration::from_secs(60));
        if LOAD_FAILED.load(Ordering::SeqCst) {
            log::error!("yolo: skip correction, model is not loaded");
            return;
        }
        if let Err(err) = dxkm::ensure_ready() {
            log::error!("yolo: dxkm driver is not ready: {}", err);
            return;
        }
        log::info!("yolo: correction start target=({}, {}) button={}", x, y, button);
        if let Err(err) = dxkm::mouse_move_to(x, y) {
            log::error!("yolo: dxkm move failed: {}", err);
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
        let mut last_x = x;
        let mut last_y = y;
        let mut lost = 0;
        let mut lost_total = 0;
        let mut seen = 0;
        let mut rng = Rng::new();
        let limit = 20 + 30 + 8;
        for _ in 0..limit {
            let cap = match capture_virtual_screen() {
                Ok(c) => c,
                Err(err) => {
                    log::error!("yolo: capture failed: {}", err);
                    return;
                }
            };
            let detect_hit = {
                let guard = match ENGINE.lock() {
                    Ok(g) => g,
                    Err(_) => {
                        log::error!("yolo: engine lock poisoned");
                        return;
                    }
                };
                match guard.as_ref() {
                    Some(engine) => detect(engine, &cap),
                    None => {
                        log::error!("yolo: engine missing during correction");
                        return;
                    }
                }
            };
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
                    if err_x.abs() <= 5 && err_y.abs() <= 5 {
                        click_button(button);
                        log::info!("yolo: correction click done at ({}, {})", sx, sy);
                        return;
                    }
                    if seen > 20 {
                        log::error!(
                            "yolo: correction gave up, last error=({}, {})",
                            err_x,
                            err_y
                        );
                        return;
                    }
                    let gain = rng.gain();
                    let step_x = scale_error(err_x, gain);
                    let step_y = scale_error(err_y, gain);
                    if let Err(err) = dxkm::mouse_move_relative(step_x, step_y) {
                        log::error!("yolo: dxkm relative move failed: {}", err);
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
                Ok(None) => {
                    lost += 1;
                    lost_total += 1;
                    log::warn!("yolo: cursor not found, lost={}", lost);
                    if lost > 30 {
                        log::error!("yolo: cursor lost too many times");
                        return;
                    }
                    if lost % 5 == 0 {
                        let cx = cap.origin_x + cap.width / 2;
                        let cy = cap.origin_y + cap.height / 2;
                        log::warn!("yolo: move to screen center ({}, {})", cx, cy);
                        if let Err(err) = dxkm::mouse_move_to(cx, cy) {
                            log::error!("yolo: dxkm center move failed: {}", err);
                            return;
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
                    for (dx, dy) in steps {
                        if let Err(err) = dxkm::mouse_move_relative(dx, dy) {
                            log::error!("yolo: dxkm nudge failed: {}", err);
                            return;
                        }
                    }
                    std::thread::sleep(Duration::from_millis(300));
                }
                Err(err) => {
                    log::error!("yolo: detect failed: {}", err);
                    return;
                }
            }
        }
        log::error!("yolo: correction loop ended without reaching target");
    }

    pub fn request_fix(x: i32, y: i32, button: i32) {
        if BUSY.swap(true, Ordering::SeqCst) {
            log::warn!("yolo: correction already running, drop ({}, {})", x, y);
            return;
        }
        if let Err(err) = std::thread::Builder::new()
            .name("yolo-fix".into())
            .spawn(move || {
                run_fix(x, y, button);
                BUSY.store(false, Ordering::SeqCst);
            })
        {
            BUSY.store(false, Ordering::SeqCst);
            log::error!("yolo: could not spawn correction thread: {}", err);
        }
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
}
