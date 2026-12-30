use hbb_common::{bail, log, ResultType};
use std::{
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};
use winreg::{
    enums::{HKEY_LOCAL_MACHINE, REG_BINARY, REG_EXPAND_SZ},
    RegKey, RegValue,
};
use windows_service::{
    service::{ServiceAccess, ServiceState},
    service_manager::{ServiceManager, ServiceManagerAccess},
};

const DRIVER_NAME: &str = "dxkm";
const DEVICE_PATH: &str = "\\\\.\\kmclass";
const FILE_DEVICE_KEYMOUSE: u32 = 0x8000;
const KEYMOUSE_IOCTL_BASE: u32 = 0x800;
const METHOD_BUFFERED: u32 = 0;
const FILE_ANY_ACCESS: u32 = 0;
const MOUSE_MOVE_RELATIVE: u16 = 0x00;
const MOUSE_LEFT_BUTTON_DOWN: u16 = 0x0001;
const MOUSE_LEFT_BUTTON_UP: u16 = 0x0002;
const MOUSE_RIGHT_BUTTON_DOWN: u16 = 0x0004;
const MOUSE_RIGHT_BUTTON_UP: u16 = 0x0008;

static HANDLE: Mutex<Option<isize>> = Mutex::new(None);

#[repr(C)]
struct MouseInputData {
    unit_id: u16,
    flags: u16,
    button_flags: u16,
    button_data: u16,
    raw_buttons: u32,
    last_x: i32,
    last_y: i32,
    extra: u32,
}

fn ctl_code(device: u32, function: u32, method: u32, access: u32) -> u32 {
    (device << 16) | (access << 14) | (function << 2) | method
}

fn ioctl_mouse() -> u32 {
    ctl_code(
        FILE_DEVICE_KEYMOUSE,
        KEYMOUSE_IOCTL_BASE + 1,
        METHOD_BUFFERED,
        FILE_ANY_ACCESS,
    )
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

pub fn driver_sys_path() -> Option<PathBuf> {
    let path = exe_dir()?.join("dxkm.sys");
    if path.is_file() {
        Some(path)
    } else {
        None
    }
}

fn write_driver_registry(sys_path: &Path) -> ResultType<()> {
    let hk = RegKey::predef(HKEY_LOCAL_MACHINE);
    let (key, _) = hk.create_subkey(r"SYSTEM\CurrentControlSet\Services\dxkm")?;
    key.set_value("DisplayName", &DRIVER_NAME)?;
    key.set_value("ErrorControl", &1u32)?;
    let image = format!(r"\??\{}", sys_path.display());
    let mut image_bytes: Vec<u8> = OsStr::new(&image)
        .encode_wide()
        .chain(std::iter::once(0))
        .flat_map(|c| c.to_le_bytes())
        .collect();
    key.set_raw_value(
        "ImagePath",
        &RegValue {
            vtype: REG_EXPAND_SZ,
            bytes: image_bytes.drain(..).collect(),
        },
    )?;
    key.set_value("Start", &3u32)?;
    key.set_value("Type", &1u32)?;
    let (security, _) = key.create_subkey("Security")?;
    security.set_raw_value(
        "Security",
        &RegValue {
            vtype: REG_BINARY,
            bytes: Vec::new(),
        },
    )?;
    Ok(())
}

fn open_service(
    access: ServiceAccess,
) -> ResultType<(
    windows_service::service_manager::ServiceManager,
    windows_service::service::Service,
)> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let service = manager.open_service(DRIVER_NAME, access)?;
    Ok((manager, service))
}

fn service_state() -> Option<ServiceState> {
    let (_manager, service) = open_service(ServiceAccess::QUERY_STATUS).ok()?;
    service.query_status().ok().map(|s| s.current_state)
}

