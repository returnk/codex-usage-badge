use std::ffi::c_void;
use std::path::Path;
use uiautomation::{
    types::{ControlType, Handle, PropertyConditionFlags, TreeScope, UIProperty},
    UIAutomation, UIElement,
};
use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, FILETIME, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMWA_BORDER_COLOR,
    DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_NCRENDERING_POLICY,
};
use windows::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, DeleteObject, EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint,
    SetWindowRgn, HDC, HGDIOBJ, HMONITOR, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetClientRect, GetCursorPos, GetForegroundWindow,
    GetGUIThreadInfo, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId,
    IsIconic, IsWindow, IsWindowVisible, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    GUITHREADINFO, GWLP_HWNDPARENT, GWL_EXSTYLE, GWL_STYLE, GW_OWNER, HWND_NOTOPMOST, HWND_TOP,
    HWND_TOPMOST, MA_NOACTIVATE, PA_NOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOCOPYBITS,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    WM_MOUSEACTIVATE, WM_NCACTIVATE, WM_NCDESTROY, WM_POINTERACTIVATE, WS_CAPTION, WS_CHILD,
    WS_EX_APPWINDOW, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME, WS_EX_NOACTIVATE, WS_EX_STATICEDGE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP,
    WS_SYSMENU, WS_THICKFRAME,
};

// Win32 fixture windows share desktop z-order even when Rust runs tests on
// different threads. Keep those fixtures isolated; this is absent in builds.
#[cfg(test)]
pub(crate) static WINDOW_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub created: u64,
}

fn process_identity(pid: u32) -> windows::core::Result<ProcessIdentity> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
        let (mut created, mut exit, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let result = GetProcessTimes(process, &mut created, &mut exit, &mut kernel, &mut user);
        let _ = CloseHandle(process);
        result?;
        Ok(ProcessIdentity {
            pid,
            created: ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64,
        })
    }
}

fn window_pid(raw: isize) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd(raw), Some(&mut pid));
    }
    pid
}

#[derive(Debug, PartialEq, Eq)]
pub struct WindowObservation {
    pub pid: u32,
    pub tid: u32,
    pub owner: isize,
    pub visible: bool,
    pub iconic: bool,
    pub style: isize,
    pub exstyle: isize,
    pub rect: (i32, i32, i32, i32),
    pub client: (i32, i32),
    pub dpi: u32,
}

pub fn observe_window(raw: isize) -> Option<WindowObservation> {
    if !is_window(raw) {
        return None;
    }
    let rect = window_rect(raw)?;
    Some(WindowObservation {
        pid: window_pid(raw),
        tid: unsafe { GetWindowThreadProcessId(hwnd(raw), None) },
        owner: owner(raw),
        visible: is_visible(raw),
        iconic: is_minimized(raw),
        style: unsafe { GetWindowLongPtrW(hwnd(raw), GWL_STYLE) },
        exstyle: unsafe { GetWindowLongPtrW(hwnd(raw), GWL_EXSTYLE) },
        rect: (
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        ),
        client: client_size(raw)?,
        dpi: dpi(raw),
    })
}

pub fn log_window(label: &str, raw: isize) {
    if let Some(o) = observe_window(raw) {
        crate::diagnostics::record(format!("window_observe label={label} hwnd={raw} pid={} tid={} owner={} visible={} iconic={} style={} exstyle={} rect={},{},{},{} client={},{} dpi={}",
            o.pid,o.tid,o.owner,o.visible,o.iconic,o.style,o.exstyle,o.rect.0,o.rect.1,o.rect.2,o.rect.3,o.client.0,o.client.1,o.dpi));
    }
}

pub fn focus_observation() -> (isize, u32, u32, isize) {
    unsafe {
        let foreground = GetForegroundWindow();
        let mut pid = 0;
        let tid = GetWindowThreadProcessId(foreground, Some(&mut pid));
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let focus = if tid != 0 && GetGUIThreadInfo(tid, &mut info).is_ok() {
            info.hwndFocus.0 as isize
        } else {
            0
        };
        (foreground.0 as isize, pid, tid, focus)
    }
}

pub fn observe_codex(
    current: isize,
    identity: &mut Option<ProcessIdentity>,
) -> crate::domain::HostObservation {
    use crate::domain::HostObservation;
    if std::env::args_os().any(|arg| arg == "--diagnose-no-codex") {
        return HostObservation::default();
    }
    if let Some(trusted) = *identity {
        let matches = is_window(current) && window_pid(current) == trusted.pid;
        if let Some(observation) = trusted_observation(
            current,
            matches,
            trusted,
            process_identity(trusted.pid),
            is_visible(current),
            is_minimized(current),
        ) {
            return observation;
        }
    }
    let found = find_codex_window(0);
    if found != 0 {
        *identity = process_identity(window_pid(found)).ok();
        if identity.is_some() {
            return HostObservation {
                window: found,
                visible: is_visible(found),
                iconic: is_minimized(found),
                unknown: false,
            };
        }
        return HostObservation {
            unknown: true,
            ..HostObservation::default()
        };
    }
    HostObservation::default()
}

pub fn refresh_codex_window(
    raw: isize,
    identity: Option<ProcessIdentity>,
) -> Option<crate::domain::HostObservation> {
    let identity = identity?;
    (is_window(raw) && window_pid(raw) == identity.pid).then(|| crate::domain::HostObservation {
        window: raw,
        visible: is_visible(raw),
        iconic: is_minimized(raw),
        unknown: false,
    })
}

pub fn host_frame(raw: isize) -> Option<(i32, i32, i32, i32)> {
    let r = frame_bounds(raw)?;
    Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
}

fn trusted_observation(
    current: isize,
    matches: bool,
    trusted: ProcessIdentity,
    observed: windows::core::Result<ProcessIdentity>,
    visible: bool,
    iconic: bool,
) -> Option<crate::domain::HostObservation> {
    let unknown = observed
        .as_ref()
        .is_err_and(|error| error.code().0 != 0x80070057u32 as i32);
    if unknown || (matches && observed.is_ok_and(|now| now == trusted)) {
        Some(crate::domain::HostObservation {
            window: if matches { current } else { 0 },
            visible: matches && visible,
            iconic: matches && iconic,
            unknown,
        })
    } else {
        None
    }
}

pub fn dpi(raw: isize) -> u32 {
    unsafe { GetDpiForWindow(hwnd(raw)).max(96) }
}

pub fn dpi_at(point: (i32, i32)) -> u32 {
    unsafe {
        let monitor = MonitorFromPoint(
            POINT {
                x: point.0,
                y: point.1,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        let (mut x, mut y) = (0, 0);
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_ok() {
            x.max(96)
        } else {
            96
        }
    }
}

pub struct Monitor {
    pub device: String,
    pub area: (i32, i32, i32, i32),
    pub dpi: u32,
}

fn monitor_info(monitor: HMONITOR) -> Option<Monitor> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    unsafe {
        if !GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
            return None;
        }
    }
    let rect = info.monitorInfo.rcWork;
    let end = info
        .szDevice
        .iter()
        .position(|c| *c == 0)
        .unwrap_or(info.szDevice.len());
    let (mut x, mut y) = (96, 96);
    unsafe {
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    Some(Monitor {
        device: String::from_utf16_lossy(&info.szDevice[..end]),
        area: (rect.left, rect.top, rect.right, rect.bottom),
        dpi: x.max(96),
    })
}

pub fn monitor_at(point: (i32, i32)) -> Option<Monitor> {
    unsafe {
        monitor_info(MonitorFromPoint(
            POINT {
                x: point.0,
                y: point.1,
            },
            MONITOR_DEFAULTTONEAREST,
        ))
    }
}

pub fn saved_monitor(device: Option<&str>) -> Option<Monitor> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        param: LPARAM,
    ) -> BOOL {
        if let Some(info) = monitor_info(monitor) {
            (*(param.0 as *mut Vec<Monitor>)).push(info);
        }
        BOOL(1)
    }
    let mut monitors = Vec::<Monitor>::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut monitors as *mut _ as isize),
        );
    }
    monitors
        .into_iter()
        .find(|m| Some(m.device.as_str()) == device)
        .or_else(|| monitor_at(cursor().unwrap_or((0, 0))))
}

