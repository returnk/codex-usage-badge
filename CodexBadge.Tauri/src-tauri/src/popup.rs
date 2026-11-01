use crate::{
    domain, native,
    tray::{Checks, TrayAction},
};
#[path = "popup_material.rs"]
mod material;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_ESCAPE, VK_LBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Open {
    pub point: (i32, i32),
    pub avoid: Option<domain::Rect>,
    pub settings: bool,
    pub tray_anchor: Option<domain::Rect>,
}
struct State {
    checks: Arc<Checks>,
    callback: Arc<dyn Fn(TrayAction) + Send + Sync>,
    active: Arc<AtomicBool>,
    settings: bool,
    anchor: (i32, i32),
    avoid: Option<domain::Rect>,
    tray_anchor: Option<domain::Rect>,
    dpi: u32,
    left_submenu: bool,
    hover: i32,
    pressed: i32,
    hover_since: Instant,
    opened: Instant,
    left: Option<Instant>,
    entered: bool,
    button_down: bool,
    tooltip: isize,

    tooltip_shown: bool,
    authorization_return: Option<Open>,
}
pub fn create(
    owner: HWND,
    checks: Arc<Checks>,
    callback: Arc<dyn Fn(TrayAction) + Send + Sync>,
    active: Arc<AtomicBool>,
) -> windows::core::Result<isize> {
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("CodexBadgePopup");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED,
            class,
            w!("Codex Badge Menu"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        let tooltip = match create_hint(window, checks.clone(), instance) {
            Ok(value) => value,
            Err(error) => {
                let _ = DestroyWindow(window);
                return Err(error);
            }
        };
        let state = Box::new(State {
            checks,
            callback,
            active,
            settings: false,
            anchor: (0, 0),
            avoid: None,
            tray_anchor: None,
            dpi: 96,
            left_submenu: false,
            hover: -1,
            pressed: -1,
            hover_since: Instant::now(),
            opened: Instant::now(),
            left: None,
            entered: false,
            button_down: false,
            tooltip,
            tooltip_shown: false,
            authorization_return: None,
        });
        SetWindowLongPtrW(window, GWLP_USERDATA, Box::into_raw(state) as isize);
        Ok(window.0 as isize)
    }
}
struct HintState {
    checks: Arc<Checks>,
    dpi: u32,
}
unsafe fn create_hint(
    owner: HWND,
    checks: Arc<Checks>,
    instance: HINSTANCE,
) -> windows::core::Result<isize> {
    let class = w!("CodexBadgeHint");
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(hint_proc),
        hInstance: instance,
        lpszClassName: class,
        ..Default::default()
    });
    let window = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT,
        class,
        w!("Codex Badge Hint"),
        WS_POPUP,
        0,
        0,
        0,
        0,
        Some(owner),
        None,
        Some(instance),
        None,
    )?;
    SetWindowLongPtrW(
        window,
        GWLP_USERDATA,
        Box::into_raw(Box::new(HintState { checks, dpi: 96 })) as isize,
    );
    Ok(window.0 as isize)
}
unsafe extern "system" fn hint_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let pointer = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut HintState;
    match message {
        WM_NCDESTROY => {
            if !pointer.is_null() {
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                drop(Box::from_raw(pointer));
            }
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_POINTERACTIVATE => return LRESULT(PA_NOACTIVATE as isize),
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT if !pointer.is_null() => {
            let state = &*pointer;
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(window, &mut ps);
            if let Some(position) = native::position(window.0 as isize) {
                paint_hint(window, state, position);
            }
            let _ = EndPaint(window, &ps);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(window, message, wparam, lparam)
}
fn reset_hint(checks: &Checks) -> Vec<String> {
    let lines = checks.reset_details.lock().unwrap().clone();
    if lines.is_empty() {
        crate::expiring_reset::View::default().hint_lines()
    } else {
        lines
    }
}

unsafe fn hint_layout(dpi: u32, lines: &[String]) -> ((i32, i32), Vec<RECT>) {
    let p = |v| domain::dip_to_px(v, dpi);
    let dc = CreateCompatibleDC(None);
    let font = text_font(11, dpi);
    let previous = SelectObject(dc, HGDIOBJ(font.0));
    let width = lines
        .iter()
        .map(|line| {
            let value: Vec<u16> = line.encode_utf16().collect();
            let mut extent = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &value, &mut extent);
            extent.cx
        })
        .max()
        .unwrap_or(1)
        .clamp(1, p(310.0));
    let pad_x = p(12.0);
    let pad_y = p(8.0);
    let gap = p(4.0);
    let mut top = pad_y;
    let mut rows = Vec::new();
    for line in lines {
        let mut value: Vec<u16> = line.encode_utf16().collect();
        let mut row = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: 0,
        };
        DrawTextW(
            dc,
            &mut value,
            &mut row,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
        );
        let height = (row.bottom - row.top).max(p(16.0));
        rows.push(RECT {
            left: pad_x,
            top,
            right: pad_x + width,
            bottom: top + height,
        });
        top += height + gap;
    }
    SelectObject(dc, previous);
    let _ = DeleteObject(HGDIOBJ(font.0));
    let _ = DeleteDC(dc);
    ((width + pad_x * 2, top - gap + pad_y), rows)
}

#[test]
fn hint_width_fits_short_text_and_wraps_long_results() {
    unsafe {
        for dpi in [96, 120, 144, 168, 192] {
            let short = hint_layout(dpi, &["状态：当前账号未开启".into()]);
            assert!(short.0 .0 < domain::dip_to_px(200.0, dpi));
            let long = hint_layout(dpi, &["结果说明较长，需要按上限换行。".repeat(20)]);
            assert!(long.0 .0 <= domain::dip_to_px(334.0, dpi) + 1);
            assert!(long.0 .1 > short.0 .1);
        }
    }
}