fn wait_for_state(want: ServiceState, tries: u32) -> bool {
    for _ in 0..tries {
        if service_state() == Some(want) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    service_state() == Some(want)
}

pub fn stop_driver() -> ResultType<()> {
    close_handle();
    let Ok((_manager, service)) = open_service(ServiceAccess::STOP | ServiceAccess::QUERY_STATUS)
    else {
        return Ok(());
    };
    if let Ok(status) = service.query_status() {
        if status.current_state != ServiceState::Stopped {
            let _ = service.stop();
            if !wait_for_state(ServiceState::Stopped, 25) {
                bail!("dxkm: driver did not stop");
            }
        }
    }
    Ok(())
}

pub fn uninstall_driver() -> ResultType<()> {
    stop_driver()?;
    let Ok((_manager, service)) = open_service(ServiceAccess::DELETE | ServiceAccess::QUERY_STATUS)
    else {
        return Ok(());
    };
    service.delete()?;
    log::info!("dxkm: driver service removed");
    Ok(())
}

pub fn install_and_start() -> ResultType<()> {
    let sys_path = driver_sys_path().ok_or_else(|| hbb_common::anyhow::anyhow!("dxkm.sys not found beside the program"))?;
    if service_state() == Some(ServiceState::Running) {
        let current = current_image_path();
        let want = format!(r"\??\{}", sys_path.display());
        if current.as_deref() == Some(want.as_str()) {
            return open_device();
        }
        stop_driver()?;
    }
    write_driver_registry(&sys_path)?;
    start_driver()?;
    open_device()?;
    log::info!("dxkm: driver started from {}", sys_path.display());
    Ok(())
}

pub fn prepare_for_service() -> ResultType<()> {
    install_and_start()?;
    close_handle();
    log::info!("dxkm: driver ready before server start");
    Ok(())
}

fn current_image_path() -> Option<String> {
    let hk = RegKey::predef(HKEY_LOCAL_MACHINE);
    let key = hk
        .open_subkey(r"SYSTEM\CurrentControlSet\Services\dxkm")
        .ok()?;
    key.get_value("ImagePath").ok()
}

fn start_driver() -> ResultType<()> {
    if service_state() == Some(ServiceState::Running) {
        return Ok(());
    }
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let service = match manager.open_service(
        DRIVER_NAME,
        ServiceAccess::START | ServiceAccess::QUERY_STATUS,
    ) {
        Ok(s) => s,
        Err(_) => {
            create_service_from_registry()?;
            manager.open_service(
                DRIVER_NAME,
                ServiceAccess::START | ServiceAccess::QUERY_STATUS,
            )?
        }
    };
    match service.start(&[] as &[&str]) {
        Ok(()) => {}
        Err(err) => {
            if service_state() != Some(ServiceState::Running) {
                bail!("dxkm: start failed: {}", err);
            }
        }
    }
    if !wait_for_state(ServiceState::Running, 25) {
        bail!("dxkm: driver did not enter running state");
    }
    Ok(())
}

fn create_service_from_registry() -> ResultType<()> {
    let sys_path = driver_sys_path().ok_or_else(|| hbb_common::anyhow::anyhow!("dxkm.sys not found beside the program"))?;
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )?;
    let info = windows_service::service::ServiceInfo {
        name: DRIVER_NAME.into(),
        display_name: DRIVER_NAME.into(),
        service_type: windows_service::service::ServiceType::KERNEL_DRIVER,
        start_type: windows_service::service::ServiceStartType::OnDemand,
        error_control: windows_service::service::ServiceErrorControl::Normal,
        executable_path: sys_path,
        launch_arguments: vec![],
        dependencies: vec![],
        account_name: None,
        account_password: None,
    };
    let _ = manager.create_service(&info, ServiceAccess::START | ServiceAccess::QUERY_STATUS);
    write_driver_registry(
        &driver_sys_path()
            .ok_or_else(|| hbb_common::anyhow::anyhow!("dxkm.sys not found beside the program"))?,
    )?;
    Ok(())
}

fn close_handle() {
    if let Ok(mut guard) = HANDLE.lock() {
        if let Some(raw) = guard.take() {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(windows::Win32::Foundation::HANDLE(
                    raw as _,
                ));
            }
        }
    }
}

