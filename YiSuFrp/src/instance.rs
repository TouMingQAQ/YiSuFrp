//! One client per interactive Windows session, shared by portable and installed builds.
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
        UI::WindowsAndMessaging::{
            EnumWindows, FindWindowW, GetPropW, IsIconic, IsWindowVisible, SW_RESTORE, SW_SHOW,
            SetForegroundWindow, SetPropW, ShowWindowAsync,
        },
    },
    core::{BOOL, PCWSTR, w},
};

const WINDOW_MARK: PCWSTR = w!("YiSuFrp.Client.MainWindow");

pub struct Instance(OwnedHandle);

impl Drop for Instance {
    fn drop(&mut self) {
        // acquire() and drop both run on the main thread.
        unsafe { ReleaseMutex(self.0.as_raw_handle()) };
    }
}

pub fn acquire() -> io::Result<Option<Instance>> {
    // Local\ scopes the lock to this Windows session. No inherited handle in frpc.
    let raw = unsafe { CreateMutexW(null(), 0, w!("Local\\YiSuFrp.Client")) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut wait = 0;
    loop {
        match unsafe { WaitForSingleObject(raw, wait) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => {
                let guard = Instance(handle);
                // These releases predate the mutex and window property.
                for title in [w!("YiSuFrp 0.0.2"), w!("YiSuFrp 0.0.3")] {
                    let hwnd = unsafe { FindWindowW(w!("Window Class"), title) };
                    if !hwnd.is_null() {
                        activate(hwnd);
                        return Ok(None);
                    }
                }
                return Ok(Some(guard));
            }
            WAIT_TIMEOUT => {
                let mut hwnd: HWND = null_mut();
                // EnumWindows is synchronous and also visits hidden top-level windows.
                unsafe { EnumWindows(Some(find_client), (&mut hwnd as *mut HWND) as LPARAM) };
                if !hwnd.is_null() {
                    activate(hwnd);
                    return Ok(None);
                }
                // Another launch may still be initializing the renderer. Never
                // start a second client if that launch is slow or unresponsive.
                if Instant::now() >= deadline {
                    return Ok(None);
                }
                wait = 50;
            }
            _ => return Err(io::Error::last_os_error()),
        }
    }
}

pub fn register(cc: &eframe::CreationContext<'_>) -> io::Result<()> {
    let RawWindowHandle::Win32(window) = cc.window_handle().map_err(io::Error::other)?.as_raw()
    else {
        return Err(io::Error::other("无法识别客户端窗口"));
    };
    let hwnd = window.hwnd.get() as HWND;
    if unsafe { SetPropW(hwnd, WINDOW_MARK, hwnd) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

unsafe extern "system" fn find_client(hwnd: HWND, out: LPARAM) -> BOOL {
    if unsafe { GetPropW(hwnd, WINDOW_MARK) } == hwnd {
        unsafe { *(out as *mut HWND) = hwnd };
        return 0;
    }
    1
}

fn activate(hwnd: HWND) {
    // The newly launched process can request foreground focus. Restore only
    // minimized windows so an already maximized client keeps its size.
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindowAsync(hwnd, SW_RESTORE);
        } else if IsWindowVisible(hwnd) == 0 {
            ShowWindowAsync(hwnd, SW_SHOW);
        }
        // The other thread may not have processed the show request yet.
        // Bound the wait so a stalled UI never blocks the launcher indefinitely.
        for _ in 0..30 {
            if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        SetForegroundWindow(hwnd);
    }
}