pub fn global_position(point: (i32, i32)) -> Option<crate::domain::GlobalPosition> {
    let monitor = monitor_at(point)?;
    Some(crate::domain::GlobalPosition {
        device: monitor.device,
        x_dip: crate::domain::px_to_dip(point.0 - monitor.area.0, monitor.dpi),
        y_dip: crate::domain::px_to_dip(point.1 - monitor.area.1, monitor.dpi),
    })
}

pub fn is_visible(raw: isize) -> bool {
    raw != 0 && unsafe { IsWindowVisible(hwnd(raw)).as_bool() }
}

pub fn is_minimized(raw: isize) -> bool {
    raw == 0 || unsafe { IsIconic(hwnd(raw)).as_bool() }
}

const OVERLAY_SUBCLASS: usize = 0x43424447;

unsafe extern "system" fn overlay_proc(
    window: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_NCACTIVATE if GetWindowLongPtrW(window, GWL_STYLE) & WS_CHILD.0 as isize == 0 => {
            crate::diagnostics::record(format!(
                "overlay_message hwnd={} stage=ncactivate code={}",
                window.0 as isize, w.0
            ));
            // Preserve Tao's active/inactive bookkeeping and normal deactivation,
            // but do not let DefWindowProc paint a frame around transparent CSS.
            return DefSubclassProc(window, msg, w, LPARAM(-1));
        }
        WM_MOUSEACTIVATE | WM_POINTERACTIVATE => {
            let code = if msg == WM_MOUSEACTIVATE {
                MA_NOACTIVATE as u32
            } else {
                PA_NOACTIVATE
            };
            crate::diagnostics::record(format!(
                "overlay_message hwnd={} stage=mouseactivate code={code}",
                window.0 as isize
            ));
            return LRESULT(code as isize);
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(window, Some(overlay_proc), id);
        }
        _ => {}
    }
    DefSubclassProc(window, msg, w, l)
}

fn guard_activation(raw: isize) -> windows::core::Result<()> {
    if !unsafe { SetWindowSubclass(hwnd(raw), Some(overlay_proc), OVERLAY_SUBCLASS, 0).as_bool() } {
        return Err(windows::core::Error::from_win32());
    }
    Ok(())
}

// Install after ready as well: WebView's child HWNDs may not exist at construction.
pub fn guard_webview_children(raw: isize) -> windows::core::Result<()> {
    unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> BOOL {
        (*(data.0 as *mut Vec<isize>)).push(window.0 as isize);
        BOOL(1)
    }
    let mut children = Vec::<isize>::new();
    unsafe {
        let _ = EnumChildWindows(
            Some(hwnd(raw)),
            Some(collect),
            LPARAM(&mut children as *mut _ as isize),
        );
    }
    for child in children {
        // SetWindowSubclass is deliberately limited to our own UI thread/process.
        if window_pid(child) == std::process::id()
            && unsafe { GetWindowThreadProcessId(hwnd(child), None) }
                == unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }
        {
            guard_activation(child)?;
        }
    }
    Ok(())
}

pub fn make_nonactivating(raw: isize) -> windows::core::Result<()> {
    guard_activation(raw)?;
    unsafe {
        // Tao hides the nonclient layout but retains WS_CAPTION (including
        // WS_BORDER). DefWindowProc can still paint it on mouse activation.
        let frames =
            WS_CAPTION.0 | WS_THICKFRAME.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0;
        let style = GetWindowLongPtrW(hwnd(raw), GWL_STYLE);
        SetWindowLongPtrW(
            hwnd(raw),
            GWL_STYLE,
            (style & !(frames as isize)) | WS_POPUP.0 as isize,
        );
        let edges = WS_EX_WINDOWEDGE.0
            | WS_EX_CLIENTEDGE.0
            | WS_EX_DLGMODALFRAME.0
            | WS_EX_STATICEDGE.0
            | WS_EX_APPWINDOW.0;
        let exstyle = GetWindowLongPtrW(hwnd(raw), GWL_EXSTYLE);
        SetWindowLongPtrW(
            hwnd(raw),
            GWL_EXSTYLE,
            (exstyle & !(edges as isize))
                | WS_EX_TOOLWINDOW.0 as isize
                | WS_EX_NOACTIVATE.0 as isize,
        );
        SetWindowPos(
            hwnd(raw),
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE,
        )?;
        if GetWindowLongPtrW(hwnd(raw), GWL_STYLE) & frames as isize != 0
            || GetWindowLongPtrW(hwnd(raw), GWL_EXSTYLE) & edges as isize != 0
        {
            return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                0x80004005u32 as i32,
            )));
        }
        // The browser menu can activate the HWND; an overlay has no native focus frame.
        let border: u32 = 0xfffffffe;
        let policy = DWMNCRP_DISABLED;
        let _ = DwmSetWindowAttribute(
            hwnd(raw),
            DWMWA_BORDER_COLOR,
            &border as *const _ as _,
            std::mem::size_of_val(&border) as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd(raw),
            DWMWA_NCRENDERING_POLICY,
            &policy as *const _ as _,
            std::mem::size_of_val(&policy) as u32,
        );
    }
    Ok(())
}

pub fn is_window(raw: isize) -> bool {
    raw != 0 && unsafe { IsWindow(Some(hwnd(raw))).as_bool() }
}

pub fn bind_owner(raw: isize, owner: isize) {
    unsafe {
        if GetWindow(hwnd(raw), GW_OWNER)
            .ok()
            .map_or(0, |current| current.0 as isize)
            != owner
        {
            SetWindowLongPtrW(hwnd(raw), GWLP_HWNDPARENT, owner);
        }
    }
}

pub fn owner(raw: isize) -> isize {
    unsafe {
        GetWindow(hwnd(raw), GW_OWNER)
            .ok()
            .map_or(0, |current| current.0 as isize)
    }
}

pub fn is_topmost(raw: isize) -> bool {
    unsafe { GetWindowLongPtrW(hwnd(raw), GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0 }
}

pub fn round_capsule(raw: isize, width: i32, height: i32) {
    // GDI region coordinates are physical pixels. Windows takes ownership on success.
    unsafe {
        if crate::diagnostics::no_native_region() {
            let cleared = SetWindowRgn(hwnd(raw), None, true) != 0;
            crate::diagnostics::record(format!(
                "capsule_region cleared={cleared} size={width}x{height}"
            ));
            return;
        }
        let curve = crate::domain::native_capsule_curve(height);
        let applied = round_surface(raw, width, height, curve);
        crate::diagnostics::record(format!(
            "capsule_region applied={applied} size={width}x{height}"
        ));
    }
}

pub fn round_surface(raw: isize, width: i32, height: i32, curve: i32) -> bool {
    unsafe {
        // GDI excludes the bottom/right endpoints. Keep the guard outside the
        // visible CSS arc, rather than clipping its antialiased coverage.
        let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, curve, curve);
        let applied = SetWindowRgn(hwnd(raw), Some(region), true) != 0;
        if !applied {
            let _ = DeleteObject(HGDIOBJ(region.0));
        }
        applied
    }
}