fn open_device() -> ResultType<()> {
    close_handle();
    let path = wide(DEVICE_PATH);
    let handle = unsafe {
        windows::Win32::Storage::FileSystem::CreateFileW(
            windows::core::PCWSTR(path.as_ptr()),
            windows::Win32::Foundation::GENERIC_READ.0 | windows::Win32::Foundation::GENERIC_WRITE.0,
            windows::Win32::Storage::FileSystem::FILE_SHARE_READ
                | windows::Win32::Storage::FileSystem::FILE_SHARE_WRITE,
            None,
            windows::Win32::Storage::FileSystem::OPEN_EXISTING,
            windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    let handle = match handle {
        Ok(h) if h != windows::Win32::Foundation::INVALID_HANDLE_VALUE => h,
        Ok(_) | Err(_) => {
            bail!(
                "dxkm: cannot open {}: {}",
                DEVICE_PATH,
                std::io::Error::last_os_error()
            );
        }
    };
    *HANDLE.lock().unwrap() = Some(handle.0 as isize);
    Ok(())
}

pub fn ensure_ready() -> ResultType<()> {
    {
        let guard = HANDLE.lock().unwrap();
        if guard.is_some() {
            return Ok(());
        }
    }
    if service_state() != Some(ServiceState::Running) {
        install_and_start()?;
        return Ok(());
    }
    open_device()
}

fn send_mouse(data: &MouseInputData) -> ResultType<()> {
    ensure_ready()?;
    let raw = {
        let guard = HANDLE.lock().unwrap();
        match *guard {
            Some(h) => h,
            None => bail!("dxkm: device handle is closed"),
        }
    };
    let mut returned = 0u32;
    let ok = unsafe {
        windows::Win32::System::IO::DeviceIoControl(
            windows::Win32::Foundation::HANDLE(raw as _),
            ioctl_mouse(),
            Some(data as *const _ as *const _),
            std::mem::size_of::<MouseInputData>() as u32,
            None,
            0,
            Some(&mut returned),
            None,
        )
    };
    if ok.is_err() {
        bail!("dxkm: mouse ioctl failed: {}", std::io::Error::last_os_error());
    }
    Ok(())
}

fn mouse_button(flags: u16) -> ResultType<()> {
    send_mouse(&MouseInputData {
        unit_id: 0,
        flags: 0,
        button_flags: flags,
        button_data: 0,
        raw_buttons: 0,
        last_x: 0,
        last_y: 0,
        extra: 0,
    })
}

pub fn mouse_move_relative(dx: i32, dy: i32) -> ResultType<()> {
    send_mouse(&MouseInputData {
        unit_id: 0,
        flags: MOUSE_MOVE_RELATIVE,
        button_flags: 0,
        button_data: 0,
        raw_buttons: 0,
        last_x: dx,
        last_y: dy,
        extra: 0,
    })
}

pub fn mouse_move_to(x: i32, y: i32) -> ResultType<()> {
    ensure_ready()?;
    let ok = unsafe { windows::Win32::UI::WindowsAndMessaging::SetCursorPos(x, y) };
    if ok.is_ok() {
        return Ok(());
    }
    let mut pt = windows::Win32::Foundation::POINT::default();
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt)?;
    }
    mouse_move_relative(x - pt.x, y - pt.y)?;
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SetCursorPos(x, y)?;
    }
    Ok(())
}

pub fn click(button: i32) -> ResultType<()> {
    let (down, up) = if button == 2 {
        (MOUSE_RIGHT_BUTTON_DOWN, MOUSE_RIGHT_BUTTON_UP)
    } else {
        (MOUSE_LEFT_BUTTON_DOWN, MOUSE_LEFT_BUTTON_UP)
    };
    mouse_button(down)?;
    std::thread::sleep(Duration::from_millis(10));
    mouse_button(up)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_ioctl_matches_dx_framework() {
        assert_eq!(ioctl_mouse(), 0x80002004);
        assert_eq!(std::mem::size_of::<MouseInputData>(), 24);
    }
}