unsafe fn paint_hint(window: HWND, state: &HintState, position: (i32, i32)) -> bool {
    let p = |v: f64| domain::dip_to_px(v, state.dpi);
    let lines = reset_hint(&state.checks);
    let (size, rows) = hint_layout(state.dpi, &lines);
    let mode = state.checks.palette.load(Ordering::Relaxed);
    render_layer(
        window,
        position,
        size,
        &[(0.0, 0.0, size.0 as f64, size.1 as f64)],
        p(15.0) as f64,
        mode == 0,
        |dc| {
            let client = RECT {
                left: 0,
                top: 0,
                right: size.0,
                bottom: size.1,
            };
            background(dc, client, state.dpi, mode);
        },
        |dc| {
            let fg = MenuPalette::from_mode(mode).foreground;
            let font = text_font(11, state.dpi);
            let old = SelectObject(dc, HGDIOBJ(font.0));
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, fg);
            for (line, mut row) in lines.iter().zip(rows.iter().copied()) {
                let mut value: Vec<u16> = line.encode_utf16().collect();
                DrawTextW(
                    dc,
                    &mut value,
                    &mut row,
                    DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
                );
            }
            SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(font.0));
        },
    )
}
unsafe fn tip(window: HWND, state: &mut State, show: bool) {
    if show == state.tooltip_shown {
        return;
    }
    let hint = HWND(state.tooltip as _);
    if !show {
        let _ = ShowWindow(hint, SW_HIDE);
        state.tooltip_shown = false;
        return;
    }
    let mut rect = RECT::default();
    let _ = GetWindowRect(window, &mut rect);
    let Some(monitor) = native::monitor_at(state.anchor) else {
        return;
    };
    let p = |v: f64| domain::dip_to_px(v, state.dpi);
    let ((width, height), _) = hint_layout(state.dpi, &reset_hint(&state.checks));
    let gap = p(6.0);
    let x = if state.left_submenu {
        rect.left
    } else {
        rect.right - width
    };
    let y = if rect.bottom + gap + height <= monitor.area.3 {
        rect.bottom + gap
    } else {
        rect.top - gap - height
    };
    let point = domain::clamp_to_work_area((x, y), (width, height), monitor.area);
    if let Some(hint_state) = (GetWindowLongPtrW(hint, GWLP_USERDATA) as *mut HintState).as_mut() {
        hint_state.dpi = state.dpi;
    }
    if let Some(hint_state) = (GetWindowLongPtrW(hint, GWLP_USERDATA) as *const HintState).as_ref()
    {
        if paint_hint(hint, hint_state, point) {
            let _ = ShowWindow(hint, SW_SHOWNOACTIVATE);
            state.tooltip_shown = true;
        }
    }
}
pub fn show(raw: isize, open: Open) {
    unsafe {
        let window = HWND(raw as _);
        if let Some(state) = (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut State).as_mut() {
            tip(window, state, false);
            state.settings = open.settings;
            state.anchor = open.point;
            state.avoid = open.avoid;
            state.tray_anchor = open.tray_anchor;
            state.dpi = native::dpi_at(open.point);
            state.opened = Instant::now();
            state.hover_since = Instant::now();
            state.hover = -1;
            state.pressed = -1;
            state.entered = false;
            state.left = None;
            state.button_down = GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0;
            arrange(window, state);
            state.active.store(true, Ordering::Release);
            let _ = SetTimer(Some(window), 1, 40, None);
            let _ = InvalidateRect(Some(window), None, false);
        }
    }
}

pub fn authorization(raw: isize, suspend: bool) {
    unsafe {
        let window = HWND(raw as _);
        if let Some(state) = (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut State).as_mut() {
            if suspend {
                hide(window, state);
            } else if let Some(open) = state.authorization_return.take() {
                show(raw, open);
            }
        }
    }
}

#[test]
fn authorization_returns_to_settings_with_current_check_state() {
    let _guard = native::WINDOW_TEST_LOCK.lock().unwrap();
    unsafe {
        let checks = Arc::new(Checks::default());
        let active = Arc::new(AtomicBool::new(false));
        let raw = create(
            HWND::default(),
            checks.clone(),
            Arc::new(|_| {}),
            active.clone(),
        )
        .unwrap();
        let point = (500, 400);
        show(
            raw,
            Open {
                point,
                avoid: None,
                settings: true,
                tray_anchor: None,
            },
        );
        let state = &mut *(GetWindowLongPtrW(HWND(raw as _), GWLP_USERDATA) as *mut State);
        state.authorization_return = Some(Open {
            point,
            avoid: None,
            settings: true,
            tray_anchor: None,
        });
        authorization(raw, true);
        assert!(!native::is_visible(raw));
        checks.expiring_reset.store(true, Ordering::Relaxed);
        authorization(raw, false);
        assert!(native::is_visible(raw));
        assert!(active.load(Ordering::Acquire));
        let state = &*(GetWindowLongPtrW(HWND(raw as _), GWLP_USERDATA) as *const State);
        assert!(state.settings);
        assert!(state.authorization_return.is_none());
        assert!(state.checks.expiring_reset.load(Ordering::Relaxed));
        DestroyWindow(HWND(raw as _)).unwrap();
    }
}
pub fn refresh(raw: isize) {
    unsafe {
        let window = HWND(raw as _);
        let _ = InvalidateRect(Some(window), None, false);
        if let Some(state) = (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut State).as_mut() {
            if state.tooltip_shown {
                tip(window, state, false);
                tip(window, state, true);
            }
        }
    }
}
#[cfg(test)]
fn tray_position(
    anchor: domain::Rect,
    size: (i32, i32),
    area: domain::Rect,
    gap: i32,
) -> (i32, i32) {
    let left = (anchor.0 + anchor.2 - size.0, anchor.1 - size.1 - gap);
    let right = (anchor.0, anchor.1 - size.1 - gap);
    let fits = |p: (i32, i32)| {
        p.0 >= area.0 && p.1 >= area.1 && p.0 + size.0 <= area.2 && p.1 + size.1 <= area.3
    };
    if fits(left) {
        left
    } else if fits(right) {
        right
    } else {
        domain::clamp_to_work_area(left, size, area)
    }
}
fn pointer_position(
    point: (i32, i32),
    size: (i32, i32),
    area: domain::Rect,
    gap: i32,
) -> (i32, i32) {
    let x = if point.0 + gap + size.0 <= area.2 {
        point.0 + gap
    } else {
        point.0 - size.0 - gap
    };
    let y = if point.1 - size.1 - gap >= area.1 {
        point.1 - size.1 - gap
    } else {
        point.1 + gap
    };
    domain::clamp_to_work_area((x, y), size, area)
}
fn submenu_left(root: (i32, i32), width: i32, gap: i32, area: domain::Rect) -> bool {
    root.0 + width * 2 + gap > area.2
}
fn submenu_clearance(
    root: (i32, i32),
    size: (i32, i32),
    area: domain::Rect,
    cap: domain::Rect,
    gap: i32,
    child_offset: i32,
) -> (i32, i32) {
    let child_x = if submenu_left(root, size.0, child_offset - size.0, area) {
        root.0 - child_offset
    } else {
        root.0 + child_offset
    };
    if child_x < cap.0 + cap.2
        && child_x + size.0 > cap.0
        && root.1 < cap.1 + cap.3
        && root.1 + size.1 > cap.1
    {
        let above = cap.1 - size.1 - gap;
        if above >= area.1 {
            return (root.0, above);
        }
        let below = cap.1 + cap.3 + gap;
        if below + size.1 <= area.3 {
            return (root.0, below);
        }
    }
    root
}
unsafe fn arrange(window: HWND, state: &mut State) {
    let Some(monitor) = native::monitor_at(state.anchor) else {
        return;
    };
    let p = |v: f64| domain::dip_to_px(v, state.dpi);
    let size = (p(180.0), p(108.0));
    let root = state
        .tray_anchor
        .map(|_| pointer_position(state.anchor, size, monitor.area, p(2.0)))
        .or_else(|| {
            state
                .avoid
                .and_then(|cap| domain::place_popup(cap, size, monitor.area, &[cap], p(6.0)))
                .map(|r| (r.0, r.1))
        })
        .unwrap_or_else(|| pointer_position(state.anchor, size, monitor.area, p(2.0)));
    // Reserve child clearance while collapsed so opening never moves the root.
    let root = state.avoid.map_or(root, |cap| {
        submenu_clearance(root, size, monitor.area, cap, p(6.0), p(184.0))
    });
    state.left_submenu = state.settings && submenu_left(root, size.0, p(4.0), monitor.area);
    let root_x = if state.left_submenu { p(184.0) } else { 0 };
    let x = root.0 - root_x;
    let width = if state.settings { p(364.0) } else { size.0 };
    if paint_menu(window, state, (x, root.1), (width, size.1)) {
        native::raise(window.0 as isize);
    }
}
// Right-facing coordinates; a left-facing menu is mapped to this layout before hit testing.
fn hit(expanded: bool, x: f64, y: f64) -> i32 {
    if expanded && (192.0..356.0).contains(&x) {
        if (8.0..36.0).contains(&y) {
            3
        } else if (38.0..66.0).contains(&y) {
            4
        } else if (68.0..96.0).contains(&y) {
            5
        } else {
            -1
        }
    } else if (8.0..172.0).contains(&x) {
        if (8.0..36.0).contains(&y) {
            0
        } else if (38.0..66.0).contains(&y) {
            1
        } else if (74.0..102.0).contains(&y) {
            2
        } else {
            -1
        }
    } else {
        -1
    }
}
fn local_hit(state: &State, x: f64, y: f64) -> i32 {
    let x = if state.left_submenu {
        if x >= 184.0 {
            x - 184.0
        } else if x < 180.0 {
            x + 184.0
        } else {
            -1.0
        }
    } else {
        x
    };
    hit(state.settings, x, y)
}