#[test]
fn rounded_regions_preserve_css_edges_with_browser_pixel_rounding() {
    use windows::core::w;
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, GetWindowRgn, PtInRegion};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE,
    };
    let _guard = WINDOW_TEST_LOCK.lock().unwrap();
    unsafe {
        let window = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("region test"),
            WS_POPUP,
            0,
            0,
            100,
            100,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        for dpi in [96, 120, 144, 168, 192, 240, 288] {
            let scale = dpi as f64 / 96.0;
            for (dw, dh, card) in [
                (28.8, 28.8, false),
                (30.0, 30.0, false),
                (72.0, 34.0, false),
                (340.0, 300.0, true),
                (440.0, 560.0, true),
            ] {
                let w = crate::domain::dip_to_px(dw, dpi);
                let h = crate::domain::dip_to_px(dh, dpi);
                if card {
                    round_surface(window.0 as isize, w, h, crate::domain::dip_to_px(14.0, dpi));
                } else {
                    round_capsule(window.0 as isize, w, h);
                }
                let region = CreateRectRgn(0, 0, 0, 0);
                assert_ne!(GetWindowRgn(window, region).0, 0);
                for excess in [0.0, 1.0, 2.0] {
                    let pad = 2.0 * scale;
                    let right = w as f64 + excess - pad;
                    let bottom = h as f64 + excess - pad;
                    let radius = if card {
                        14.0 * scale
                    } else {
                        ((right - pad).min(bottom - pad)) / 2.0
                    };
                    for y in 0..h {
                        for x in 0..w {
                            let px = x as f64 + 0.5;
                            let py = y as f64 + 0.5;
                            let cx = px.clamp(pad + radius, right - radius);
                            let cy = py.clamp(pad + radius, bottom - radius);
                            let coverage =
                                (radius + 0.5 - (px - cx).hypot(py - cy)).clamp(0.0, 1.0);
                            if coverage > 0.02 {
                                assert!(PtInRegion(region,x,y).as_bool(), "clipped edge dpi={dpi} size={w}x{h} excess={excess} pixel={x},{y}");
                            }
                        }
                    }
                }
                let _ = DeleteObject(HGDIOBJ(region.0));
            }
        }
        DestroyWindow(window).unwrap();
    }
}

pub fn move_only(raw: isize, x: i32, y: i32) {
    unsafe {
        let _ = SetWindowPos(
            hwnd(raw),
            Some(HWND_TOP),
            x,
            y,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE | SWP_NOCOPYBITS,
        );
    }
}

pub fn show(raw: isize) {
    unsafe {
        let _ = ShowWindow(hwnd(raw), SW_SHOWNOACTIVATE);
    }
    crate::diagnostics::record(format!(
        "native_show hwnd={raw} visible={}",
        is_visible(raw)
    ));
}

// All visibility and z-order changes use Win32 on the UI thread. Tauri's
// cached visible flag stays false for these nonactivating windows, so its
// flag-changing APIs would otherwise reapply SW_HIDE during a mode switch.
pub fn set_topmost(raw: isize, enabled: bool) -> bool {
    let result = unsafe {
        SetWindowPos(
            hwnd(raw),
            Some(if enabled {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            }),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOCOPYBITS,
        )
    };
    let observed = is_topmost(raw);
    if result.is_err() || observed != enabled {
        crate::diagnostics::record(format!(
            "native_topmost_failed hwnd={raw} desired={enabled} observed={observed} visible={} owner={} style={} window_style={} thread={}/{} code={}",
            is_visible(raw), owner(raw), unsafe { GetWindowLongPtrW(hwnd(raw), GWL_EXSTYLE) },
            unsafe { GetWindowLongPtrW(hwnd(raw), windows::Win32::UI::WindowsAndMessaging::GWL_STYLE) },
            unsafe { windows::Win32::System::Threading::GetCurrentThreadId() },
            unsafe { GetWindowThreadProcessId(hwnd(raw), None) },
            result.as_ref().err().map(|error| error.code().0).unwrap_or(0)
        ));
    }
    result.is_ok() && observed == enabled
}

pub fn raise(raw: isize) -> bool {
    unsafe {
        SetWindowPos(
            hwnd(raw),
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        )
        .is_ok()
    }
}
pub fn hide(raw: isize) {
    unsafe {
        let _ = ShowWindow(hwnd(raw), SW_HIDE);
    }
}

pub fn client_size(raw: isize) -> Option<(i32, i32)> {
    let mut rect = RECT::default();
    unsafe { GetClientRect(hwnd(raw), &mut rect).ok()? };
    Some((rect.right - rect.left, rect.bottom - rect.top))
}

pub fn cursor_in_window(raw: isize) -> bool {
    let (Some((x, y)), Some(rect)) = (cursor(), window_rect(raw)) else {
        return false;
    };
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

pub fn cursor_in_rect(x: i32, y: i32, width: i32, height: i32) -> bool {
    cursor().is_some_and(|(cx, cy)| cx >= x && cx < x + width && cy >= y && cy < y + height)
}

pub fn window_rect(raw: isize) -> Option<RECT> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd(raw), &mut rect).ok()? };
    Some(rect)
}

pub fn position(raw: isize) -> Option<(i32, i32)> {
    let rect = window_rect(raw)?;
    Some((rect.left, rect.top))
}

pub fn cursor() -> Option<(i32, i32)> {
    let mut point = POINT::default();
    unsafe {
        GetCursorPos(&mut point).ok()?;
    }
    Some((point.x, point.y))
}

pub fn clamp_to_work_area(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    cursor: (i32, i32),
) -> (i32, i32) {
    unsafe {
        let monitor = MonitorFromPoint(
            POINT {
                x: cursor.0,
                y: cursor.1,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            return crate::domain::clamp_to_work_area(
                (x, y),
                (width, height),
                (
                    info.rcWork.left,
                    info.rcWork.top,
                    info.rcWork.right,
                    info.rcWork.bottom,
                ),
            );
        }
    }
    (x, y)
}

pub fn left_mouse_down() -> bool {
    unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 }
}

fn frame_bounds(raw: isize) -> Option<RECT> {
    let mut rect = RECT::default();
    unsafe {
        if DwmGetWindowAttribute(
            hwnd(raw),
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut _ as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
        {
            return Some(rect);
        }
        GetWindowRect(hwnd(raw), &mut rect).ok()?;
    }
    Some(rect)
}

fn is_codex_process(pid: u32) -> bool {
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
    else {
        return false;
    };
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    let result = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    };
    unsafe {
        let _ = CloseHandle(process);
    }
    if result.is_err() {
        return false;
    }
    let path = String::from_utf16_lossy(&buffer[..length as usize]);
    let name = Path::new(&path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    name.eq_ignore_ascii_case("Codex")
        || (name.eq_ignore_ascii_case("ChatGPT")
            && (path.contains("OpenAI.Codex_") || path.contains("\\OpenAI\\Codex\\")))
}

unsafe extern "system" fn enumerate(hwnd: HWND, param: LPARAM) -> BOOL {
    let found = &mut *(param.0 as *mut Vec<isize>);
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW.0 as isize != 0 {
        return BOOL(1);
    }
    if GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| owner.0 as isize != 0) {
        return BOOL(1);
    }
    // CLI/app-server codex.exe is not the Electron desktop main window.
    let mut class = [0u16; 128];
    let length = GetClassNameW(hwnd, &mut class) as usize;
    if String::from_utf16_lossy(&class[..length]) != "Chrome_WidgetWin_1" {
        return BOOL(1);
    }
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 || pid == std::process::id() || !is_codex_process(pid) {
        return BOOL(1);
    }
    let Some(rect) = frame_bounds(hwnd.0 as isize) else {
        return BOOL(1);
    };
    if IsIconic(hwnd).as_bool() || (rect.right - rect.left >= 280 && rect.bottom - rect.top >= 200)
    {
        found.push(hwnd.0 as isize);
    }
    BOOL(1)
}

