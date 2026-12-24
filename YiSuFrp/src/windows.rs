use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    process::Child,
    ptr::null,
};
use windows_sys::Win32::{System::JobObjects::*, UI::Controls::Dialogs::*};

pub fn pick() -> Option<PathBuf> {
    let mut path = [0u16; 32768];
    let filter: Vec<u16> = "YiSuFrp 设备配置 (*.json)\0*.json\0\0"
        .encode_utf16()
        .collect();
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        Flags: OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_EXPLORER,
        ..Default::default()
    };
    // The dialog owns neither buffer. Both remain valid until it returns.
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return None;
    }
    let end = path.iter().position(|v| *v == 0)?;
    Some(PathBuf::from(String::from_utf16(&path[..end]).ok()?))
}

pub fn attach(child: &Child) -> io::Result<OwnedHandle> {
    // A private job ensures frpc also exits if Windows closes the GUI unexpectedly.
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SW_HIDE, SW_RESTORE, SetForegroundWindow, ShowWindow,
};

pub struct Tray {
    _icon: TrayIcon,
    hwnd: isize,
    events: std::sync::mpsc::Receiver<String>,
}
fn restore(hwnd: isize) {
    // The window belongs to this eframe instance. The tray is dropped with it.
    unsafe {
        ShowWindow(hwnd as _, SW_RESTORE);
        SetForegroundWindow(hwnd as _);
    }
}
impl Tray {
    pub fn create(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let RawWindowHandle::Win32(window) = cc.window_handle().ok()?.as_raw() else {
            return None;
        };
        let hwnd = window.hwnd.get();
        let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/tray.png")).ok()?;
        let menu = Menu::new();
        for (id, text) in [
            ("show", "显示窗口"),
            ("disconnect", "断开连接"),
            ("quit", "退出 YiSuFrp"),
        ] {
            menu.append(&MenuItem::with_id(id, text, true, None)).ok()?;
        }
        let icon = TrayIconBuilder::new()
            .with_icon(Icon::from_rgba(icon.rgba, icon.width, icon.height).ok()?)
            .with_tooltip("YiSuFrp")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .ok()?;
        let (send, events) = std::sync::mpsc::channel();
        let ctx = cc.egui_ctx.clone();
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            let _ = send.send(e.id.0);
            restore(hwnd);
            ctx.request_repaint();
        }));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                restore(hwnd)
            }
        }));
        Some(Self {
            _icon: icon,
            hwnd,
            events,
        })
    }
    pub fn hide(&self) {
        unsafe {
            ShowWindow(self.hwnd as _, SW_HIDE);
        }
    }
    pub fn event(&self) -> Option<String> {
        self.events.try_recv().ok()
    }
}