fn inside_layout(expanded: bool, left: bool, x: f64, y: f64) -> bool {
    let root = if expanded && left { 184.0 } else { 0.0 };
    let child = if left { 0.0 } else { 184.0 };
    ((root..root + 180.0).contains(&x) && (0.0..108.0).contains(&y))
        || (expanded && ((child..child + 180.0).contains(&x) && (0.0..108.0).contains(&y)))
        || (expanded && (180.0..184.0).contains(&x) && (8.0..96.0).contains(&y))
}
unsafe fn hide(window: HWND, state: &mut State) {
    tip(window, state, false);
    let _ = ShowWindow(window, SW_HIDE);
    let _ = KillTimer(Some(window), 1);
    state.active.store(false, Ordering::Release);
    state.pressed = -1;
}
unsafe fn set_hover(window: HWND, state: &mut State, row: i32) {
    if row != state.hover {
        tip(window, state, false);
        state.hover = row;
        state.hover_since = Instant::now();
        if state.settings && (row == 0 || row == 2) {
            state.settings = false;
            arrange(window, state);
        }
        let _ = InvalidateRect(Some(window), None, false);
    }
}
unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let pointer = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut State;
    if message == WM_NCDESTROY {
        if !pointer.is_null() {
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            let state = Box::from_raw(pointer);
            state.active.store(false, Ordering::Release);
        }
    } else if message == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    } else if message == WM_POINTERACTIVATE {
        return LRESULT(PA_NOACTIVATE as isize);
    } else if message == WM_ERASEBKGND {
        return LRESULT(1);
    } else if !matches!(
        message,
        WM_PAINT
            | WM_SETCURSOR
            | WM_MOUSEMOVE
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_TIMER
            | WM_CLOSE
    ) {
        return DefWindowProcW(window, message, wparam, lparam);
    } else if let Some(state) = pointer.as_mut() {
        match message {
            WM_PAINT => {
                paint(window, state);
                return LRESULT(0);
            }
            WM_SETCURSOR => {
                if let Ok(cursor) = LoadCursorW(
                    None,
                    if state.hover >= 0 {
                        IDC_HAND
                    } else {
                        IDC_ARROW
                    },
                ) {
                    SetCursor(Some(cursor));
                }
                return LRESULT(1);
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
                let scale = state.dpi as f64 / 96.0;
                // Queued client coordinates can describe the pre-expansion origin.
                let row = native::cursor()
                    .zip(native::position(window.0 as isize))
                    .map_or(-1, |(cursor, origin)| {
                        local_hit(
                            state,
                            (cursor.0 - origin.0) as f64 / scale,
                            (cursor.1 - origin.1) as f64 / scale,
                        )
                    });
                set_hover(window, state, row);
                if message == WM_LBUTTONDOWN {
                    state.pressed = row;
                    SetCapture(window);
                }
                if message == WM_LBUTTONUP {
                    let pressed = state.pressed;
                    state.pressed = -1;
                    let _ = ReleaseCapture();
                    if row >= 0 && row == pressed {
                        if row == 4 && state.checks.reset_pending.load(Ordering::Acquire) {
                            return LRESULT(0);
                        }
                        if row == 1 {
                            state.settings = true;
                            arrange(window, state);
                        } else {
                            let action = match row {
                                0 => TrayAction::Topmost,
                                2 => TrayAction::Exit,
                                3 => TrayAction::Startup,
                                4 => TrayAction::ExpiringReset,
                                _ => TrayAction::CheckUpdate,
                            };
                            if row == 4 && !state.checks.expiring_reset.load(Ordering::Relaxed) {
                                state.authorization_return = Some(Open {
                                    point: state.anchor,
                                    avoid: state.avoid,
                                    settings: true,
                                    tray_anchor: state.tray_anchor,
                                });
                            }
                            if row < 3 || row == 5 {
                                hide(window, state);
                            }
                            let callback = state.callback.clone();
                            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                callback(action)
                            }));
                        }
                    }
                }
                return LRESULT(0);
            }
            WM_TIMER => {
                let now = Instant::now();
                let cursor = native::cursor()
                    .zip(native::position(window.0 as isize))
                    .map(|(cursor, origin)| {
                        let scale = state.dpi as f64 / 96.0;
                        (
                            (cursor.0 - origin.0) as f64 / scale,
                            (cursor.1 - origin.1) as f64 / scale,
                        )
                    });
                let inside = cursor
                    .is_some_and(|(x, y)| inside_layout(state.settings, state.left_submenu, x, y));
                let row = if inside {
                    cursor.map_or(-1, |(x, y)| local_hit(state, x, y))
                } else {
                    -1
                };
                set_hover(window, state, row);
                let in_anchor = state
                    .avoid
                    .is_some_and(|r| native::cursor_in_rect(r.0, r.1, r.2, r.3));
                let down = GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0;
                if (down && !state.button_down && !inside)
                    || GetAsyncKeyState(VK_ESCAPE.0 as i32) < 0
                {
                    hide(window, state);
                    return LRESULT(0);
                }
                if inside || in_anchor {
                    state.entered |= inside;
                    state.left = None;
                } else if !state.checks.reset_pending.load(Ordering::Acquire)
                    && (state.entered
                        || now.duration_since(state.opened) >= Duration::from_millis(1200))
                {
                    let left = state.left.get_or_insert(now);
                    if now.duration_since(*left) >= Duration::from_millis(300) {
                        hide(window, state);
                        return LRESULT(0);
                    }
                }
                if !inside {
                    set_hover(window, state, -1);
                }
                if state.hover == 1
                    && !state.settings
                    && now.duration_since(state.hover_since) >= Duration::from_millis(200)
                {
                    state.settings = true;
                    arrange(window, state);
                }
                if state.hover == 4
                    && inside
                    && now.duration_since(state.hover_since) >= Duration::from_millis(500)
                {
                    tip(window, state, true);
                }
                state.button_down = down;
                return LRESULT(0);
            }
            WM_CLOSE => {
                hide(window, state);
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(window, message, wparam, lparam)
}
unsafe fn text_font(size: i32, dpi: u32) -> HFONT {
    CreateFontW(
        -domain::dip_to_px(size as f64, dpi),
        0,
        0,
        0,
        400,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        0,
        w!("Segoe UI"),
    )
}
unsafe fn text(
    dc: HDC,
    value: &str,
    rect: RECT,
    size: i32,
    color: COLORREF,
    align: DRAW_TEXT_FORMAT,
    dpi: u32,
) {
    let font = text_font(size, dpi);
    let previous = SelectObject(dc, HGDIOBJ(font.0));
    SetTextColor(dc, color);
    SetBkMode(dc, TRANSPARENT);
    let mut rect = rect;
    let mut value: Vec<u16> = value.encode_utf16().collect();
    DrawTextW(
        dc,
        &mut value,
        &mut rect,
        align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    SelectObject(dc, previous);
    let _ = DeleteObject(HGDIOBJ(font.0));
}
unsafe fn menu_icon(dc: HDC, row: RECT, checked: bool, color: COLORREF, dpi: u32) {
    // Center the visible strokes, rather than a font's line box. Both icons
    // share the rightmost 16 DIP of the label area and scale with the row.
    let scale = dpi as f64 / 96.0;
    let center = (
        row.right as f64 - 8.0 * scale,
        (row.top + row.bottom) as f64 / 2.0,
    );
    let points = if checked {
        [(-4.5, -0.5), (-1.5, 3.5), (4.5, -3.5)]
    } else {
        [(-2.0, -4.0), (2.0, 0.0), (-2.0, 4.0)]
    }
    .map(|(x, y)| (center.0 + x * scale, center.1 + y * scale));
    let radius = 0.75 * scale;
    let extent = 5.0 * scale + radius + 0.5;
    for y in (center.1 - extent).floor() as i32..=(center.1 + extent).ceil() as i32 {
        for x in (center.0 - extent).floor() as i32..=(center.0 + extent).ceil() as i32 {
            let distance = points
                .windows(2)
                .map(|segment| {
                    let (a, b) = (segment[0], segment[1]);
                    let delta = (b.0 - a.0, b.1 - a.1);
                    let point = (x as f64 + 0.5 - a.0, y as f64 + 0.5 - a.1);
                    let t = ((point.0 * delta.0 + point.1 * delta.1)
                        / (delta.0 * delta.0 + delta.1 * delta.1))
                        .clamp(0.0, 1.0);
                    (point.0 - t * delta.0).hypot(point.1 - t * delta.1)
                })
                .fold(f64::INFINITY, f64::min);
            // One physical pixel of edge coverage works with the existing
            // black/white GDI passes that recover foreground alpha.
            let coverage = (radius + 0.5 - distance).clamp(0.0, 1.0);
            if coverage == 0.0 {
                continue;
            }
            let previous = GetPixel(dc, x, y).0;
            let mut blended = 0;
            for shift in [0, 8, 16] {
                let foreground = ((color.0 >> shift) & 255) as f64;
                let background = ((previous >> shift) & 255) as f64;
                blended |=
                    ((background + (foreground - background) * coverage).round() as u32) << shift;
            }
            let _ = SetPixelV(dc, x, y, COLORREF(blended));
        }
    }
}
pub fn system_palette() -> usize {
    if winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .and_then(|key| key.get_value::<u32, _>("AppsUseLightTheme"))
        .is_ok_and(|value| value == 0)
    {
        2
    } else {
        1
    }
}
// Palette 0 is Binglan, 1/2 follow the system light/dark choice, and 3 is
// fixed warm fog. Keeping 3 distinct prevents Windows theme notifications
// from changing an explicitly selected light appearance.
#[derive(Clone, Copy)]
struct MenuPalette {
    top: (u16, u16, u16),
    bottom: (u16, u16, u16),
    foreground: COLORREF,
    hover: COLORREF,
    separator: COLORREF,
    accent: COLORREF,
}
impl MenuPalette {
    fn from_mode(mode: usize) -> Self {
        match mode {
            0 => Self {
                top: (255, 255, 255),
                bottom: (226, 238, 252),
                foreground: COLORREF(0x0063462f),
                hover: COLORREF(0x00eee0c9),
                separator: COLORREF(0x00cdb79b),
                accent: COLORREF(0x009c7447),
            },
            2 => Self {
                top: (46, 50, 58),
                bottom: (34, 36, 41),
                foreground: COLORREF(0x00f4f1ed),
                hover: COLORREF(0x00413935),
                separator: COLORREF(0x00504840),
                accent: COLORREF(0x00ffa772),
            },
            3 => Self {
                top: (246, 228, 215),
                bottom: (220, 231, 244),
                foreground: COLORREF(0x003d3836),
                hover: COLORREF(0x00e5ddd8),
                separator: COLORREF(0x00cfc5bd),
                accent: COLORREF(0x00f7833a),
            },
            _ => Self {
                top: (255, 255, 255),
                bottom: (226, 238, 252),
                foreground: COLORREF(0x0038271b),
                hover: COLORREF(0x00f9e9d9),
                separator: COLORREF(0x00eddfd2),
                accent: COLORREF(0x00f7833a),
            },
        }
    }
}
unsafe fn background(dc: HDC, rect: RECT, dpi: u32, mode: usize) {
    if mode == 0 {
        material::panel(dc, rect, dpi);
        return;
    }
    let palette = MenuPalette::from_mode(mode);
    let colors = [palette.top, palette.bottom];
    let vertices = [
        TRIVERTEX {
            x: rect.left,
            y: rect.top,
            Red: colors[0].0 << 8,
            Green: colors[0].1 << 8,
            Blue: colors[0].2 << 8,
            Alpha: 0,
        },
        TRIVERTEX {
            x: rect.right,
            y: rect.bottom,
            Red: colors[1].0 << 8,
            Green: colors[1].1 << 8,
            Blue: colors[1].2 << 8,
            Alpha: 0,
        },
    ];
    let mesh = GRADIENT_RECT {
        UpperLeft: 0,
        LowerRight: 1,
    };
    let _ = GradientFill(
        dc,
        &vertices,
        (&mesh as *const GRADIENT_RECT).cast(),
        1,
        GRADIENT_FILL_RECT_V,
    );
}
unsafe fn paint(window: HWND, state: &State) {
    let mut ps = PAINTSTRUCT::default();
    let _ = BeginPaint(window, &mut ps);
    if let (Some(position), Some(size)) = (
        native::position(window.0 as isize),
        native::client_size(window.0 as isize),
    ) {
        if size.0 > 0 && size.1 > 0 {
            paint_menu(window, state, position, size);
        }
    }
    let _ = EndPaint(window, &ps);
}
unsafe fn paint_menu(window: HWND, state: &State, position: (i32, i32), size: (i32, i32)) -> bool {
    let panes = menu_panes(state.dpi, state.settings, state.left_submenu);
    let mode = state.checks.palette.load(Ordering::Relaxed);
    render_layer(
        window,
        position,
        size,
        &panes,
        15.0 * state.dpi as f64 / 96.0,
        mode == 0,
        |dc| draw_menu_background(dc, state, mode),
        |dc| draw_menu(dc, state, mode),
    )
}
unsafe fn draw_menu_background(dc: HDC, state: &State, mode: usize) {
    let p = |v: f64| domain::dip_to_px(v, state.dpi);
    let rect = |x: f64, y: f64, w: f64, h: f64| RECT {
        left: p(x),
        top: p(y),
        right: p(x + w),
        bottom: p(y + h),
    };
    let root = if state.left_submenu { 184.0 } else { 0.0 };
    let child = if state.left_submenu { 0.0 } else { 184.0 };
    background(dc, rect(root, 0.0, 180.0, 108.0), state.dpi, mode);
    if state.settings {
        background(dc, rect(child, 0.0, 180.0, 108.0), state.dpi, mode);
    }
}
unsafe fn draw_menu(dc: HDC, state: &State, mode: usize) {
    let palette = MenuPalette::from_mode(mode);
    let fg = palette.foreground;
    let accent = palette.accent;
    let p = |v: f64| domain::dip_to_px(v, state.dpi);
    let rect = |x: f64, y: f64, w: f64, h: f64| RECT {
        left: p(x),
        top: p(y),
        right: p(x + w),
        bottom: p(y + h),
    };
    let root = if state.left_submenu { 184.0 } else { 0.0 };
    let child = if state.left_submenu { 0.0 } else { 184.0 };
    let mut rows = vec![
        (
            0,
            rect(root + 8.0, 8.0, 164.0, 28.0),
            "置顶模式",
            Some(state.checks.topmost.load(Ordering::Relaxed)),
        ),
        (1, rect(root + 8.0, 38.0, 164.0, 28.0), "设置", None),
        (2, rect(root + 8.0, 74.0, 164.0, 28.0), "退出", None),
    ];
    if state.settings {
        rows.extend([
            (
                3,
                rect(child + 8.0, 8.0, 164.0, 28.0),
                "开机启动",
                Some(state.checks.startup.load(Ordering::Relaxed)),
            ),
            (
                4,
                rect(child + 8.0, 38.0, 164.0, 28.0),
                "临期用卡",
                Some(state.checks.expiring_reset.load(Ordering::Relaxed)),
            ),
            (5, rect(child + 8.0, 68.0, 164.0, 28.0), "检查更新", None),
        ]);
    }
    for (index, row, label, checked) in rows {
        if state.hover == index || (index == 1 && state.settings) {
            let brush = CreateSolidBrush(palette.hover);
            let old_brush = SelectObject(dc, HGDIOBJ(brush.0));
            let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
            let _ = RoundRect(
                dc,
                row.left,
                row.top,
                row.right,
                row.bottom,
                p(12.0),
                p(12.0),
            );
            SelectObject(dc, old_brush);
            SelectObject(dc, old_pen);
            let _ = DeleteObject(HGDIOBJ(brush.0));
        }
        let mut label_rect = row;
        label_rect.left += p(10.0);
        label_rect.right -= p(10.0);
        text(dc, label, label_rect, 13, fg, DT_LEFT, state.dpi);
        if checked == Some(true) {
            menu_icon(dc, label_rect, true, accent, state.dpi);
        }
        if index == 4 && state.checks.reset_pending.load(Ordering::Acquire) {
            text(dc, "处理中…", label_rect, 10, accent, DT_RIGHT, state.dpi);
        }
        if index == 5 && state.checks.update_available.load(Ordering::Relaxed) {
            let brush = CreateSolidBrush(COLORREF(0x004a4aeb));
            let old = SelectObject(dc, HGDIOBJ(brush.0));
            let pen = SelectObject(dc, GetStockObject(NULL_PEN));
            let font = text_font(13, state.dpi);
            let old_font = SelectObject(dc, HGDIOBJ(font.0));
            let mut extent = SIZE::default();
            let label_utf16: Vec<u16> = label.encode_utf16().collect();
            let _ = GetTextExtentPoint32W(dc, &label_utf16, &mut extent);
            SelectObject(dc, old_font);
            let _ = DeleteObject(HGDIOBJ(font.0));
            let left = label_rect.left + extent.cx + p(4.0);
            let top = row.top + p(11.5);
            let _ = Ellipse(dc, left, top, left + p(5.0), top + p(5.0));
            SelectObject(dc, pen);
            SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(brush.0));
        }
        if index == 1 {
            menu_icon(dc, label_rect, false, fg, state.dpi);
        }
    }
    let separator = CreateSolidBrush(palette.separator);
    FillRect(dc, &rect(root + 16.0, 70.0, 148.0, 1.0), separator);
    let _ = DeleteObject(HGDIOBJ(separator.0));
}
fn menu_panes(dpi: u32, expanded: bool, left: bool) -> Vec<(f64, f64, f64, f64)> {
    let p = |v: f64| domain::dip_to_px(v, dpi) as f64;
    let root = if left { p(184.0) } else { 0.0 };
    let child = if left { 0.0 } else { p(184.0) };
    let mut panes = vec![(root, 0.0, p(180.0), p(108.0))];
    if expanded {
        panes.push((child, 0.0, p(180.0), p(108.0)));
    }
    panes
}
fn corner_alpha(x: i32, y: i32, pane: (f64, f64, f64, f64), radius: f64) -> u8 {
    if x as f64 >= pane.0 + pane.2
        || y as f64 >= pane.1 + pane.3
        || (x + 1) as f64 <= pane.0
        || (y + 1) as f64 <= pane.1
    {
        return 0;
    }
    let radius = radius.min(pane.2 / 2.0).min(pane.3 / 2.0);
    let cx = (x as f64 + 0.5).clamp(pane.0 + radius, pane.0 + pane.2 - radius);
    let cy = (y as f64 + 0.5).clamp(pane.1 + radius, pane.1 + pane.3 - radius);
    // One physical pixel of coverage blends into the desktop at every DPI.
    ((radius + 0.5 - (x as f64 + 0.5 - cx).hypot(y as f64 + 0.5 - cy)).clamp(0.0, 1.0) * 255.0)
        .round() as u8
}
unsafe fn render_layer(
    window: HWND,
    position: (i32, i32),
    size: (i32, i32),
    panes: &[(f64, f64, f64, f64)],
    radius: f64,
    material: bool,
    draw_background: impl FnOnce(HDC),
    draw: impl Fn(HDC),
) -> bool {
    if size.0 <= 0 || size.1 <= 0 {
        return false;
    }
    let dc = CreateCompatibleDC(None);
    if dc.is_invalid() {
        return false;
    }
    let mut bits = std::ptr::null_mut();
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.0,
            biHeight: -size.1,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
        Ok(bitmap) => bitmap,
        Err(_) => {
            let _ = DeleteDC(dc);
            return false;
        }
    };
    let old = SelectObject(dc, HGDIOBJ(bitmap.0));
    std::ptr::write_bytes(bits, 0, (size.0 as usize) * (size.1 as usize) * 4);
    paint_layer_contents(
        dc,
        bits.cast(),
        size,
        panes,
        radius,
        material,
        draw_background,
        draw,
    );
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let result = UpdateLayeredWindow(
        window,
        None,
        Some(&POINT {
            x: position.0,
            y: position.1,
        }),
        Some(&SIZE {
            cx: size.0,
            cy: size.1,
        }),
        Some(dc),
        Some(&POINT { x: 0, y: 0 }),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    );
    SelectObject(dc, old);
    let _ = DeleteObject(HGDIOBJ(bitmap.0));
    let _ = DeleteDC(dc);
    if let Err(error) = &result {
        crate::diagnostics::record(format!("popup_render_failed code={}", error.code().0));
    }
    result.is_ok()
}
fn finish_layer_pixels(
    pixels: &mut [u8],
    size: (i32, i32),
    panes: &[(f64, f64, f64, f64)],
    radius: f64,
) {
    for y in 0..size.1 {
        for x in 0..size.0 {
            let alpha = panes
                .iter()
                .map(|pane| corner_alpha(x, y, *pane, radius))
                .max()
                .unwrap_or(0);
            let offset = ((y * size.0 + x) * 4) as usize;
            for channel in 0..3 {
                pixels[offset + channel] =
                    ((pixels[offset + channel] as u16 * alpha as u16 + 127) / 255) as u8;
            }
            pixels[offset + 3] = alpha;
        }
    }
}
unsafe fn paint_layer_contents(
    dc: HDC,
    bits: *mut u8,
    size: (i32, i32),
    panes: &[(f64, f64, f64, f64)],
    radius: f64,
    material: bool,
    draw_background: impl FnOnce(HDC),
    draw: impl Fn(HDC),
) {
    let len = (size.0 as usize) * (size.1 as usize) * 4;
    draw_background(dc);
    let _ = GdiFlush();
    if material {
        let background = std::slice::from_raw_parts(bits, len).to_vec();
        // GDI does not preserve alpha. Drawing the same foreground on black
        // and white recovers its coverage, including black text and hover.
        // Reuse the existing DIB; only the two pixel snapshots are temporary.
        std::ptr::write_bytes(bits, 0, len);
        draw(dc);
        let _ = GdiFlush();
        let black = std::slice::from_raw_parts(bits, len).to_vec();
        std::ptr::write_bytes(bits, 255, len);
        draw(dc);
        let _ = GdiFlush();
        composite_material_pixels(
            std::slice::from_raw_parts_mut(bits, len),
            &background,
            &black,
        );
    } else {
        draw(dc);
        let _ = GdiFlush();
        finish_layer_pixels(
            std::slice::from_raw_parts_mut(bits, len),
            size,
            panes,
            radius,
        );
    }
}
fn composite_material_pixels(white: &mut [u8], background: &[u8], black: &[u8]) {
    for ((out, bg), fg) in white
        .chunks_exact_mut(4)
        .zip(background.chunks_exact(4))
        .zip(black.chunks_exact(4))
    {
        // The source is the only contour: foreground cannot fill its fully
        // transparent corners, even if a GDI primitive extends across them.
        if bg[3] == 0 {
            out.fill(0);
            continue;
        }
        let coverage = [0, 1, 2].map(|c| 255 - out[c].saturating_sub(fg[c]));
        let alpha = *coverage.iter().max().unwrap() as u16;
        let alpha = alpha + (bg[3] as u16 * (255 - alpha) + 127) / 255;
        for c in 0..3 {
            out[c] = (fg[c] as u16 + (bg[c] as u16 * (255 - coverage[c] as u16) + 127) / 255)
                .min(alpha) as u8;
        }
        out[3] = alpha as u8;
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn menu_arrow_and_check_have_centered_antialiased_ink_at_each_dpi() {
        unsafe {
            for dpi in [96, 120, 144, 168, 192] {
                let p = |v| domain::dip_to_px(v, dpi);
                let size = p(40.0);
                let dc = CreateCompatibleDC(None);
                let bitmap = CreateBitmap(size, size, 1, 32, None);
                let old = SelectObject(dc, HGDIOBJ(bitmap.0));
                let row = RECT {
                    left: p(4.0),
                    top: p(6.0),
                    right: p(36.0),
                    bottom: p(34.0),
                };
                for checked in [false, true] {
                    let _ = PatBlt(dc, 0, 0, size, size, BLACKNESS);
                    menu_icon(dc, row, checked, COLORREF(0x00ffffff), dpi);
                    let mut bounds = (size, size, 0, 0);
                    let mut partial = false;
                    for y in 0..size {
                        for x in 0..size {
                            let pixel = GetPixel(dc, x, y).0 & 255;
                            partial |= pixel > 0 && pixel < 255;
                            if pixel > 0 {
                                bounds.0 = bounds.0.min(x);
                                bounds.1 = bounds.1.min(y);
                                bounds.2 = bounds.2.max(x + 1);
                                bounds.3 = bounds.3.max(y + 1);
                            }
                        }
                    }
                    let expected_x = row.right as f64 - 8.0 * dpi as f64 / 96.0;
                    let expected_y = (row.top + row.bottom) as f64 / 2.0;
                    assert!(partial, "missing antialiasing at DPI {dpi}");
                    assert!(bounds.2 > bounds.0 && bounds.3 > bounds.1);
                    assert!(
                        ((bounds.0 + bounds.2) as f64 / 2.0 - expected_x).abs() <= 0.5,
                        "horizontal ink drift at DPI {dpi}, checked {checked}: {bounds:?}"
                    );
                    assert!(
                        ((bounds.1 + bounds.3) as f64 / 2.0 - expected_y).abs() <= 0.5,
                        "vertical ink drift at DPI {dpi}, checked {checked}: {bounds:?}"
                    );
                }
                SelectObject(dc, old);
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
                let _ = DeleteDC(dc);
            }
        }
    }
    #[test]
    fn transparent_artwork_corner_does_not_become_an_opaque_backplate() {
        let mut pixels = vec![255; 36];
        composite_material_pixels(&mut pixels, &[0; 36], &[0; 36]);
        assert_eq!(&pixels[16..20], &[0, 0, 0, 0]);
    }
    #[test]
    fn translucent_material_does_not_fade_opaque_foreground_or_premultiply_twice() {
        let background = [80, 120, 160, 200];
        let mut untouched = [255, 255, 255, 0];
        composite_material_pixels(&mut untouched, &background, &[0, 0, 0, 0]);
        assert_eq!(untouched, background);
        let mut opaque = [40, 30, 20, 0];
        composite_material_pixels(&mut opaque, &background, &[40, 30, 20, 0]);
        assert_eq!(opaque, [40, 30, 20, 255]);
        let mut black_text = [0, 0, 0, 0];
        composite_material_pixels(&mut black_text, &background, &[0, 0, 0, 0]);
        assert_eq!(black_text, [0, 0, 0, 255]);
        let mut antialiased = [147, 142, 137, 0];
        composite_material_pixels(&mut antialiased, &background, &[20, 15, 10, 0]);
        assert_eq!(antialiased, [60, 75, 90, 228]);
    }
    #[test]
    fn material_alpha_and_gdi_foreground_remain_independent_at_each_dpi() {
        unsafe {
            for dpi in [96, 120, 144, 168, 192] {
                for mode in [0, 1, 2, 3] {
                    let (size, background) = raster_layer(dpi, mode, false);
                    let (_, content) = raster_layer(dpi, mode, true);
                    assert_eq!(&content[..4], &[0, 0, 0, 0]);
                    assert!(content
                        .chunks_exact(4)
                        .all(|p| p[..3].iter().all(|&c| c <= p[3])));
                    let p = |v| domain::dip_to_px(v, dpi);
                    let offset = |x, y| ((y * size.0 + x) * 4) as usize;
                    let hover = offset(p(30.0), p(30.0));
                    assert_eq!(&content[hover..hover + 4], &[40, 30, 20, 255]);
                    let mut opaque_text = 0;
                    for y in p(50.0)..p(85.0) {
                        for x in p(20.0)..p(160.0) {
                            let i = offset(x, y);
                            if content[i..i + 3] != background[i..i + 3] && content[i + 3] == 255 {
                                opaque_text += 1;
                            }
                        }
                    }
                    assert!(
                        opaque_text > 20,
                        "GDI text faded/disappeared at DPI {dpi}, mode {mode}"
                    );
                    let untouched = offset(p(90.0), p(95.0));
                    assert_eq!(
                        &content[untouched..untouched + 4],
                        &background[untouched..untouched + 4]
                    );
                }
            }
        }
    }
    unsafe fn raster_layer(dpi: u32, mode: usize, content: bool) -> ((i32, i32), Vec<u8>) {
        let p = |v| domain::dip_to_px(v, dpi);
        let size = (p(180.0), p(108.0));
        let dc = CreateCompatibleDC(None);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.0,
                biHeight: -size.1,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let old = SelectObject(dc, HGDIOBJ(bitmap.0));
        let len = (size.0 * size.1 * 4) as usize;
        std::ptr::write_bytes(bits, 0, len);
        paint_layer_contents(
            dc,
            bits.cast(),
            size,
            &[(0.0, 0.0, size.0 as f64, size.1 as f64)],
            p(15.0) as f64,
            mode == 0,
            |dc| {
                background(
                    dc,
                    RECT {
                        left: 0,
                        top: 0,
                        right: size.0,
                        bottom: size.1,
                    },
                    dpi,
                    mode,
                )
            },
            |dc| {
                if !content {
                    return;
                }
                let brush = CreateSolidBrush(COLORREF(0x00281e14));
                FillRect(
                    dc,
                    &RECT {
                        left: p(20.0),
                        top: p(20.0),
                        right: p(60.0),
                        bottom: p(40.0),
                    },
                    brush,
                );
                let _ = DeleteObject(HGDIOBJ(brush.0));
                text(
                    dc,
                    "临期说明 Test",
                    RECT {
                        left: p(20.0),
                        top: p(50.0),
                        right: p(160.0),
                        bottom: p(85.0),
                    },
                    13,
                    MenuPalette::from_mode(mode).foreground,
                    DT_LEFT,
                    dpi,
                );
            },
        );
        let pixels = std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec();
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(dc);
        (size, pixels)
    }
    #[test]
    fn switching_from_binglan_replaces_the_entire_material_with_plain_gradients() {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bitmap = CreateBitmap(180, 108, 1, 32, None);
            let old = SelectObject(dc, HGDIOBJ(bitmap.0));
            let rect = RECT {
                left: 0,
                top: 0,
                right: 180,
                bottom: 108,
            };
            let mut centers = Vec::new();
            for mode in [1, 2, 3] {
                background(dc, rect, 96, 0);
                background(dc, rect, 96, mode);
                let _ = GdiFlush();
                for y in [1, 22, 54, 86, 106] {
                    let center = GetPixel(dc, 90, y);
                    assert_eq!(GetPixel(dc, 1, y), center, "leftover glass at mode {mode}");
                    assert_eq!(
                        GetPixel(dc, 178, y),
                        center,
                        "leftover glass at mode {mode}"
                    );
                }
                centers.push(GetPixel(dc, 90, 54));
            }
            assert_ne!(centers[0], centers[1]);
            assert_ne!(centers[0], centers[2]);
            assert_ne!(centers[1], centers[2]);
            SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            let _ = DeleteDC(dc);
        }
    }
    #[test]
    fn compact_menu_and_third_settings_action_share_visible_hit_regions() {
        assert!(!super::inside_layout(false, false, 20.0, 110.0));
        assert_eq!(super::hit(true, 210.0, 90.0), 5);
        assert_eq!(super::hit(false, 20.0, 70.0), -1);
    }
    #[test]
    fn reset_hint_wraps_result_at_each_dpi_with_even_padding() {
        let view = crate::expiring_reset::View {
            status: "自动用卡暂停，请核查最近结果".into(),
            last: "10/30 19:20 兑换结果仍无法确认，已暂停自动用卡；请到官方页面核查".into(),
            ..Default::default()
        };
        let lines = view.hint_lines();
        for dpi in [96, 120, 144, 168, 192] {
            let ((w, h), rows) = unsafe { super::hint_layout(dpi, &lines) };
            assert_eq!(rows.len(), 4);
            assert!(w <= crate::domain::dip_to_px(335.0, dpi));
            assert_eq!(rows[0].left, w - rows[0].right);
            assert_eq!(rows[0].top, h - rows[3].bottom);
            for pair in rows.windows(2) {
                assert!(pair[1].top > pair[0].bottom);
            }
            assert!(rows[3].bottom - rows[3].top > rows[0].bottom - rows[0].top);
        }
    }
    use super::*;
    #[test]
    fn layered_frames_commit_position_and_size_without_activation() {
        unsafe {
            let foreground = GetForegroundWindow();
            let window = HWND(
                create(
                    HWND::default(),
                    Arc::new(Checks::default()),
                    Arc::new(|_| {}),
                    Arc::new(AtomicBool::new(false)),
                )
                .unwrap() as _,
            );
            for index in 0..20 {
                let size = if index % 2 == 0 {
                    (225, 148)
                } else {
                    (455, 148)
                };
                let point = (100 + index, 100);
                assert!(render_layer(
                    window,
                    point,
                    size,
                    &[(0.0, 0.0, 225.0, 148.0)],
                    18.75,
                    true,
                    |dc| {
                        background(
                            dc,
                            RECT {
                                left: 0,
                                top: 0,
                                right: 225,
                                bottom: 148,
                            },
                            120,
                            0,
                        );
                    },
                    |_| {},
                ));
                assert_eq!(native::position(window.0 as isize), Some(point));
                assert_eq!(native::client_size(window.0 as isize), Some(size));
                assert_eq!(GetForegroundWindow(), foreground);
            }
            DestroyWindow(window).unwrap();
        }
    }
    #[test]
    fn rounded_edge_has_partial_coverage_and_transparent_outside() {
        for dpi in [96, 120, 144, 192] {
            let scale = dpi as f64 / 96.0;
            let pane = (0.0, 0.0, 180.0 * scale, 118.0 * scale);
            assert_eq!(corner_alpha(0, 0, pane, 15.0 * scale), 0);
            assert_eq!(corner_alpha(90, 60, pane, 15.0 * scale), 255);
            assert!(
                (0..(15.0 * scale) as i32).any(|y| (0..(15.0 * scale) as i32).any(|x| {
                    let a = corner_alpha(x, y, pane, 15.0 * scale);
                    a > 0 && a < 255
                }))
            );
        }
    }
    #[test]
    fn opening_root_reserves_clearance_for_left_submenu() {
        assert_eq!(
            submenu_clearance(
                (2254, 832),
                (225, 148),
                (0, 0, 2560, 1380),
                (2156, 937, 90, 43),
                8,
                230
            ),
            (2254, 781)
        );
        assert_eq!(
            submenu_clearance(
                (100, 10),
                (180, 118),
                (0, 0, 1000, 800),
                (300, 40, 72, 34),
                6,
                184
            ),
            (100, 80)
        );
        assert_eq!(
            submenu_clearance(
                (100, 100),
                (180, 118),
                (0, 0, 1000, 800),
                (10, 400, 30, 30),
                6,
                184
            ),
            (100, 100)
        );
    }
    #[test]
    fn transparent_space_is_outside_but_the_menu_bridge_is_inside() {
        assert!(!inside_layout(true, false, 204.0, 110.0));
        assert!(!inside_layout(true, true, 20.0, 110.0));
        assert!(inside_layout(true, false, 182.0, 58.0));
        assert!(inside_layout(true, true, 182.0, 58.0));
    }
    #[test]
    fn submenu_mask_stops_at_the_painted_bottom_at_fractional_dpi() {
        for dpi in [96, 120, 144, 168, 192] {
            let root = menu_panes(dpi, true, false)[0];
            assert_eq!(root.3, domain::dip_to_px(108.0, dpi) as f64);
            let child = menu_panes(dpi, true, false)[1];
            let bottom = domain::dip_to_px(108.0, dpi);
            assert_eq!(child.1 + child.3, bottom as f64);
            assert_eq!(
                corner_alpha(child.0 as i32 + 40, bottom, child, 15.0 * dpi as f64 / 96.0),
                0
            );
        }
    }
    #[test]
    fn settings_expands_beside_the_main_menu_instead_of_replacing_it() {
        assert_eq!(hit(true, 20.0, 20.0), 0);
        assert_eq!(hit(true, 204.0, 20.0), 3);
        assert_eq!(hit(true, 204.0, 55.0), 4);
        assert_eq!(hit(true, 182.0, 58.0), -1);
    }
    #[test]
    fn submenu_geometry_and_menu_gaps_are_consistent() {
        assert_eq!(hit(false, 20.0, 55.0), 1);
        assert_eq!(hit(false, 20.0, 70.0), -1);
        assert_eq!(hit(false, 204.0, 55.0), -1);
        assert_eq!(hit(true, 204.0, 67.0), -1);
        assert!(!submenu_left((100, 100), 180, 4, (0, 0, 1000, 800)));
        assert!(submenu_left((800, 100), 180, 4, (0, 0, 1000, 800)));
    }
    #[test]
    fn tray_menu_uses_icon_corner_and_flips_at_left_edge() {
        assert_eq!(
            tray_position((2082, 1258, 50, 50), (225, 148), (0, 0, 2560, 1380), 8),
            (1907, 1102)
        );
        assert_eq!(
            tray_position((10, 1258, 50, 50), (225, 148), (0, 0, 2560, 1380), 8),
            (10, 1102)
        );
    }
    #[test]
    fn tray_pointer_menu_is_close_to_click_and_flips_at_work_area_edges() {
        assert_eq!(
            pointer_position((2100, 1270), (225, 135), (0, 0, 2560, 1380), 2),
            (2102, 1133)
        );
        assert_eq!(
            pointer_position((2555, 1270), (225, 135), (0, 0, 2560, 1380), 2),
            (2328, 1133)
        );
        assert_eq!(
            pointer_position((-1918, 2), (225, 135), (-1920, 0, 0, 1080), 2),
            (-1916, 4)
        );
    }
}