pub fn find_codex_window(current: isize) -> isize {
    if std::env::args_os().any(|argument| argument == "--diagnose-no-codex") {
        return 0;
    }
    let mut found = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enumerate), LPARAM(&mut found as *mut _ as isize));
    }
    let foreground = unsafe { GetForegroundWindow().0 as isize };
    if found.contains(&foreground) {
        foreground
    } else if found.contains(&current) {
        current
    } else {
        found.first().copied().unwrap_or(0)
    }
}

fn is_sidebar_container(frame: RECT, scale: f64, rect: uiautomation::types::Rect) -> bool {
    let left = rect.get_left() as f64;
    let right = rect.get_right() as f64;
    let bottom = rect.get_bottom() as f64;
    let width = right - left;
    (left - frame.left as f64).abs() <= 8.0 * scale
        && width >= 200.0 * scale
        && right <= frame.right as f64 - 260.0 * scale
        && bottom >= frame.bottom as f64 - 8.0 * scale
        && bottom <= frame.bottom as f64 + 4.0 * scale
}

#[derive(Clone, Copy)]
struct AvatarAnchorSnapshot {
    frame: RECT,
    avatar: uiautomation::types::Rect,
    point: (i32, i32),
    dpi: u32,
}

impl AvatarAnchorSnapshot {
    fn during_empty_column(
        self,
        frame: RECT,
        avatar: uiautomation::types::Rect,
        column: uiautomation::types::Rect,
        offscreen: bool,
    ) -> Option<(i32, i32)> {
        let bounds = |rect: uiautomation::types::Rect| {
            (
                rect.get_left(),
                rect.get_top(),
                rect.get_right(),
                rect.get_bottom(),
            )
        };
        (!offscreen
            && bounds(column) == (0, 0, 0, 0)
            && bounds(avatar) == bounds(self.avatar)
            && (frame.left, frame.top, frame.right, frame.bottom)
                == (
                    self.frame.left,
                    self.frame.top,
                    self.frame.right,
                    self.frame.bottom,
                ))
            .then_some(self.point)
    }
}

pub struct AnchorProbe {
    cached: Option<UIElement>,
    owner: isize,
    avatar: Option<UIElement>,
    column: Option<UIElement>,
    last_avatar_anchor: Option<AvatarAnchorSnapshot>,
    pub navigation: Option<crate::domain::Rect>,
    pub sidebar: Option<crate::domain::Rect>,
}

impl AnchorProbe {
    pub fn avatar_diameter(&self) -> Option<f64> {
        let snapshot = self.last_avatar_anchor?;
        let rect = snapshot.avatar;
        Some(crate::domain::px_to_dip(
            profile_capsule_size(rect, snapshot.dpi),
            snapshot.dpi,
        ))
    }
    pub fn has_avatar(&self) -> bool {
        self.avatar.is_some()
    }
    pub fn new() -> Self {
        Self {
            cached: None,
            owner: 0,
            avatar: None,
            column: None,
            last_avatar_anchor: None,
            navigation: None,
            sidebar: None,
        }
    }

    pub fn read_cached(&mut self, automation: &UIAutomation, owner: isize) -> Option<(i32, i32)> {
        if self.owner != owner {
            self.owner = owner;
            self.cached = None;
            self.avatar = None;
            self.column = None;
            self.last_avatar_anchor = None;
            self.navigation = None;
            self.sidebar = None;
        }
        let frame = frame_bounds(owner)?;
        let scale = dpi(owner) as f64 / 96.0;
        if let (Some(avatar), Some(column)) = (&self.avatar, &self.column) {
            self.sidebar = self
                .cached
                .as_ref()
                .and_then(|element| element.get_bounding_rectangle().ok())
                .filter(|rect| is_sidebar_container(frame, scale, *rect))
                .map(|rect| {
                    (
                        rect.get_left(),
                        rect.get_top(),
                        rect.get_right() - rect.get_left(),
                        rect.get_bottom() - rect.get_top(),
                    )
                });
            let avatar_rect = avatar.get_bounding_rectangle().ok()?;
            let column_rect = column.get_bounding_rectangle().ok()?;
            let offscreen = avatar.is_offscreen().unwrap_or(true);
            // Image viewing can zero the column bounds while the verified avatar
            // and host bounds remain unchanged. Keep only that exact prior point.
            if let Some(point) = self.last_avatar_anchor.and_then(|snapshot| {
                snapshot.during_empty_column(frame, avatar_rect, column_rect, offscreen)
            }) {
                return Some(point);
            }
            if offscreen || !is_avatar_column(frame, scale, avatar_rect, column_rect) {
                // The wide sidebar cache is geometry-only in avatar mode; do
                // not turn it into the legacy avatar anchor after invalidation.
                self.cached = None;
                self.avatar = None;
                self.column = None;
                self.last_avatar_anchor = None;
                self.navigation = None;
                self.sidebar = None;
                return None;
            }
            self.navigation = Some((
                column_rect.get_left(),
                column_rect.get_top(),
                column_rect.get_right() - column_rect.get_left(),
                column_rect.get_bottom() - column_rect.get_top(),
            ));
            // The rail update action becomes a progress bar while downloading
            // or installing, and its accessible name includes the percentage.
            let update = (|| {
                let button = automation
                    .create_property_condition(
                        UIProperty::ControlType,
                        (ControlType::Button as i32).into(),
                        None,
                    )
                    .ok()?;
                let progress = automation
                    .create_property_condition(
                        UIProperty::ControlType,
                        (ControlType::ProgressBar as i32).into(),
                        None,
                    )
                    .ok()?;
                let condition = automation.create_or_condition(button, progress).ok()?;
                column
                    .find_all(TreeScope::Descendants, &condition)
                    .ok()?
                    .into_iter()
                    .find_map(|element| {
                        if element.is_offscreen().unwrap_or(true) {
                            return None;
                        }
                        let state = update_control_state(
                            &element.get_name().ok()?,
                            element.get_control_type().ok()?,
                        )?;
                        let rect = element.get_bounding_rectangle().ok()?;
                        (rect.get_left() >= column_rect.get_left()
                            && rect.get_right() <= column_rect.get_right()
                            && rect.get_bottom() <= avatar_rect.get_top()
                            && rect.get_top() >= column_rect.get_top())
                        .then_some((rect, state))
                    })
            })();
            let point = if is_wide_profile_button(avatar_rect, scale) {
                footer_profile_anchor(avatar_rect, dpi(owner))
            } else {
                profile_anchor_with_update(avatar_rect, update.map(|u| u.0), dpi(owner))
            };
            if self.last_avatar_anchor.map(|s| s.point) != Some(point) {
                crate::diagnostics::record(format!(
                    "anchor_layout source=avatar target=({},{}) update_visible={} state={}",
                    point.0,
                    point.1,
                    update.is_some(),
                    update.map_or("none", |u| u.1)
                ));
            }
            self.last_avatar_anchor = Some(AvatarAnchorSnapshot {
                frame,
                avatar: avatar_rect,
                point,
                dpi: dpi(owner),
            });
            return Some(point);
        }
        let rect = self.cached.as_ref()?.get_bounding_rectangle().ok()?;
        let valid = is_sidebar_container(frame, scale, rect);
        if !valid {
            self.cached = None;
            return None;
        }
        Some(legacy_anchor_point(rect, scale))
    }

    pub fn discover(&mut self, automation: &UIAutomation, owner: isize) -> Option<(i32, i32)> {
        self.owner = owner;
        self.cached = None;
        self.avatar = None;
        self.column = None;
        self.last_avatar_anchor = None;
        self.navigation = None;
        self.sidebar = None;
        if let Some((avatar, column, sidebar)) = avatar_anchor(automation, owner) {
            self.cached = sidebar;
            self.avatar = Some(avatar);
            self.column = Some(column);
            return self.read_cached(automation, owner);
        }
        let (element, point) = voice_anchor(automation, owner)?;
        self.cached = Some(element);
        Some(point)
    }
}

fn update_control_state(name: &str, kind: ControlType) -> Option<&'static str> {
    let name = name.trim();
    if kind == ControlType::Button {
        return ["有可用更新", "Update available", "Updates available"]
            .iter()
            .any(|label| name.eq_ignore_ascii_case(label))
            .then_some("ready");
    }
    if kind != ControlType::ProgressBar {
        return None;
    }
    let name = name.to_ascii_lowercase();
    if matches!(name.as_str(), "正在安装" | "installing") {
        return Some("installing");
    }
    if matches!(name.as_str(), "正在下载" | "downloading") {
        return Some("downloading");
    }
    let progress = name
        .strip_prefix("正在下载 ")
        .or_else(|| name.strip_prefix("downloading "))?
        .strip_suffix('%')?;
    (!progress.is_empty()
        && progress.chars().all(|c| c.is_ascii_digit())
        && progress.parse::<u8>().is_ok_and(|p| p <= 100))
    .then_some("downloading")
}

fn profile_capsule_size(rect: uiautomation::types::Rect, dpi: u32) -> i32 {
    let circle = if is_wide_profile_button(rect, f64::from(dpi) / 96.0) {
        // The wide account button is an anchor only. Keep the classic circle size.
        crate::domain::dip_to_px(24.0, dpi)
    } else {
        let edge = (rect.get_right() - rect.get_left()).min(rect.get_bottom() - rect.get_top());
        (f64::from(edge) * 2.0 / 3.0).round() as i32
    };
    circle + 2 * crate::domain::dip_to_px(2.0, dpi)
}

fn is_wide_profile_button(rect: uiautomation::types::Rect, scale: f64) -> bool {
    f64::from(rect.get_right() - rect.get_left()) > 100.0 * scale
}

fn footer_profile_anchor(rect: uiautomation::types::Rect, dpi: u32) -> (i32, i32) {
    let size = profile_capsule_size(rect, dpi);
    let center_y = rect.get_top() + (rect.get_bottom() - rect.get_top()) / 2;
    // Existing placement treats the anchor as a point below the capsule.
    (
        rect.get_right() - (size - size / 2),
        center_y + size - size / 2 + crate::domain::dip_to_px(10.0, dpi),
    )
}

fn profile_anchor_point(rect: uiautomation::types::Rect, _dpi: u32) -> (i32, i32) {
    (
        rect.get_left() + (rect.get_right() - rect.get_left()) / 2,
        rect.get_top(),
    )
}

fn profile_anchor_with_update(
    avatar: uiautomation::types::Rect,
    update: Option<uiautomation::types::Rect>,
    dpi: u32,
) -> (i32, i32) {
    let mut point = profile_anchor_point(avatar, dpi);
    if let Some(update) = update {
        let gap = (avatar.get_top() - update.get_bottom()).clamp(
            crate::domain::dip_to_px(6.0, dpi),
            crate::domain::dip_to_px(20.0, dpi),
        );
        point.1 = update.get_top() - gap + crate::domain::dip_to_px(12.0, dpi);
    }
    point
}

fn is_avatar_column(
    frame: RECT,
    scale: f64,
    avatar: uiautomation::types::Rect,
    column: uiautomation::types::Rect,
) -> bool {
    let width = column.get_right() - column.get_left();
    (column.get_left() - frame.left).abs() as f64 <= 8.0 * scale
        && ((48.0 * scale..=100.0 * scale).contains(&f64::from(width))
            || (is_wide_profile_button(avatar, scale)
                && is_sidebar_container(frame, scale, column)
                && f64::from(column.get_bottom() - column.get_top()) <= 72.0 * scale))
        && column.get_bottom() as f64 >= frame.bottom as f64 - 12.0 * scale
        && avatar.get_left() >= column.get_left()
        && avatar.get_right() <= column.get_right()
        && avatar.get_top() > column.get_top()
        && avatar.get_bottom() <= column.get_bottom()
        && (avatar.get_bottom() - avatar.get_top()) as f64 >= 24.0 * scale
        && (avatar.get_bottom() - avatar.get_top()) as f64 <= 64.0 * scale
}

fn avatar_anchor(
    automation: &UIAutomation,
    owner: isize,
) -> Option<(UIElement, UIElement, Option<UIElement>)> {
    let frame = frame_bounds(owner)?;
    let scale = dpi(owner) as f64 / 96.0;
    let root = automation.element_from_handle(Handle::from(owner)).ok()?;
    let walker = automation.get_raw_view_walker().ok()?;
    for name in [
        "打开个人资料菜单",
        "Open profile menu",
        "Open personal profile menu",
    ] {
        let condition = automation
            .create_property_condition(
                UIProperty::Name,
                name.into(),
                Some(PropertyConditionFlags::IgnoreCase),
            )
            .ok()?;
        for avatar in root.find_all(TreeScope::Descendants, &condition).ok()? {
            if avatar.is_offscreen().unwrap_or(true)
                || avatar.get_control_type().ok() != Some(ControlType::Button)
            {
                continue;
            }
            let avatar_rect = avatar.get_bounding_rectangle().ok()?;
            let mut parent = avatar.clone();
            let mut column = None;
            for _ in 0..8 {
                parent = match walker.get_parent(&parent) {
                    Ok(parent) => parent,
                    Err(_) => break,
                };
                if parent
                    .get_bounding_rectangle()
                    .is_ok_and(|rect| is_avatar_column(frame, scale, avatar_rect, rect))
                {
                    column.get_or_insert_with(|| parent.clone());
                }
                if column.is_some()
                    && parent.get_bounding_rectangle().is_ok_and(|rect| {
                        is_sidebar_container(frame, scale, rect)
                            && !is_avatar_column(frame, scale, avatar_rect, rect)
                    })
                {
                    return Some((avatar, column.unwrap(), Some(parent)));
                }
            }
            if let Some(column) = column {
                return Some((avatar, column, None));
            }
        }
    }
    None
}

fn legacy_anchor_point(rect: uiautomation::types::Rect, scale: f64) -> (i32, i32) {
    (
        rect.get_right() - (23.0 * scale).round() as i32,
        rect.get_bottom() + (3.0 * scale).round() as i32,
    )
}

fn voice_anchor(automation: &UIAutomation, owner: isize) -> Option<(UIElement, (i32, i32))> {
    let frame = frame_bounds(owner)?;
    let scale = dpi(owner) as f64 / 96.0;
    let root = automation.element_from_handle(Handle::from(owner)).ok()?;
    let chinese = automation
        .create_property_condition(
            UIProperty::Name,
            "语音".into(),
            Some(PropertyConditionFlags::All),
        )
        .ok()?;
    let english = automation
        .create_property_condition(
            UIProperty::Name,
            "voice".into(),
            Some(PropertyConditionFlags::All),
        )
        .ok()?;
    let condition = automation.create_or_condition(chinese, english).ok()?;
    let walker = automation.get_raw_view_walker().ok()?;
    let controls = root.find_all(TreeScope::Descendants, &condition).ok()?;
    for control in controls {
        let Ok(process_id) = control.get_process_id() else {
            continue;
        };
        if process_id == std::process::id() {
            continue;
        }
        let Ok(name) = control.get_name() else {
            continue;
        };
        if !name.contains("语音") && !name.to_ascii_lowercase().contains("voice") {
            continue;
        }
        let mut parent = control;
        let mut anchor = None;
        for _ in 0..8 {
            if let Ok(rect) = parent.get_bounding_rectangle() {
                if is_sidebar_container(frame, scale, rect) {
                    anchor = Some((parent.clone(), legacy_anchor_point(rect, scale)));
                }
            }
            let Ok(next) = walker.get_parent(&parent) else {
                break;
            };
            parent = next;
        }
        if anchor.is_some() {
            return anchor;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn avatar_circle_size_follows_host_zoom_without_using_the_whole_hit_target() {
        for (dpi, hit_size, circle_size) in
            [(96, 36, 24), (120, 45, 30), (144, 72, 48), (192, 72, 48)]
        {
            let avatar = uiautomation::types::Rect::new(100, 900, 100 + hit_size, 900 + hit_size);
            let point = profile_anchor_point(avatar, dpi);
            let mut probe = AnchorProbe::new();
            probe.last_avatar_anchor = Some(AvatarAnchorSnapshot {
                frame: RECT::default(),
                avatar,
                point,
                dpi,
            });
            let diameter = probe.avatar_diameter().unwrap();
            let rect = crate::domain::avatar_capsule_frame(
                &crate::domain::Settings::default(),
                Some(point),
                dpi,
                diameter,
            )
            .unwrap();
            assert_eq!(rect.2 - 2 * crate::domain::dip_to_px(2.0, dpi), circle_size);
            assert!(
                (rect.0 as f64 + rect.2 as f64 / 2.0 - (100.0 + hit_size as f64 / 2.0)).abs()
                    <= 1.0
            );
        }
    }
    #[test]
    fn update_anchor_preserves_the_gap_above_update_at_supported_scales() {
        use uiautomation::types::Rect;
        for dpi in [96, 120, 144] {
            let px = |v| crate::domain::dip_to_px(v, dpi);
            let avatar = Rect::new(px(16.0), px(900.0), px(52.0), px(936.0));
            let update = Rect::new(px(16.0), px(856.0), px(52.0), px(892.0));
            let point = profile_anchor_with_update(avatar, Some(update), dpi);
            assert_eq!(update.get_top() - (point.1 - px(12.0)), px(8.0));
            assert_eq!(
                profile_anchor_with_update(avatar, None, dpi),
                profile_anchor_point(avatar, dpi)
            );
        }
    }
    #[test]
    fn late_update_moves_default_capsule_clear_and_removal_restores_avatar_position() {
        use uiautomation::types::Rect;
        for dpi in [96, 120, 144, 168, 192] {
            let px = |v| crate::domain::dip_to_px(v, dpi);
            let avatar = Rect::new(px(16.0), px(900.0), px(52.0), px(936.0));
            let update = Rect::new(px(16.0), px(856.0), px(52.0), px(892.0));
            let settings = crate::domain::Settings::default();
            let size = 28.0;
            let frame = |update| {
                crate::domain::avatar_capsule_frame(
                    &settings,
                    Some(profile_anchor_with_update(avatar, update, dpi)),
                    dpi,
                    size,
                )
                .unwrap()
            };
            let original = frame(None);
            assert!(original.1 < update.get_bottom() && original.1 + original.3 > update.get_top());
            let moved = frame(Some(update));
            assert!(moved.1 + moved.3 < update.get_top(), "dpi={dpi}");
            for (name, kind) in [
                ("正在下载", ControlType::ProgressBar),
                ("正在下载 0%", ControlType::ProgressBar),
                ("正在下载 37%", ControlType::ProgressBar),
                ("Downloading 100%", ControlType::ProgressBar),
                ("正在安装", ControlType::ProgressBar),
                ("有可用更新", ControlType::Button),
            ] {
                let detected = update_control_state(name, kind).map(|_| update);
                assert_eq!(frame(detected), moved, "dpi={dpi} state={name}");
            }
            assert_eq!(frame(None), original);
        }
    }
    #[test]
    fn odd_avatar_width_does_not_bias_the_badge_to_the_left_at_125_percent() {
        let point = profile_anchor_point(uiautomation::types::Rect::new(86, 1126, 131, 1171), 120);
        let frame = crate::domain::capsule_frame(
            &crate::domain::Settings::default(),
            Some(point),
            120,
            None,
        )
        .unwrap();
        let rendered_center = frame.0 as f64 + frame.2 as f64 / 2.0;
        assert!((rendered_center - 108.5).abs() <= 0.5);
    }

    #[test]
    fn avatar_and_css_centers_agree_at_fractional_dpi() {
        let point = profile_anchor_point(uiautomation::types::Rect::new(86, 1126, 149, 1189), 168);
        let frame = crate::domain::capsule_frame(
            &crate::domain::Settings::default(),
            Some(point),
            168,
            None,
        )
        .unwrap();
        assert!((frame.0 as f64 + frame.2 as f64 / 2.0 - 117.5).abs() <= 0.5);
    }
    #[test]
    fn avatar_navigation_uses_real_column_and_rejects_chat_list_and_root() {
        let frame = RECT {
            left: 393,
            top: 144,
            right: 2055,
            bottom: 1233,
        };
        let avatar = uiautomation::types::Rect::new(403, 1179, 448, 1224);
        assert!(is_avatar_column(
            frame,
            1.25,
            avatar,
            uiautomation::types::Rect::new(393, 199, 458, 1229)
        ));
        for rect in [
            uiautomation::types::Rect::new(393, 199, 818, 1229),
            uiautomation::types::Rect::new(393, 144, 2055, 1233),
        ] {
            assert!(!is_avatar_column(frame, 1.25, avatar, rect));
        }
    }

    #[test]
    fn wide_profile_footer_anchors_at_the_right_edge_of_the_account_button() {
        use uiautomation::types::Rect;
        let frame = RECT {
            left: 68,
            top: 140,
            right: 1500,
            bottom: 1260,
        };
        let profile = Rect::new(78, 1211, 293, 1252);
        let footer = Rect::new(68, 1202, 368, 1260);
        let sidebar = Rect::new(68, 140, 368, 1260);
        assert!(is_avatar_column(frame, 1.25, profile, footer));
        assert!(!is_avatar_column(frame, 1.25, profile, sidebar));
        let rect = crate::domain::avatar_capsule_frame(
            &crate::domain::Settings::default(),
            Some(footer_profile_anchor(profile, 120)),
            120,
            crate::domain::px_to_dip(profile_capsule_size(profile, 120), 120),
        )
        .unwrap();
        assert_eq!(rect, (257, 1213, 36, 36));
        let classic_avatar = Rect::new(78, 1209, 123, 1254);
        assert_eq!(
            profile_capsule_size(profile, 120),
            profile_capsule_size(classic_avatar, 120)
        );
    }

    #[test]
    fn update_controls_cover_download_progress_installation_and_ready_states() {
        for (name, kind, expected) in [
            ("有可用更新", ControlType::Button, "ready"),
            ("Update available", ControlType::Button, "ready"),
            ("Updates available", ControlType::Button, "ready"),
            ("正在下载", ControlType::ProgressBar, "downloading"),
            ("正在下载 0%", ControlType::ProgressBar, "downloading"),
            ("正在下载 37%", ControlType::ProgressBar, "downloading"),
            ("正在下载 100%", ControlType::ProgressBar, "downloading"),
            ("Downloading", ControlType::ProgressBar, "downloading"),
            ("Downloading 37%", ControlType::ProgressBar, "downloading"),
            ("正在安装", ControlType::ProgressBar, "installing"),
            ("Installing", ControlType::ProgressBar, "installing"),
        ] {
            assert_eq!(update_control_state(name, kind), Some(expected), "{name}");
        }
        for (name, kind) in [
            ("有可用更新", ControlType::Text),
            ("Downloading 37%", ControlType::Button),
            ("Downloading report.pdf", ControlType::ProgressBar),
            ("Downloading 101%", ControlType::ProgressBar),
            ("Downloading -1%", ControlType::ProgressBar),
            ("正在下载文件", ControlType::ProgressBar),
            ("上传 37%", ControlType::ProgressBar),
        ] {
            assert_eq!(update_control_state(name, kind), None, "{name}");
        }
    }

    #[test]
    fn empty_column_retains_only_the_same_verified_avatar_and_host() {
        let frame = RECT {
            left: 100,
            top: 50,
            right: 1700,
            bottom: 1080,
        };
        let avatar = uiautomation::types::Rect::new(111, 1007, 156, 1052);
        let empty = uiautomation::types::Rect::new(0, 0, 0, 0);
        let snapshot = AvatarAnchorSnapshot {
            frame,
            avatar,
            point: (134, 1007),
            dpi: 120,
        };
        assert_eq!(
            snapshot.during_empty_column(frame, avatar, empty, false),
            Some(snapshot.point)
        );
        assert_eq!(
            snapshot.during_empty_column(frame, avatar, empty, true),
            None
        );
        assert_eq!(
            snapshot.during_empty_column(RECT { left: 101, ..frame }, avatar, empty, false),
            None
        );
        assert_eq!(
            snapshot.during_empty_column(
                RECT {
                    bottom: 1081,
                    ..frame
                },
                avatar,
                empty,
                false
            ),
            None
        );
        assert_eq!(
            snapshot.during_empty_column(
                frame,
                uiautomation::types::Rect::new(112, 1007, 157, 1052),
                empty,
                false
            ),
            None
        );
        assert_eq!(
            snapshot.during_empty_column(
                frame,
                avatar,
                uiautomation::types::Rect::new(100, 50, 165, 1080),
                false
            ),
            None
        );
    }

    #[test]
    #[ignore = "requires the user's interactive desktop and running unified client"]
    fn live_unified_anchor_discovery_and_cache_agree() {
        use windows::Win32::UI::HiDpi::{
            SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        struct Awareness(DPI_AWARENESS_CONTEXT);
        impl Drop for Awareness {
            fn drop(&mut self) {
                unsafe {
                    SetThreadDpiAwarenessContext(self.0);
                }
            }
        }
        // Rust's test runner has no Tauri DPI setup. Match the production
        // per-monitor awareness before comparing UIA and DWM physical pixels.
        let _awareness = Awareness(unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
        });
        let owner = find_codex_window(0);
        assert_ne!(owner, 0, "desktop client must be running");
        let automation = UIAutomation::new().unwrap();
        let mut probe = AnchorProbe::new();
        let point = probe.discover(&automation, owner).expect("avatar anchor");
        assert!(probe.avatar.is_some(), "must select the profile avatar");
        assert!(probe.navigation.is_some());
        assert_eq!(probe.read_cached(&automation, owner), Some(point));
        let rect = crate::domain::avatar_capsule_frame(
            &crate::domain::Settings::default(),
            Some(point),
            dpi(owner),
            probe.avatar_diameter().expect("verified avatar size"),
        )
        .unwrap();
        println!(
            "owner={owner} anchor={point:?} capsule={rect:?} dpi={}",
            dpi(owner)
        );
        let scale = f64::from(dpi(owner)) / 96.0;
        if is_wide_profile_button(probe.last_avatar_anchor.unwrap().avatar, scale) {
            let footer = probe.navigation.unwrap();
            let sidebar = probe
                .sidebar
                .expect("wide footer must belong to the sidebar");
            let frame = frame_bounds(owner).unwrap();
            let px = |value| crate::domain::dip_to_px(value, dpi(owner));
            let detail = crate::domain::place_detail_in_sidebar(
                rect,
                (px(270.0), px(152.0)),
                (
                    frame.left + px(8.0),
                    frame.top + px(8.0),
                    frame.right - px(8.0),
                    frame.bottom - px(8.0),
                ),
                &[rect, footer],
                px(8.0),
                Some(sidebar),
                Some(footer),
            )
            .expect("detail should fit above the live account footer");
            assert_eq!(detail.1 + detail.3, footer.1 - px(8.0) / 2);
            assert!(detail.0 <= rect.0 && rect.0 + rect.2 <= detail.0 + detail.2);
            println!("footer={footer:?} detail={detail:?}");
        }
        let root = automation.element_from_handle(Handle::from(owner)).unwrap();
        let condition = automation
            .create_property_condition(
                UIProperty::Name,
                "有可用更新".into(),
                Some(PropertyConditionFlags::IgnoreCase),
            )
            .unwrap();
        for update in root.find_all(TreeScope::Descendants, &condition).unwrap() {
            if update.is_offscreen().unwrap_or(true) {
                continue;
            }
            let update = update.get_bounding_rectangle().unwrap();
            // Independent host geometry, not a synthetic copy of the point
            // calculation: the candidate must sit wholly above the real button.
            assert!(
                rect.1 + rect.3 <= update.get_top(),
                "capsule overlaps real update button"
            );
            println!(
                "update=({}, {}, {}, {}) gap={}",
                update.get_left(),
                update.get_top(),
                update.get_right(),
                update.get_bottom(),
                update.get_top() - rect.1 - rect.3
            );
        }
    }
    #[test]
    fn webview_child_guard_catches_a_child_that_does_not_forward_activation() {
        let _window_guard = WINDOW_TEST_LOCK.lock().unwrap();
        use windows::core::w;
        use windows::Win32::Foundation::HINSTANCE;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SendMessageW,
            WNDCLASSW, WS_CHILD,
        };
        unsafe extern "system" fn child_proc(
            window: HWND,
            msg: u32,
            w: WPARAM,
            l: LPARAM,
        ) -> LRESULT {
            if msg == WM_MOUSEACTIVATE {
                LRESULT(1)
            } else {
                DefWindowProcW(window, msg, w, l)
            }
        }
        unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(child_proc),
                hInstance: HINSTANCE::default(),
                lpszClassName: w!("BadgeChildActivationRegression"),
                ..Default::default()
            });
            let parent = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                -100,
                -100,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            make_nonactivating(parent.0 as isize).unwrap();
            let child = CreateWindowExW(
                Default::default(),
                w!("BadgeChildActivationRegression"),
                w!(""),
                WS_CHILD,
                0,
                0,
                1,
                1,
                Some(parent),
                None,
                None,
                None,
            )
            .unwrap();
            let before = SendMessageW(child, WM_MOUSEACTIVATE, Some(WPARAM(0)), Some(LPARAM(0))).0;
            guard_webview_children(parent.0 as isize).unwrap();
            let after = SendMessageW(child, WM_MOUSEACTIVATE, Some(WPARAM(0)), Some(LPARAM(0))).0;
            DestroyWindow(parent).unwrap();
            assert_eq!(
                before, 1,
                "parent-only NOACTIVATE must not masquerade as a child guard"
            );
            assert_eq!(after, 3);
        }
    }
    #[test]
    fn overlay_mouse_activation_is_blocked_before_the_underlying_proc() {
        let _window_guard = WINDOW_TEST_LOCK.lock().unwrap();
        use windows::core::w;
        use windows::Win32::Foundation::{HINSTANCE, LRESULT, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SendMessageW,
            WM_MOUSEACTIVATE, WNDCLASSW, WS_POPUP,
        };
        unsafe extern "system" fn activating_proc(
            window: HWND,
            msg: u32,
            w: WPARAM,
            l: LPARAM,
        ) -> LRESULT {
            if msg == WM_MOUSEACTIVATE {
                LRESULT(1)
            } else {
                DefWindowProcW(window, msg, w, l)
            }
        }
        unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(activating_proc),
                hInstance: HINSTANCE::default(),
                lpszClassName: w!("BadgeActivationRegression"),
                ..Default::default()
            });
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("BadgeActivationRegression"),
                w!(""),
                WS_POPUP,
                -100,
                -100,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            make_nonactivating(window.0 as isize).unwrap();
            let result = SendMessageW(window, WM_MOUSEACTIVATE, Some(WPARAM(0)), Some(LPARAM(0))).0;
            DestroyWindow(window).unwrap();
            assert_eq!(
                result, 3,
                "must prevent activation while preserving the click"
            );
        }
    }

    #[test]
    fn overlay_style_has_no_native_caption_or_edge_after_initialization() {
        let _window_guard = WINDOW_TEST_LOCK.lock().unwrap();
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_CAPTION, WS_EX_WINDOWEDGE, WS_POPUP,
        };
        unsafe {
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_WINDOWEDGE,
                w!("STATIC"),
                w!(""),
                WS_POPUP | WS_CAPTION,
                -100,
                -100,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            make_nonactivating(window.0 as isize).unwrap();
            let style = GetWindowLongPtrW(window, GWL_STYLE);
            let exstyle = GetWindowLongPtrW(window, GWL_EXSTYLE);
            DestroyWindow(window).unwrap();
            assert_eq!(
                style & WS_CAPTION.0 as isize,
                0,
                "hidden caption still allows native borders to repaint"
            );
            assert_eq!(exstyle & WS_EX_WINDOWEDGE.0 as isize, 0);
            assert_ne!(exstyle & WS_EX_NOACTIVATE.0 as isize, 0);
        }
    }
    #[test]
    fn denied_identity_keeps_trusted_hwnd_but_missing_pid_is_absent() {
        let identity = ProcessIdentity { pid: 7, created: 9 };
        let denied =
            windows::core::Error::from_hresult(windows::core::HRESULT(0x80070005u32 as i32));
        let missing =
            windows::core::Error::from_hresult(windows::core::HRESULT(0x80070057u32 as i32));
        assert_eq!(
            trusted_observation(123, true, identity, Err(denied), true, false)
                .unwrap()
                .window,
            123
        );
        assert!(
            trusted_observation(
                0,
                false,
                identity,
                Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                    0x80070005u32 as i32
                ))),
                false,
                false
            )
            .unwrap()
            .unknown
        );
        assert!(trusted_observation(0, false, identity, Err(missing), false, false).is_none());
    }

    #[test]
    fn native_topmost_toggle_preserves_visibility_without_activation() {
        let _window_guard = WINDOW_TEST_LOCK.lock().unwrap();
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
        let window = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("Badge visibility regression"),
                WS_POPUP,
                -100,
                -100,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let raw = window.0 as isize;
        let identity = process_identity(std::process::id()).unwrap();
        assert_eq!(
            trusted_observation(
                raw,
                window_pid(raw) == identity.pid,
                identity,
                process_identity(identity.pid),
                is_visible(raw),
                is_minimized(raw)
            )
            .unwrap()
            .window,
            raw
        );
        let observation = observe_window(raw).unwrap();
        assert_eq!(observation.pid, std::process::id());
        assert!(!observation.visible);
        assert_eq!(observation.client, (1, 1));
        assert!(set_topmost(raw, true));
        assert!(!is_visible(raw));
        unsafe {
            SetWindowLongPtrW(
                window,
                GWL_EXSTYLE,
                GetWindowLongPtrW(window, GWL_EXSTYLE) & !(WS_EX_TOPMOST.0 as isize),
            );
        }
        assert!(set_topmost(raw, true));
        assert!(set_topmost(raw, false));
        show(raw);
        let foreground = unsafe { GetForegroundWindow() };
        assert!(set_topmost(raw, true));
        assert!(is_visible(raw));
        assert!(is_topmost(raw));
        assert!(set_topmost(raw, false));
        assert!(is_visible(raw));
        assert!(!is_topmost(raw));
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        unsafe {
            DestroyWindow(window).unwrap();
        }
    }

    #[test]
    fn sidebar_candidate_rejects_conversation_area() {
        let frame = RECT {
            left: 0,
            top: 0,
            right: 1200,
            bottom: 900,
        };
        assert!(is_sidebar_container(
            frame,
            1.0,
            uiautomation::types::Rect::new(0, 0, 344, 900)
        ));
        assert!(!is_sidebar_container(
            frame,
            1.0,
            uiautomation::types::Rect::new(397, 0, 900, 900)
        ));
    }

    #[test]
    fn expanded_sidebar_remains_recognizable_without_accepting_the_whole_host() {
        let frame = RECT {
            left: 0,
            top: 0,
            right: 2000,
            bottom: 1000,
        };
        assert!(is_sidebar_container(
            frame,
            1.25,
            uiautomation::types::Rect::new(0, 0, 1000, 1000)
        ));
        assert!(!is_sidebar_container(
            frame,
            1.25,
            uiautomation::types::Rect::new(0, 0, 2000, 1000)
        ));
        assert!(!is_sidebar_container(
            frame,
            1.25,
            uiautomation::types::Rect::new(1000, 0, 2000, 1000)
        ));
    }

    #[test]
    fn activation_state_is_forwarded_without_requesting_native_frame_repaint() {
        let _window_guard = WINDOW_TEST_LOCK.lock().unwrap();
        use std::sync::atomic::{AtomicIsize, Ordering};
        use windows::core::w;
        use windows::Win32::Foundation::HINSTANCE;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SendMessageW,
            WM_NCACTIVATE, WNDCLASSW,
        };
        static PARAM: AtomicIsize = AtomicIsize::new(99);
        static ACTIVE: AtomicIsize = AtomicIsize::new(99);
        static RETURN: AtomicIsize = AtomicIsize::new(1);
        unsafe extern "system" fn observing_proc(
            window: HWND,
            msg: u32,
            w: WPARAM,
            l: LPARAM,
        ) -> LRESULT {
            if msg == WM_NCACTIVATE {
                PARAM.store(l.0, Ordering::SeqCst);
                ACTIVE.store(w.0 as isize, Ordering::SeqCst);
                return LRESULT(RETURN.load(Ordering::SeqCst));
            }
            DefWindowProcW(window, msg, w, l)
        }
        unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(observing_proc),
                hInstance: HINSTANCE::default(),
                lpszClassName: w!("BadgeFramePaintRegression"),
                ..Default::default()
            });
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("BadgeFramePaintRegression"),
                w!(""),
                WS_POPUP,
                -100,
                -100,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            make_nonactivating(window.0 as isize).unwrap();
            let mut results = Vec::new();
            for (active, returned) in [(0, 1), (1, 0)] {
                RETURN.store(returned, Ordering::SeqCst);
                let result =
                    SendMessageW(window, WM_NCACTIVATE, Some(WPARAM(active)), Some(LPARAM(0))).0;
                results.push((
                    result,
                    ACTIVE.load(Ordering::SeqCst),
                    PARAM.load(Ordering::SeqCst),
                ));
            }
            let child = CreateWindowExW(
                Default::default(),
                w!("BadgeFramePaintRegression"),
                w!(""),
                WS_CHILD,
                0,
                0,
                1,
                1,
                Some(window),
                None,
                None,
                None,
            )
            .unwrap();
            guard_activation(child.0 as isize).unwrap();
            let result = SendMessageW(child, WM_NCACTIVATE, Some(WPARAM(1)), Some(LPARAM(321))).0;
            let child_result = (
                result,
                ACTIVE.load(Ordering::SeqCst),
                PARAM.load(Ordering::SeqCst),
            );
            DestroyWindow(child).unwrap();
            DestroyWindow(window).unwrap();
            assert_eq!(
                results,
                [(1, 0, -1), (0, 1, -1)],
                "preserve activation state and downstream result while suppressing frame paint"
            );
            assert_eq!(
                child_result,
                (0, 1, 321),
                "child messages must pass through unchanged"
            );
        }
    }
}
