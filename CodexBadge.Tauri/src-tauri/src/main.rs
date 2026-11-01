#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(test)]
mod acceptance;
mod authorization_window;
mod celebration;
mod celebration_window;
mod diagnostics;
mod domain;
mod expiring_reset;
mod input;
mod native;
mod popup;
mod quota;
mod reminders;
mod settings;
mod tray;
mod update_window;
mod updates;

use domain::{Settings, Snapshot};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
struct Shared {
    inner: Mutex<Model>,
    quota_active: AtomicBool,
    quota_generation: AtomicU64,
    quota_refresh: AtomicBool,
    reset_background: AtomicBool,
    reset_authorize: AtomicBool,
    reset_stopped: AtomicBool,
    reset_send_gate: Mutex<()>,
}

struct Model {
    reset_view: expiring_reset::View,
    reset_scope: Option<String>,
    celebration_overlay: celebration_window::Overlay,
    account_key: Option<u64>,
    quota_account: Option<u64>,
    plan_label: Option<String>,
    quota_mode: String,
    detail_content_height: Option<f64>,
    detail_constrained: bool,
    last_missing_refresh: Option<Instant>,
    windows: [isize; 4],
    ready: [bool; 4],
    created_at: [Option<Instant>; 4],
    ready_timeout: [bool; 4],
    owner: isize,
    host: domain::HostObservation,
    host_identity: Option<native::ProcessIdentity>,
    anchor_generation: u64,
    last_host_frame: Option<(i32, i32, i32, i32)>,
    last_focus: Option<(isize, u32, u32, isize)>,
    last_data_signature: Option<(String, Option<u64>, usize, i64)>,
    anchor: Option<(i32, i32)>,
    avatar_diameter: Option<f64>,
    anchor_frame: Option<(i32, i32, i32, i32)>,
    navigation: Option<domain::Rect>,
    sidebar: Option<domain::Rect>,
    pending_anchor: Option<(i32, i32)>,
    anchor_samples: u8,
    missing_anchor_samples: u8,
    capsule_visible: bool,
    detail_visible: bool,
    detail_credit_hint: Option<reminders::CreditReminder>,
    detail_rendered_at: Option<Instant>,
    detail_session: u64,
    detail_hover_blocked: bool,
    hover_detail_enabled: bool,
    last_capsule_hover: Option<bool>,
    credit_visible: bool,
    left_at: Option<Instant>,
    credit_open: bool,
    drag: Option<Drag>,
    settings: Settings,
    snapshot: Option<Snapshot>,
    quota_failed: bool,
    last_capsule: Option<(i32, i32, i32, i32)>,
    menu_visible: bool,
    menu_request_id: u64,
    menu_ready_request: u64,
    menu_target: Option<(i32, i32, i32, i32)>,
    menu_requested_at: Option<Instant>,
    menu_left_at: Option<Instant>,
    menu_shown_at: Option<Instant>,
    menu_entered: bool,
    menu_observe_at: Option<Instant>,
    menu_resize_failed_logged: bool,
    #[cfg(test)]
    menu_origin: Option<(i32, i32)>,
    menu_from_capsule: bool,
    last_theme_change: Option<Instant>,
    last_discovery: Instant,
    last_window_creation: Option<Instant>,
    absent_since: Option<Instant>,
    quota_status: String,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            reset_view: Default::default(),
            reset_scope: None,
            celebration_overlay: Default::default(),
            account_key: None,
            quota_account: None,
            plan_label: None,
            quota_mode: "none".into(),
            detail_content_height: None,
            detail_constrained: false,
            last_missing_refresh: None,
            windows: [0; 4],
            ready: [false; 4],
            created_at: [None; 4],
            ready_timeout: [false; 4],
            owner: 0,
            host: domain::HostObservation::default(),
            host_identity: None,
            anchor_generation: 0,
            last_host_frame: None,
            last_focus: None,
            last_data_signature: None,
            anchor: None,
            avatar_diameter: None,
            anchor_frame: None,
            navigation: None,
            sidebar: None,
            pending_anchor: None,
            anchor_samples: 0,
            missing_anchor_samples: 0,
            capsule_visible: false,
            detail_visible: false,
            detail_credit_hint: None,
            detail_rendered_at: None,
            detail_session: 0,
            detail_hover_blocked: false,
            hover_detail_enabled: !diagnostics::no_hover_detail(),
            last_capsule_hover: None,
            credit_visible: false,
            left_at: None,
            credit_open: false,
            drag: None,
            settings: Settings::default(),
            snapshot: None,
            quota_failed: false,
            last_capsule: None,
            menu_visible: false,
            menu_request_id: 0,
            menu_ready_request: 0,
            menu_target: None,
            menu_requested_at: None,
            menu_left_at: None,
            menu_shown_at: None,
            menu_entered: false,
            menu_observe_at: None,
            menu_resize_failed_logged: false,
            #[cfg(test)]
            menu_origin: None,
            menu_from_capsule: false,
            last_theme_change: None,
            last_window_creation: None,
            last_discovery: Instant::now() - Duration::from_secs(2),
            absent_since: None,
            quota_status: "正在连接额度服务".into(),
        }
    }
}

struct Drag {
    cursor: (i32, i32),
    window: (i32, i32),
    last: (i32, i32),
    size: (i32, i32),
    start_dpi: u32,
}

fn hide_flyouts(m: &mut Model) {
    celebration_window::hide(&mut m.celebration_overlay);
    finish_credit_view(m);
    if m.detail_visible {
        diagnostics::record("popup_hide label=detail");
    }
    native::hide(m.windows[1]);
    native::hide(m.windows[2]);
    m.detail_visible = false;
    m.credit_visible = false;
    m.credit_open = false;
    m.left_at = None;
}

fn finish_credit_view(m: &mut Model) {
    let now = epoch_now();
    if let Some(shown) = take_credit_view(m, now, Instant::now()) {
        let mut next = m.settings.reminder_state.clone();
        if next.viewed(&shown) {
            let previous = m.settings.reminder_state.clone();
            m.settings.reminder_state = next;
            if settings::save(&m.settings).is_err() {
                m.settings.reminder_state = previous;
                diagnostics::record("reminder_save_failed");
            }
        }
    }
}

fn take_credit_view(m: &mut Model, now: i64, at: Instant) -> Option<reminders::CreditReminder> {
    let shown = m.detail_credit_hint.take();
    let rendered = m.detail_rendered_at.take();
    let fresh = domain::quota_freshness(
        m.snapshot.as_ref().map(|s| s.fetched_at),
        m.quota_failed,
        now,
    ) == "fresh";
    if !m.detail_visible
        || !rendered.is_some_and(|rendered| {
            at.saturating_duration_since(rendered) >= Duration::from_secs(1)
        })
        || !fresh
    {
        return None;
    }
    // Count the stage actually rendered, even if the clock crossed into the next stage.
    shown.filter(|shown| shown.valid(m.snapshot.as_ref(), fresh, now))
}

fn hide_all(m: &mut Model) {
    hide_flyouts(m);
    native::hide(m.windows[0]);
    m.capsule_visible = false;
}

fn release_badge_model(m: &mut Model) -> [isize; 4] {
    if m.menu_from_capsule {
        close_menu(m, m.menu_request_id);
    }
    let windows = m.windows;
    forget_windows(m, 0..3);
    m.snapshot = None;
    m.settings.celebration_state.interrupt();
    m.account_key = None;
    m.last_capsule = None;
    m.host_identity = None;
    m.quota_status = "等待 Codex 打开".into();
    windows
}

fn detail_hover_inside(m: &mut Model, capsule: bool, detail: bool, credit: bool) -> bool {
    if !m.hover_detail_enabled || m.menu_visible || m.menu_target.is_some() {
        return false;
    }
    if m.detail_hover_blocked {
        if !capsule {
            m.detail_hover_blocked = false;
        }
        return false;
    }
    capsule || detail || credit
}

fn epoch_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn active_credits(m: &Model) -> Vec<domain::ResetCredit> {
    m.snapshot
        .as_ref()
        .filter(|snapshot| {
            domain::quota_freshness(Some(snapshot.fetched_at), m.quota_failed, epoch_now())
                != "unavailable"
        })
        .map(|s| {
            s.credits
                .iter()
                .filter(|c| c.expires_at > epoch_now())
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn resize_move(app: &AppHandle, label: &str, hwnd: isize, x: i32, y: i32, w: i32, h: i32) -> bool {
    let Some(window) = app.get_webview_window(label) else {
        return false;
    };
    // Move first: WM_DPICHANGED must settle before setting the physical client size.
    if native::position(hwnd) != Some((x, y)) {
        native::move_only(hwnd, x, y);
    }
    if native::client_size(hwnd) != Some((w, h))
        && window
            .set_size(tauri::PhysicalSize::new(w as u32, h as u32))
            .is_err()
    {
        return false;
    }
    // Only record settled size transitions, never one event per tracking tick.
    native::client_size(hwnd) == Some((w, h))
}

fn apply_badge_mode(windows: [isize; 4], codex_owner: isize, enabled: bool) -> Result<(), String> {
    let target_owner = domain::badge_owner(codex_owner, enabled);
    // Check the live owner, not the previous tick's cached host state. Hide before
    // changing ownership/topmost so no intermediate normal window can flash.
    let may_show = enabled
        || (native::is_window(codex_owner)
            && native::is_visible(codex_owner)
            && !native::is_minimized(codex_owner));
    if !may_show {
        for hwnd in windows.iter().take(3) {
            native::hide(*hwnd);
        }
    }
    for (index, label) in ["capsule", "detail", "credit"].iter().enumerate() {
        if !native::is_window(windows[index]) {
            continue;
        }
        let was_visible = may_show && native::is_visible(windows[index]);
        if enabled {
            native::bind_owner(windows[index], 0);
        }
        if !native::set_topmost(windows[index], enabled) {
            return Err(format!("{label} topmost state did not change"));
        }
        if !enabled {
            native::bind_owner(windows[index], target_owner);
        }
        if native::owner(windows[index]) != target_owner {
            return Err(format!("{label} owner did not change"));
        }
        if native::is_topmost(windows[index]) != enabled {
            return Err(format!("{label} topmost state did not change"));
        }
        if was_visible && !native::is_visible(windows[index]) {
            native::show(windows[index]);
        }
    }
    Ok(())
}

fn layout(m: &mut Model, app: &AppHandle) {
    if m.windows[0] == 0 {
        return;
    }
    if m.drag.is_some() {
        return;
    }
    if app
        .try_state::<tray::TrayHandle>()
        .is_some_and(|tray| tray.popup_visible())
    {
        m.detail_hover_blocked = true;
        hide_flyouts(m);
        return;
    }
    let anchor = if native::is_visible(m.owner) && !native::is_minimized(m.owner) {
        m.anchor
    } else {
        None
    };
    if m.capsule_visible && !native::is_visible(m.windows[0]) {
        m.capsule_visible = false;
    }
    if m.detail_visible && !native::is_visible(m.windows[1]) {
        celebration_window::hide(&mut m.celebration_overlay);
        finish_credit_view(m);
        m.detail_visible = false;
    }
    if m.credit_visible && !native::is_visible(m.windows[2]) {
        m.credit_visible = false;
    }

    let global_monitor = m
        .settings
        .always_on_top
        .then(|| {
            native::saved_monitor(
                m.settings
                    .global_position
                    .as_ref()
                    .map(|p| p.device.as_str()),
            )
        })
        .flatten();
    let reference_dpi = if let Some(monitor) = &global_monitor {
        monitor.dpi
    } else {
        anchor
            .or_else(|| m.last_capsule.map(|(x, y, w, h)| (x + w / 2, y + h / 2)))
            .map(native::dpi_at)
            .unwrap_or(96)
    };
    let frame = if let Some(monitor) = &global_monitor {
        Some(domain::global_frame(
            m.settings.global_position.as_ref(),
            monitor.area,
            monitor.dpi,
        ))
    } else if let Some(diameter) = m.avatar_diameter {
        domain::avatar_capsule_frame(&m.settings, anchor, reference_dpi, diameter)
    } else {
        domain::capsule_frame(&m.settings, anchor, reference_dpi, m.last_capsule)
    };
    let Some((reference_x, reference_y, frame_width, frame_height)) = frame else {
        hide_all(m);
        return;
    };
    let inset = domain::dip_to_px(2.0, reference_dpi);
    let (origin_x, origin_y) = (reference_x + inset, reference_y + inset);
    let dpi = native::dpi_at((origin_x + frame_width / 2, origin_y + frame_height / 2));
    let size = |value: f64| domain::dip_to_px(value, dpi);
    let (width_dip, height_dip) = if m.settings.always_on_top {
        (72.0, 34.0)
    } else {
        let diameter = m.avatar_diameter.unwrap_or(30.0);
        (diameter, diameter)
    };
    let capsule_w = size(width_dip - 4.0);
    let capsule_h = size(height_dip - 4.0);
    let (outer_x, outer_y, _, _) = domain::capsule_window_rect(origin_x, origin_y, dpi);
    let outer_w = size(width_dip);
    let outer_h = size(height_dip);
    let (mut outer_x, mut outer_y) = native::clamp_to_work_area(
        outer_x,
        outer_y,
        outer_w,
        outer_h,
        (outer_x + outer_w / 2, outer_y + outer_h / 2),
    );
    if !m.settings.always_on_top {
        if let (Some(nav), Some(anchor)) = (m.navigation, anchor) {
            let margin = size(2.0);
            outer_x = outer_x.clamp(
                nav.0 + margin,
                (nav.0 + nav.2 - margin - outer_w).max(nav.0 + margin),
            );
            outer_y = outer_y.clamp(
                nav.1 + margin,
                (anchor.1 - size(10.0) - outer_h).max(nav.1 + margin),
            );
        }
    }
    let x = outer_x + size(2.0);
    let y = outer_y + size(2.0);
    let placement = (outer_x, outer_y, outer_w, outer_h);
    if m.settings.always_on_top {
        let saved = native::global_position((outer_x, outer_y));
        if saved != m.settings.global_position {
            m.settings.global_position = saved;
            let _ = settings::save(&m.settings);
        }
    }
    if m.last_capsule != Some(placement) {
        let sized = resize_move(
            app,
            "capsule",
            m.windows[0],
            outer_x,
            outer_y,
            outer_w,
            outer_h,
        );
        let mut clip_queued = true;
        if sized
            && m.last_capsule
                .is_none_or(|(_, _, w, h)| w != outer_w || h != outer_h)
        {
            let hwnd = m.windows[0];
            let show_after_clip = !m.capsule_visible;
            native::round_capsule(hwnd, outer_w, outer_h);
            if show_after_clip && m.ready[0] {
                native::show(hwnd);
            }
            clip_queued = native::is_window(hwnd);
            if clip_queued && show_after_clip && m.ready[0] {
                m.capsule_visible = true;
            }
        }
        if sized && clip_queued {
            m.last_capsule = Some(placement);
        }
    }
    if !m.ready[0] {
        return;
    }
    if !m.capsule_visible && m.last_capsule == Some(placement) {
        native::show(m.windows[0]);
        m.capsule_visible = true;
    }

    let Some(monitor) = native::monitor_at((x + capsule_w / 2, y + capsule_h / 2)) else {
        hide_flyouts(m);
        return;
    };
    let area = popup_area(m, monitor.area, dpi);
    let mut avoid = vec![placement];
    if !m.settings.always_on_top {
        avoid.extend(m.navigation);
    }
    let available_width = m
        .navigation
        .filter(|_| !m.settings.always_on_top)
        .map_or(area.2 - area.0, |nav| area.2 - nav.0 - nav.2 - size(6.0));
    let detail_width = size(270.0).min(available_width.max(size(160.0)));
    let fresh = domain::quota_freshness(
        m.snapshot.as_ref().map(|s| s.fetched_at),
        m.quota_failed,
        epoch_now(),
    ) == "fresh";
    let hints = m.settings.reminder_state.hints(
        m.snapshot.as_ref(),
        fresh,
        epoch_now(),
        m.detail_credit_hint.as_ref(),
    );
    let extra_height = hints.messages.len() as f64 * 28.0 + if fresh { 0.0 } else { 22.0 };
    let requested_height = m
        .detail_content_height
        .unwrap_or(if detail_width < size(260.0) {
            180.0 + extra_height
        } else {
            152.0 + extra_height
        });
    let Some((detail_x, detail_y, detail_w, detail_h)) = domain::place_detail_in_sidebar(
        placement,
        (detail_width, size(requested_height)),
        area,
        &avoid,
        size(if m.settings.always_on_top { 6.0 } else { 8.0 }),
        m.sidebar.filter(|_| !m.settings.always_on_top),
        m.navigation.filter(|_| !m.settings.always_on_top),
    ) else {
        hide_flyouts(m);
        return;
    };
    m.detail_constrained = detail_h + 1 < size(requested_height);
    let capsule_inside = native::cursor_in_rect(x, y, capsule_w, capsule_h);
    if m.last_capsule_hover != Some(capsule_inside) {
        diagnostics::record(format!("capsule_hover entered={capsule_inside}"));
        m.last_capsule_hover = Some(capsule_inside);
    }
    let detail_inside = m.detail_visible && native::cursor_in_window(m.windows[1]);
    let credit_inside = m.credit_visible && native::cursor_in_window(m.windows[2]);
    let cursor_inside = detail_hover_inside(m, capsule_inside, detail_inside, credit_inside);
    if cursor_inside {
        m.left_at = None;
        if !m.detail_visible {
            if resize_move(
                app,
                "detail",
                m.windows[1],
                detail_x,
                detail_y,
                detail_w,
                detail_h,
            ) && m.ready[1]
            {
                native::show(m.windows[1]);
                m.detail_visible = true;
                if request_missing_refresh(m, Instant::now()) {
                    app.state::<Arc<Shared>>()
                        .quota_refresh
                        .store(true, Ordering::Release);
                }
                m.detail_session = m.detail_session.wrapping_add(1);
                m.detail_credit_hint =
                    m.settings
                        .reminder_state
                        .credit_hint(m.snapshot.as_ref(), fresh, epoch_now());
                m.detail_rendered_at = None;
            }
        }
    } else if m.detail_visible {
        let (left_at, close) = domain::popup_departure(m.left_at, false, Instant::now());
        m.left_at = left_at;
        if close {
            hide_flyouts(m);
        }
    }
    if !m.detail_visible {
        return;
    }
    resize_move(
        app,
        "detail",
        m.windows[1],
        detail_x,
        detail_y,
        detail_w,
        detail_h,
    );
    if m.credit_open {
        let count = active_credits(m).len();
        if count == 0 {
            native::hide(m.windows[2]);
            m.credit_open = false;
            m.credit_visible = false;
            return;
        }
        avoid.push((detail_x, detail_y, detail_w, detail_h));
        let Some((credit_x, credit_y, credit_w, credit_h)) = domain::place_vertical_popup(
            (detail_x, detail_y, detail_w, detail_h),
            (size(205.0), size(domain::credit_popup_height(count))),
            area,
            &avoid,
            size(6.0),
        ) else {
            native::hide(m.windows[2]);
            m.credit_visible = false;
            return;
        };
        let sized = resize_move(
            app,
            "credit",
            m.windows[2],
            credit_x,
            credit_y,
            credit_w,
            credit_h,
        );
        if !m.credit_visible && sized && m.ready[2] {
            native::show(m.windows[2]);
            m.credit_visible = true;
        }
    }
}

fn track(shared: Arc<Shared>, app: AppHandle) {
    let queued = Arc::new(AtomicBool::new(false));
    loop {
        if !queued.swap(true, Ordering::AcqRel) {
            let (shared, handle, queued_callback) = (shared.clone(), app.clone(), queued.clone());
            if app
                .run_on_main_thread(move || {
                    track_frame(&shared, &handle);
                    queued_callback.store(false, Ordering::Release);
                })
                .is_err()
            {
                break;
            }
        }
        let dragging = shared.inner.lock().unwrap().drag.is_some();
        thread::sleep(Duration::from_millis(if dragging { 8 } else { 50 }));
    }
}

// All HWND/Tauri mutations run here on the UI thread. The worker only queues one frame.
fn track_frame(shared: &Arc<Shared>, app: &AppHandle) {
    run_tracking_frame(
        || track_badge_frame(shared, app),
        || track_menu_frame(shared, app),
    );
}

fn run_tracking_frame(badge: impl FnOnce(), menu: impl FnOnce()) {
    badge();
    menu();
}

fn forget_windows(m: &mut Model, indices: std::ops::Range<usize>) {
    for index in indices {
        m.windows[index] = 0;
        m.ready[index] = false;
        m.created_at[index] = None;
        m.ready_timeout[index] = false;
        if index == 0 {
            m.last_capsule = None;
        }
        if index == 1 {
            m.detail_content_height = None;
        }
        if index == 3 {
            m.menu_visible = false;
            m.menu_ready_request = 0;
        }
    }
}

fn finish_initialization<T, E>(
    result: Result<T, E>,
    new: bool,
    cleanup: impl FnOnce(),
) -> Result<T, E> {
    if result.is_err() && new {
        cleanup();
    }
    result
}

fn track_badge_frame(shared: &Arc<Shared>, app: &AppHandle) {
    let (periodic_scan, current, mut identity, unknown) = {
        let m = shared.inner.lock().unwrap();
        (
            m.drag.is_none() && m.last_discovery.elapsed() >= Duration::from_secs(1),
            m.owner,
            m.host_identity,
            m.host.unknown,
        )
    };
    let refreshed = native::refresh_codex_window(current, identity);
    let scan = periodic_scan || (current != 0 && refreshed.is_none());
    let next_host = if scan {
        Some(native::observe_codex(current, &mut identity))
    } else {
        refreshed.map(|mut host| {
            host.unknown = unknown;
            host
        })
    };
    let mut m = shared.inner.lock().unwrap();
    for (index, label) in ["capsule", "detail", "credit", "menu"].iter().enumerate() {
        if !m.ready[index]
            && !m.ready_timeout[index]
            && m.created_at[index].is_some_and(|at| at.elapsed() >= Duration::from_secs(10))
        {
            diagnostics::record(format!(
                "window_ready_timeout label={label} hwnd={}",
                m.windows[index]
            ));
            m.ready_timeout[index] = true;
            let _ = app.emit_to(*label, "retry-ready", ());
        }
    }
    if m.windows
        .iter()
        .take(3)
        .enumerate()
        .any(|(index, h)| *h != 0 && (!native::is_window(*h) || m.ready_timeout[index]))
    {
        hide_all(&mut m);
        forget_windows(&mut m, 0..3);
        drop(m);
        for label in ["credit", "detail", "capsule"] {
            if let Some(window) = app.get_webview_window(label) {
                let _ = window.destroy();
            }
        }
        return;
    }

    let capsule_hwnd = m.windows[0];
    let dimensions = if m.settings.always_on_top {
        (72.0, 34.0)
    } else {
        let diameter = m.avatar_diameter.unwrap_or(30.0);
        (diameter, diameter)
    };
    if let Some(drag) = &mut m.drag {
        if native::left_mouse_down() {
            if let Some(cursor) = native::cursor() {
                let pos = (
                    drag.window.0 + cursor.0 - drag.cursor.0,
                    drag.window.1 + cursor.1 - drag.cursor.1,
                );
                let pos = native::clamp_to_work_area(
                    pos.0,
                    pos.1,
                    drag.size.0,
                    drag.size.1,
                    (pos.0 + drag.size.0 / 2, pos.1 + drag.size.1 / 2),
                );
                if pos != drag.last {
                    let dpi = native::dpi_at((pos.0 + drag.size.0 / 2, pos.1 + drag.size.1 / 2));
                    let size = (
                        domain::dip_to_px(dimensions.0, dpi),
                        domain::dip_to_px(dimensions.1, dpi),
                    );
                    resize_move(app, "capsule", capsule_hwnd, pos.0, pos.1, size.0, size.1);
                    if size != drag.size {
                        native::round_capsule(capsule_hwnd, size.0, size.1);
                        drag.size = size;
                    }
                    drag.last = native::position(capsule_hwnd).unwrap_or(pos);
                }
            }
        } else {
            if let Some(settings) = finish_drag(&mut m) {
                let _ = settings::save(&settings);
            }
            drop(m);
            return;
        }
        drop(m);
        return;
    }

    if let Some(host) = next_host {
        let next = host.window;
        if host != m.host {
            diagnostics::record(format!(
                "host_observe hwnd={next} visible={} iconic={} reason={}",
                host.visible,
                host.iconic,
                if host.unknown {
                    "unknown"
                } else if next == 0 {
                    "missing"
                } else if host.iconic {
                    "iconic"
                } else if host.visible {
                    "visible"
                } else {
                    "hidden"
                }
            ));
        }
        let owner_changed = next != m.owner;
        if owner_changed || (m.host.iconic && !host.iconic) || (!m.host.visible && host.visible) {
            if !m.settings.always_on_top {
                hide_all(&mut m);
            }
            m.owner = next;
            m.anchor_generation += 1;
            if owner_changed {
                m.anchor = None;
                m.avatar_diameter = None;
                m.anchor_frame = None;
                m.last_host_frame = None;
            }
            m.pending_anchor = None;
            m.anchor_samples = 0;
            m.missing_anchor_samples = 0;
            for hwnd in m.windows.iter().take(3) {
                native::bind_owner(*hwnd, domain::badge_owner(next, m.settings.always_on_top));
            }
        }
        if m.host_identity.is_some() && identity.is_some() && m.host_identity != identity {
            shared.quota_generation.fetch_add(1, Ordering::AcqRel);
            m.snapshot = None;
            m.settings.celebration_state.interrupt();
            m.account_key = None;
        }
        m.host = host;
        m.host_identity = identity;
        if scan {
            m.last_discovery = Instant::now();
        }
    }
    // Reading under this lock cannot race an already committed UIA sample.
    let frame = (m.host.window != 0 && m.host.visible && !m.host.iconic)
        .then(|| native::host_frame(m.owner))
        .flatten();
    update_host_frame(&mut m, frame);
    let now = Instant::now();
    if m.host.window != 0 || m.host.unknown {
        m.absent_since = None;
    } else if m.host_identity.is_some() {
        m.absent_since.get_or_insert(now);
    }
    let (retain, display) =
        domain::host_policy(m.host, m.settings.always_on_top, m.absent_since, now);
    let quota_retain = retain_quota(
        retain,
        shared.reset_background.load(Ordering::Acquire),
        shared.reset_authorize.load(Ordering::Acquire),
    );
    if shared.quota_active.swap(quota_retain, Ordering::AcqRel) != quota_retain {
        shared.quota_generation.fetch_add(1, Ordering::AcqRel);
    }
    let focus = native::focus_observation();
    if m.last_focus != Some(focus) {
        diagnostics::record(format!(
            "focus_observe foreground={} pid={} tid={} focus={} ime=unknown",
            focus.0, focus.1, focus.2, focus.3
        ));
        m.last_focus = Some(focus);
    }
    if !display {
        m.drag = None;
        hide_all(&mut m);
    }
    if !retain {
        if m.windows[0] != 0 || m.snapshot.is_some() {
            let windows = release_badge_model(&mut m);
            drop(m);
            for label in ["credit", "detail", "capsule"] {
                if let Some(window) = app.get_webview_window(label) {
                    let _ = window.destroy();
                }
            }
            diagnostics::record(format!("lifecycle_release reason=exit windows={windows:?}"));
            return;
        }
    } else {
        if m.windows.iter().take(3).any(|window| *window == 0) && display {
            if m.last_window_creation
                .is_some_and(|last| last.elapsed() < Duration::from_secs(5))
            {
                return;
            }
            m.last_window_creation = Some(Instant::now());
            drop(m);
            for label in ["capsule", "detail", "credit"] {
                if let Err(error) = create_window(app, shared, label) {
                    diagnostics::record(format!(
                        "window_create_failed label={label} error={error}"
                    ));
                    let mut m = shared.inner.lock().unwrap();
                    hide_all(&mut m);
                    forget_windows(&mut m, 0..3);
                    drop(m);
                    for label in ["credit", "detail", "capsule"] {
                        if let Some(window) = app.get_webview_window(label) {
                            let _ = window.destroy();
                        }
                    }
                    return;
                }
            }
            diagnostics::record("lifecycle_start");
            return;
        }
    }
    let was_detail = m.detail_visible;
    let was_credit = m.credit_visible;
    let signature = (
        domain::quota_freshness(
            m.snapshot.as_ref().map(|s| s.fetched_at),
            m.quota_failed,
            epoch_now(),
        )
        .to_string(),
        domain::credit_count(m.snapshot.as_ref(), epoch_now()),
        active_credits(&m).len(),
        epoch_now() / 60,
    );
    let data_changed = m.last_data_signature.as_ref() != Some(&signature);
    m.last_data_signature = Some(signature);
    if display {
        layout(&mut m, &app);
    }
    let flyout_changed = was_detail != m.detail_visible || was_credit != m.credit_visible;
    drop(m);
    if flyout_changed || data_changed {
        let _ = app.emit("state-updated", ());
    }
}

fn update_host_frame(m: &mut Model, frame: Option<(i32, i32, i32, i32)>) {
    let Some(frame) = frame else { return };
    if m.last_host_frame.is_some_and(|old| old != frame) {
        // Preserve the known sidebar width while the accessibility tree catches
        // up. UIA replaces this provisional point with the verified new bounds.
        if let (Some((x, y)), Some(source)) = (&mut m.anchor, m.anchor_frame) {
            *x += frame.0 - source.0;
            *y += (frame.1 + frame.3) - (source.1 + source.3);
            for nav in [&mut m.navigation, &mut m.sidebar].into_iter().flatten() {
                nav.0 += frame.0 - source.0;
                nav.1 += frame.1 - source.1;
                nav.3 += frame.3 - source.3;
            }
            m.anchor_frame = Some(frame);
        }
        m.anchor_generation += 1;
        m.pending_anchor = None;
        m.anchor_samples = 0;
        m.missing_anchor_samples = 0;
        diagnostics::record(format!(
            "host_geometry rect={},{},{},{} generation={}",
            frame.0, frame.1, frame.2, frame.3, m.anchor_generation
        ));
    }
    m.last_host_frame = Some(frame);
}

fn update_menu_departure(m: &mut Model, inside: bool, now: Instant) {
    let (entered, left_at, close) = domain::menu_departure(
        m.menu_entered,
        m.menu_shown_at.unwrap_or(now),
        m.menu_left_at,
        inside,
        now,
    );
    m.menu_entered = entered;
    m.menu_left_at = left_at;
    if close {
        diagnostics::record(format!("menu_hide pointer_exit entered={entered}"));
        close_menu(m, m.menu_request_id);
    }
}

fn expire_pending_menu(m: &mut Model, now: Instant) -> bool {
    if m.menu_target.is_some()
        && m.menu_requested_at
            .is_some_and(|at| now.saturating_duration_since(at) >= Duration::from_secs(10))
    {
        diagnostics::record(format!(
            "menu_hide reason=timeout request_id={}",
            m.menu_request_id
        ));
        close_menu(m, m.menu_request_id);
        return true;
    }
    false
}

fn track_menu_frame(shared: &Arc<Shared>, app: &AppHandle) {
    let mut m = shared.inner.lock().unwrap();
    expire_pending_menu(&mut m, Instant::now());
    if m.menu_visible && m.menu_from_capsule {
        if let Some(capsule) = m.last_capsule {
            let point = (capsule.0 + capsule.2 / 2, capsule.1 + capsule.3 / 2);
            if let Some(monitor) = native::monitor_at(point) {
                let dpi = native::dpi_at(point);
                let mut avoid = vec![capsule];
                if !m.settings.always_on_top {
                    avoid.extend(m.navigation);
                }
                if let Some(rect) = domain::place_popup(
                    capsule,
                    (domain::dip_to_px(190.0, dpi), domain::dip_to_px(116.0, dpi)),
                    popup_area(&m, monitor.area, dpi),
                    &avoid,
                    domain::dip_to_px(6.0, dpi),
                ) {
                    resize_move(app, "menu", m.windows[3], rect.0, rect.1, rect.2, rect.3);
                } else {
                    let request_id = m.menu_request_id;
                    close_menu(&mut m, request_id);
                }
            }
        }
    }
    if m.windows[3] != 0
        && (!native::is_window(m.windows[3]) || (m.ready_timeout[3] && m.menu_target.is_some()))
    {
        forget_windows(&mut m, 3..4);
        drop(m);
        if let Some(window) = app.get_webview_window("menu") {
            let _ = window.destroy();
        }
        m = shared.inner.lock().unwrap();
    }
    if m.menu_target.is_some() && m.windows[3] == 0 {
        drop(m);
        if let Err(error) = create_window(app, shared, "menu") {
            diagnostics::record(format!("menu_create_failed error={error}"));
        }
        return;
    }
    if m.menu_target.is_some() && !m.ready[3] && m.menu_ready_request != m.menu_request_id {
        m.menu_ready_request = m.menu_request_id;
        let _ = app.emit_to("menu", "retry-ready", ());
    }
    let mut menu_opened = false;
    if let Some((x, y, width, height)) = m.menu_target {
        if resize_move(&app, "menu", m.windows[3], x, y, width, height) && m.ready[3] {
            let raised = native::raise(m.windows[3]);
            diagnostics::record(format!(
                "menu_raise accepted={raised} rect={x},{y},{width},{height}"
            ));
            if raised {
                let now = Instant::now();
                m.menu_visible = true;
                m.menu_target = None;
                m.menu_requested_at = None;
                m.menu_left_at = None;
                m.menu_shown_at = Some(now);
                m.menu_entered = false;
                m.menu_observe_at = Some(now);
                menu_opened = true;
            }
        } else if !m.menu_resize_failed_logged {
            diagnostics::record(format!(
                "menu_resize_pending rect={x},{y},{width},{height} client={:?}",
                native::client_size(m.windows[3])
            ));
            m.menu_resize_failed_logged = true;
        }
    }
    if let Some(shown_at) = m.menu_observe_at {
        if shown_at.elapsed() >= Duration::from_millis(200) {
            diagnostics::record(format!(
                "menu_observe visible={} position={:?} client={:?} owner={} topmost={}",
                native::is_visible(m.windows[3]),
                native::position(m.windows[3]),
                native::client_size(m.windows[3]),
                native::owner(m.windows[3]),
                native::is_topmost(m.windows[3])
            ));
            m.menu_observe_at = None;
        }
    }
    if m.menu_visible && m.menu_target.is_none() {
        let inside = native::cursor()
            .zip(native::window_rect(m.windows[3]))
            .is_some_and(|(point, rect)| {
                domain::menu_pointer_inside(
                    point,
                    (
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                    ),
                    (m.menu_from_capsule && m.capsule_visible)
                        .then_some(m.last_capsule)
                        .flatten(),
                )
            });
        update_menu_departure(&mut m, inside, Instant::now());
    }
    let release_menu =
        m.owner == 0 && m.windows[3] != 0 && !m.menu_visible && m.menu_target.is_none();
    if release_menu {
        forget_windows(&mut m, 3..4);
    }
    drop(m);
    if release_menu {
        if let Some(window) = app.get_webview_window("menu") {
            let _ = window.destroy();
        }
    }
    if menu_opened {
        let _ = app.emit("state-updated", ());
    }
}

fn create_window(app: &AppHandle, shared: &Arc<Shared>, label: &str) -> Result<(), String> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|config| config.label == label)
        .ok_or("window config missing")?;
    let existing = app.get_webview_window(label);
    let new = existing.is_none();
    let window = if let Some(window) = existing {
        window
    } else {
        let topmost = label == "menu" || shared.inner.lock().unwrap().settings.always_on_top;
        tauri::WebviewWindowBuilder::from_config(app, config)
            .map_err(|error| error.to_string())?
            .always_on_top(topmost)
            .focused(false)
            .build()
            .map_err(|error| error.to_string())?
    };
    let result = (|| -> Result<(), String> {
        let hwnd = window.hwnd().map_err(|error| error.to_string())?.0 as isize;
        native::make_nonactivating(hwnd).map_err(|error| error.to_string())?;
        // Consume STARTF_USESHOWWINDOW while still hidden. Later ShowWindow calls
        // must honor SW_SHOWNOACTIVATE even when the process launched with SW_HIDE.
        native::hide(hwnd);
        window
            .set_background_color(Some(tauri::window::Color(0, 0, 0, 0)))
            .map_err(|error| error.to_string())?;
        window
            .with_webview(|webview| unsafe {
                let result = webview
                    .controller()
                    .CoreWebView2()
                    .and_then(|core| core.Settings())
                    .and_then(|settings| settings.SetAreDefaultContextMenusEnabled(false));
                diagnostics::record(format!(
                    "webview_browser_menu_disabled success={}",
                    result.is_ok()
                ));
            })
            .map_err(|error| error.to_string())?;
        let mut m = shared.inner.lock().unwrap();
        let index = ["capsule", "detail", "credit", "menu"]
            .iter()
            .position(|value| *value == label)
            .ok_or("window label invalid")?;
        let owner = if label == "menu" {
            0
        } else {
            domain::badge_owner(m.owner, m.settings.always_on_top)
        };
        native::bind_owner(hwnd, owner);
        if !native::set_topmost(hwnd, label == "menu" || m.settings.always_on_top) {
            return Err(format!("{label} topmost state did not change"));
        }
        m.windows[index] = hwnd;
        m.ready[index] = false;
        m.created_at[index] = Some(Instant::now());
        m.ready_timeout[index] = false;
        if index == 0 {
            m.last_capsule = None;
        }
        native::log_window(label, hwnd);
        diagnostics::record(format!("window_created label={label} hwnd={hwnd}"));
        drop(m);
        if !new {
            let _ = app.emit_to(label, "retry-ready", ());
        }
        Ok(())
    })();
    finish_initialization(result, new, || {
        let _ = window.destroy();
    })
}

fn probe_anchor(shared: Arc<Shared>) {
    let Ok(automation) = uiautomation::UIAutomation::new() else {
        return;
    };
    let mut probe = native::AnchorProbe::new();
    let mut last_scan = Instant::now() - Duration::from_secs(5);
    let mut scan_owner = 0;
    let mut scan_generation = 0;
    let mut missing_scans = 0u32;
    let mut recovery_until = Instant::now();
    let mut had_anchor = false;
    let mut was_recovering = false;
    loop {
        let (owner, dragging, generation) = {
            let m = shared.inner.lock().unwrap();
            (m.owner, m.drag.is_some(), m.anchor_generation)
        };
        if dragging {
            thread::sleep(Duration::from_millis(250));
            continue;
        }
        if owner != 0 && !native::is_minimized(owner) {
            if owner != scan_owner || generation != scan_generation {
                scan_owner = owner;
                scan_generation = generation;
                probe = native::AnchorProbe::new();
                missing_scans = 0;
                had_anchor = false;
                recovery_until = Instant::now() + Duration::from_secs(2);
                was_recovering = true;
                last_scan = Instant::now() - Duration::from_secs(60);
            }
            let sampled_frame = native::host_frame(owner);
            let mut anchor = probe.read_cached(&automation, owner);
            if anchor.is_none() && had_anchor {
                recovery_until = Instant::now() + Duration::from_secs(2);
                was_recovering = true;
                missing_scans = 0;
                last_scan = Instant::now() - Duration::from_secs(60);
            }
            let recovering = Instant::now() < recovery_until;
            if (anchor.is_none() || !probe.has_avatar())
                && domain::anchor_scan_due(
                    Instant::now(),
                    last_scan,
                    recovery_until,
                    was_recovering,
                    missing_scans,
                )
            {
                let started = Instant::now();
                anchor = probe.discover(&automation, owner);
                diagnostics::record(format!(
                    "anchor_discover found={} duration_ms={}",
                    anchor.is_some(),
                    started.elapsed().as_millis()
                ));
                missing_scans = if anchor.is_some() || recovering {
                    0
                } else {
                    missing_scans + 1
                };
                last_scan = Instant::now();
            }
            had_anchor = anchor.is_some();
            was_recovering = recovering;
            let frame_after = native::host_frame(owner);
            let sample = AnchorSample {
                owner,
                generation,
                frame: sampled_frame.filter(|frame| Some(*frame) == frame_after),
                point: anchor,
            };
            let mut m = shared.inner.lock().unwrap();
            let committed = commit_anchor_sample(
                &mut m,
                sample,
                native::host_frame(owner),
                Instant::now(),
                recovery_until,
            );
            if committed {
                m.navigation = probe.navigation;
                m.sidebar = probe.sidebar;
                if anchor.is_some() {
                    m.avatar_diameter = probe.avatar_diameter();
                }
            }
        }
        thread::sleep(Duration::from_millis(250));
    }
}

struct AnchorSample {
    owner: isize,
    generation: u64,
    frame: Option<(i32, i32, i32, i32)>,
    point: Option<(i32, i32)>,
}

fn commit_anchor_sample(
    m: &mut Model,
    sample: AnchorSample,
    current_frame: Option<(i32, i32, i32, i32)>,
    now: Instant,
    until: Instant,
) -> bool {
    if m.owner != sample.owner
        || m.anchor_generation != sample.generation
        || sample.frame.is_none()
        || sample.frame != current_frame
    {
        return false;
    }
    if m.anchor.is_some() {
        let (point, misses) = domain::follow_anchor_during_recovery(
            m.anchor,
            m.missing_anchor_samples,
            sample.point,
            now,
            until,
        );
        m.anchor = point;
        m.missing_anchor_samples = misses;
    } else {
        let (pending, samples, ready) =
            domain::stable_anchor(m.pending_anchor, m.anchor_samples, sample.point);
        m.pending_anchor = pending;
        m.anchor_samples = samples;
        m.anchor = ready;
    }
    if sample.point.is_some() && m.anchor.is_some() {
        m.anchor_frame = sample.frame;
    }
    if m.anchor.is_none() {
        m.anchor_frame = None;
    }
    true
}

fn finish_drag(m: &mut Model) -> Option<Settings> {
    let Some(drag) = m.drag.take() else {
        return None;
    };
    diagnostics::record(format!(
        "drag_end start={:?} requested={:?} actual={:?}",
        drag.window,
        drag.last,
        native::position(m.windows[0])
    ));
    m.last_capsule = Some((drag.last.0, drag.last.1, drag.size.0, drag.size.1));
    if m.settings.always_on_top {
        m.settings.global_position = native::global_position(drag.last);
        return Some(m.settings.clone());
    }
    {
        let offset = domain::drag_window_offset(
            (m.settings.offset_x, m.settings.offset_y),
            drag.window,
            drag.last,
            drag.start_dpi,
            native::dpi(m.windows[0]),
            m.anchor
                .map(native::dpi_at)
                .unwrap_or_else(|| native::dpi_at(drag.window)),
        );
        m.settings.offset_x = offset.0;
        m.settings.offset_y = offset.1;
        Some(m.settings.clone())
    }
}

#[tauri::command]
fn get_state(state: State<'_, Arc<Shared>>) -> Value {
    let mut m = state.inner.lock().unwrap();
    state_value(&mut m)
}

fn state_value(m: &mut Model) -> Value {
    let freshness = domain::quota_freshness(
        m.snapshot.as_ref().map(|s| s.fetched_at),
        m.quota_failed,
        epoch_now(),
    );
    let unavailable = freshness == "unavailable";
    if m.detail_visible {
        let candidate = m.settings.reminder_state.credit_hint(
            m.snapshot.as_ref(),
            freshness == "fresh",
            epoch_now(),
        );
        if m.detail_credit_hint != candidate {
            m.detail_credit_hint = candidate;
            m.detail_rendered_at = None;
        }
    }
    let snapshot = if unavailable {
        None
    } else {
        m.snapshot.as_ref()
    };
    let weekly_exhausted = snapshot
        .and_then(|s| s.weekly.as_ref())
        .is_some_and(|w| w.remaining <= 0.0);
    let five = snapshot.and_then(|s| s.five_hour.as_ref());
    let weekly = snapshot.and_then(|s| s.weekly.as_ref());
    let remaining = if weekly_exhausted {
        Some(0.0)
    } else {
        five.or(weekly).map(|w| w.remaining)
    };
    let credits = if unavailable {
        Vec::new()
    } else {
        active_credits(&m)
    };
    let hints = m.settings.reminder_state.hints(
        snapshot,
        freshness == "fresh",
        epoch_now(),
        m.detail_credit_hint.as_ref(),
    );
    json!({
        "hintLevel": hints.level,
        "hintMessages": hints.messages,
        "creditHint": m.detail_credit_hint,
        "detailSession": m.detail_session,
        "detailConstrained": m.detail_constrained,
        "quotaMode": m.quota_mode,
        "planLabel": m.plan_label,
        "countdown": reminders::countdown(five.or(weekly).and_then(|w| w.resets_at), epoch_now()),
        "expiringResetEnabled": m.reset_view.enabled,
        "expiringResetStatus": m.reset_view.status,
        "expiringResetLast": m.reset_view.last,
        "updatedAt": reminders::updated_at(m.snapshot.as_ref().map(|s| s.fetched_at)),
        "theme": m.settings.theme,
        "capsule": domain::capsule_text(remaining),
        "fiveHour": five.map(|w| w.remaining),
        "weekly": weekly.map(|w| w.remaining),
        "fiveReset": domain::reset_display(five.and_then(|w| w.resets_at), false, epoch_now()),
        "weekReset": domain::reset_display(weekly.and_then(|w| w.resets_at), true, epoch_now()),
        "weeklyExhausted": weekly_exhausted,
        "progressBand": remaining.map(domain::progress_band).unwrap_or("unknown"),
        "credits": credits.iter().map(|c| json!({"id":c.id,"expiresAt":c.expires_at})).collect::<Vec<_>>(),
        "creditCount": domain::credit_count(snapshot, epoch_now()),
        "quotaStatus": if m.quota_status.is_empty() && five.is_none() && weekly.is_none() { "当前账号未返回可显示的额度窗口" } else { &m.quota_status },
        "creditOpen": m.credit_open,
        "startup": m.settings.start_with_windows,
        "topmost": m.settings.always_on_top,
        "freshness": freshness,
        "fetchedAt": m.snapshot.as_ref().map(|s| s.fetched_at),
        "diagnosticsHealthy": diagnostics::healthy(),
        "defaultCursor": diagnostics::default_cursor(),
        "menuRequestId": m.menu_request_id,
    })
}

fn request_missing_refresh(m: &mut Model, at: Instant) -> bool {
    let recent = !m.quota_failed
        && m.snapshot
            .as_ref()
            .is_some_and(|s| (0..15).contains(&epoch_now().saturating_sub(s.fetched_at)))
        && m.snapshot
            .as_ref()
            .is_some_and(|s| s.five_hour.is_some() || s.weekly.is_some());
    if recent
        || m.last_missing_refresh
            .is_some_and(|last| at.saturating_duration_since(last) < Duration::from_secs(15))
    {
        return false;
    }
    m.last_missing_refresh = Some(at);
    true
}

#[tauri::command]
fn sync_webview_scale(pixel_ratio: f64, window: tauri::WebviewWindow) {
    if !pixel_ratio.is_finite() || pixel_ratio <= 0.0 {
        return;
    }
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    let dpi = native::dpi(hwnd.0 as isize);
    let label = window.label().to_owned();
    let _ = window.with_webview(move |webview| unsafe {
        let controller = webview.controller();
        let mut zoom = 1.0;
        if controller.ZoomFactor(&mut zoom).is_ok() {
            if let Some(next) = domain::aligned_webview_zoom(dpi, pixel_ratio, zoom) {
                let success = controller.SetZoomFactor(next).is_ok();
                diagnostics::record(format!("webview_scale label={label} dpi={dpi} viewport={pixel_ratio} actual={zoom} requested={next} success={success}"));
            }
        }
    });
}

#[tauri::command]
fn report_capsule_layout(
    frame: [f64; 4],
    capsule: [f64; 4],
    viewport: [f64; 3],
    window: tauri::WebviewWindow,
) {
    diagnostics::record(format!(
        "capsule_layout frame={},{},{},{} capsule={},{},{},{} viewport={},{},{}",
        frame[0],
        frame[1],
        frame[2],
        frame[3],
        capsule[0],
        capsule[1],
        capsule[2],
        capsule[3],
        viewport[0],
        viewport[1],
        viewport[2]
    ));
    if let Ok(hwnd) = window.hwnd() {
        native::log_window(window.label(), hwnd.0 as isize);
    }
}

#[tauri::command]
fn set_input_regions(buttons: Vec<[f64; 4]>, draggable: bool, window: tauri::WebviewWindow) {
    if let Ok(hwnd) = window.hwnd() {
        input::set_regions(
            hwnd.0 as isize,
            buttons,
            draggable && window.label() == "capsule",
        );
    }
}

#[tauri::command]
fn report_detail_height(
    height: f64,
    credit_hint: Option<reminders::CreditReminder>,
    detail_session: u64,
    state: State<'_, Arc<Shared>>,
    window: tauri::WebviewWindow,
) {
    if window.label() == "detail" && height.is_finite() && (80.0..=600.0).contains(&height) {
        let mut m = state.inner.lock().unwrap();
        m.detail_content_height = Some(height);
        if m.detail_session == detail_session
            && m.detail_visible
            && m.detail_credit_hint.is_some()
            && m.detail_credit_hint == credit_hint
        {
            m.detail_rendered_at.get_or_insert_with(Instant::now);
        }
    }
}

#[tauri::command]
fn window_ready(window: tauri::WebviewWindow, state: State<'_, Arc<Shared>>) -> bool {
    let Some(index) = ["capsule", "detail", "credit", "menu"]
        .iter()
        .position(|label| *label == window.label())
    else {
        return false;
    };
    let Ok(hwnd) = window.hwnd() else {
        return false;
    };
    let mut m = state.inner.lock().unwrap();
    if m.windows[index] != hwnd.0 as isize {
        return false;
    }
    if native::guard_webview_children(hwnd.0 as isize).is_err() {
        return false;
    }
    if !m.ready[index] {
        let handle = window.app_handle().clone();
        let label = window.label().to_string();
        let event = format!("native-input-{label}");
        if input::attach(hwnd.0 as isize, move |input| {
            let _ = handle.emit_to(&label, &event, input);
        })
        .is_err()
        {
            return false;
        }
    }
    m.ready[index] = true;
    m.ready_timeout[index] = false;
    diagnostics::record(format!(
        "window_ready label={} hwnd={}",
        window.label(),
        hwnd.0 as isize
    ));
    native::log_window(window.label(), hwnd.0 as isize);
    true
}

#[tauri::command]
fn cycle_theme(delta: i32, state: State<'_, Arc<Shared>>, app: AppHandle) {
    let mut m = state.inner.lock().unwrap();
    let now = Instant::now();
    if !domain::accept_theme_wheel(m.last_theme_change, now) {
        return;
    }
    m.last_theme_change = Some(now);
    m.settings.theme = domain::cycle_theme(m.settings.theme, delta);
    let settings = m.settings.clone();
    let _ = settings::save(&settings);
    drop(m);
    sync_tray(&app, &settings);
    let _ = app.emit("state-updated", ());
}

#[tauri::command]
fn reset_position(from_capsule: Option<bool>, state: State<'_, Arc<Shared>>) {
    let mut m = state.inner.lock().unwrap();
    if let Some(settings) = reset_position_model(&mut m, from_capsule.unwrap_or(false)) {
        let _ = settings::save(&settings);
    }
}

fn reset_position_model(m: &mut Model, _from_capsule: bool) -> Option<Settings> {
    if m.settings.always_on_top {
        let point = m
            .last_capsule
            .map(|(x, y, w, h)| (x + w / 2, y + h / 2))
            .or_else(native::cursor)
            .unwrap_or((0, 0));
        if let Some(monitor) = native::monitor_at(point) {
            let (x, y, _, _) = domain::global_frame(None, monitor.area, monitor.dpi);
            m.settings.global_position = native::global_position((x, y));
        }
    } else {
        domain::reset_position(&mut m.settings);
    }
    Some(m.settings.clone())
}

#[tauri::command]
fn toggle_startup(state: State<'_, Arc<Shared>>, app: AppHandle) -> bool {
    change_startup(state.inner(), &app)
}

fn change_startup(state: &Arc<Shared>, app: &AppHandle) -> bool {
    let desired = !state.inner.lock().unwrap().settings.start_with_windows;
    if settings::set_startup(desired).is_ok() {
        let mut m = state.inner.lock().unwrap();
        m.settings.start_with_windows = desired;
        let settings = m.settings.clone();
        let _ = settings::save(&settings);
        drop(m);
        sync_tray(app, &settings);
        let _ = app.emit("state-updated", ());
    }
    state.inner.lock().unwrap().settings.start_with_windows
}

#[tauri::command]
fn toggle_topmost(state: State<'_, Arc<Shared>>, app: AppHandle) -> Result<bool, String> {
    change_topmost(state.inner(), &app)
}

fn change_topmost(state: &Arc<Shared>, app: &AppHandle) -> Result<bool, String> {
    let (desired, owner, windows) = {
        let m = state.inner.lock().unwrap();
        (!m.settings.always_on_top, m.owner, m.windows)
    };
    diagnostics::record(format!("topmost_request enabled={desired} owner={owner}"));
    if let Err(error) = apply_badge_mode(windows, owner, desired) {
        let _ = apply_badge_mode(windows, owner, !desired);
        diagnostics::record(format!("topmost_failed {error}"));
        return Err(error);
    }
    let mut m = state.inner.lock().unwrap();
    let previous = m.settings.clone();
    m.settings.always_on_top = desired;
    hide_flyouts(&mut m);
    m.capsule_visible = native::is_visible(windows[0]);
    if desired && m.settings.global_position.is_none() {
        if let Some((x, y)) = native::position(windows[0]) {
            m.settings.global_position = native::global_position((x, y));
        }
    }
    if let Err(error) = settings::save(&m.settings) {
        m.settings = previous;
        drop(m);
        let _ = apply_badge_mode(windows, owner, !desired);
        diagnostics::record(format!("topmost_save_failed {error}"));
        return Err(error);
    }
    let settings = m.settings.clone();
    drop(m);
    sync_tray(app, &settings);
    diagnostics::record(format!(
        "topmost_applied enabled={desired} owner={} visible={}",
        native::owner(windows[0]),
        native::is_visible(windows[0])
    ));
    let _ = app.emit("state-updated", ());
    Ok(desired)
}

fn sync_tray(app: &AppHandle, settings: &Settings) {
    if let Some(tray) = app.try_state::<tray::TrayHandle>() {
        let shared = app.state::<Arc<Shared>>();
        let reset = shared.inner.lock().unwrap().reset_view.clone();
        tray.reset_details(reset.hint_lines());
        tray.reset_pending(shared.reset_authorize.load(Ordering::Acquire));
        tray.sync(
            settings.start_with_windows,
            settings.always_on_top,
            reset.enabled,
            popup_palette(settings),
            update_window::notice(app),
        );
    }
}

fn popup_palette(settings: &Settings) -> usize {
    match settings.theme {
        domain::Theme::Liquid => 0,
        domain::Theme::Frost => 3,
        domain::Theme::System => popup::system_palette(),
    }
}

fn retain_quota(host: bool, authorized: bool, authorizing: bool) -> bool {
    host || authorized || authorizing
}

fn change_expiring_reset(shared: &Arc<Shared>, app: &AppHandle) {
    if shared.reset_authorize.load(Ordering::Acquire) {
        return;
    }
    let (enabled, scope) = {
        let m = shared.inner.lock().unwrap();
        (m.reset_view.enabled, m.reset_scope.clone())
    };
    if enabled {
        // Synchronize only the send boundary, never hold this gate for a reply.
        {
            let _gate = shared.reset_send_gate.lock().unwrap();
            shared.reset_stopped.store(true, Ordering::Release);
        }
        shared.reset_authorize.store(false, Ordering::Release);
        let result = scope
            .ok_or_else(|| "当前账号尚未确认".to_string())
            .and_then(|scope| {
                let store = expiring_reset::Store::local()?;
                store.set_enabled(&scope, false)?;
                store.background()
            });
        if let Ok(background) = &result {
            shared
                .reset_background
                .store(*background, Ordering::Release);
        }
        let mut m = shared.inner.lock().unwrap();
        m.reset_view.enabled = result.is_err();
        m.reset_view.status = match &result {
            Ok(_) => "已关闭；此前未决请求需核查官方状态".into(),
            Err(_) => "本会话已停止，关闭未保存；请稍后重试关闭".into(),
        };
        drop(m);
        if result.is_err() {
            expiring_reset::show_error("本会话已停止新兑换，但未能保存关闭状态。请在在途请求结束后重试；重启可能恢复原授权。已发送请求仍会核实结果。");
        }
    } else if !shared.reset_authorize.swap(true, Ordering::AcqRel) {
        shared.reset_background.store(true, Ordering::Release);
        shared.inner.lock().unwrap().reset_view.status = "正在读取当前账号以确认授权".into();
    }
    shared.quota_refresh.store(true, Ordering::Release);
    let settings = shared.inner.lock().unwrap().settings.clone();
    sync_tray(app, &settings);
    let _ = app.emit("state-updated", ());
}

#[tauri::command]
fn hide_menu(request_id: u64, state: State<'_, Arc<Shared>>) {
    close_menu(&mut state.inner.lock().unwrap(), request_id);
}

fn close_menu(m: &mut Model, request_id: u64) {
    if request_id != m.menu_request_id || (!m.menu_visible && m.menu_target.is_none()) {
        return;
    }
    diagnostics::record("menu_hide command");
    native::hide(m.windows[3]);
    m.menu_visible = false;
    m.menu_target = None;
    m.menu_requested_at = None;
    m.menu_left_at = None;
    m.menu_shown_at = None;
    m.menu_observe_at = None;
    m.detail_hover_blocked = true;
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg(test)]
enum MenuSource {
    Tray,
    Capsule,
}

fn popup_area(m: &Model, work: domain::Rect, dpi: u32) -> domain::Rect {
    if m.settings.always_on_top {
        return work;
    }
    let Some((x, y, w, h)) = native::host_frame(m.owner) else {
        return work;
    };
    let inset = domain::dip_to_px(8.0, dpi);
    (
        work.0.max(x + inset),
        work.1.max(y + inset),
        work.2.min(x + w - inset),
        work.3.min(y + h - inset),
    )
}

// Keep the previous WebView menu model for lifecycle regression comparisons.
#[cfg(test)]
fn request_menu(m: &mut Model, point: (i32, i32), source: MenuSource) {
    m.menu_request_id = m.menu_request_id.wrapping_add(1);
    let dpi = native::dpi_at(point);
    let (width, height) = (domain::dip_to_px(190.0, dpi), domain::dip_to_px(116.0, dpi));
    let (x, y) = native::clamp_to_work_area(
        point.0 - width + domain::dip_to_px(16.0, dpi),
        point.1 - height + domain::dip_to_px(8.0, dpi),
        width,
        height,
        point,
    );
    let target = if let (Some(capsule), Some(monitor)) = (m.last_capsule, native::monitor_at(point))
    {
        let mut avoid = vec![capsule];
        if source == MenuSource::Capsule && !m.settings.always_on_top {
            avoid.extend(m.navigation);
        }
        domain::place_popup(
            if source == MenuSource::Capsule {
                capsule
            } else {
                (point.0, point.1, 1, 1)
            },
            (width, height),
            if source == MenuSource::Capsule {
                popup_area(m, monitor.area, dpi)
            } else {
                monitor.area
            },
            &avoid,
            domain::dip_to_px(6.0, dpi),
        )
    } else {
        Some((x, y, width, height))
    };
    hide_flyouts(m);
    m.menu_target = target;
    m.menu_requested_at = Some(Instant::now());
    m.menu_origin = Some(point);
    m.menu_from_capsule = source == MenuSource::Capsule;
    m.menu_left_at = None;
    m.menu_entered = false;
    m.menu_shown_at = None;
    m.menu_observe_at = None;
    m.menu_resize_failed_logged = false;
    diagnostics::record(format!(
        "menu_request source={} request_id={} origin={},{} target={x},{y},{width},{height}",
        if source == MenuSource::Tray {
            "tray"
        } else {
            "capsule"
        },
        m.menu_request_id,
        point.0,
        point.1
    ));
}

#[tauri::command]
fn open_capsule_menu(state: State<'_, Arc<Shared>>, app: AppHandle) {
    if let Some(point) = native::cursor() {
        let mut m = state.inner.lock().unwrap();
        hide_flyouts(&mut m);
        if let Some(tray) = app.try_state::<tray::TrayHandle>() {
            tray.open(point, m.last_capsule, false);
        }
    }
}

#[tauri::command]
fn open_settings(state: State<'_, Arc<Shared>>, app: AppHandle) {
    if let Some(point) = native::cursor() {
        let mut m = state.inner.lock().unwrap();
        hide_flyouts(&mut m);
        if let Some(tray) = app.try_state::<tray::TrayHandle>() {
            tray.open(point, m.last_capsule, true);
        }
    }
}

#[tauri::command]
fn exit_app(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
fn toggle_credit(state: State<'_, Arc<Shared>>, app: AppHandle) -> bool {
    let mut m = state.inner.lock().unwrap();
    if !m.detail_visible || active_credits(&m).is_empty() {
        return false;
    }
    m.credit_open = !m.credit_open;
    if !m.credit_open {
        native::hide(m.windows[2]);
        m.credit_visible = false;
    }
    let open = m.credit_open;
    drop(m);
    let _ = app.emit("state-updated", ());
    open
}

#[tauri::command]
fn start_drag(state: State<'_, Arc<Shared>>) {
    let mut m = state.inner.lock().unwrap();
    if !m.capsule_visible {
        return;
    }
    let (Some(cursor), Some(window), Some(size)) = (
        native::cursor(),
        native::position(m.windows[0]),
        native::client_size(m.windows[0]),
    ) else {
        return;
    };
    hide_flyouts(&mut m);
    m.drag = Some(Drag {
        cursor,
        window,
        last: window,
        size,
        start_dpi: native::dpi(m.windows[0]),
    });
    diagnostics::record(format!(
        "drag_start cursor={cursor:?} window={window:?} size={size:?}"
    ));
}

#[tauri::command]
fn stop_drag(state: State<'_, Arc<Shared>>) {
    let mut m = state.inner.lock().unwrap();
    if let Some(settings) = finish_drag(&mut m) {
        let _ = settings::save(&settings);
    }
}

fn main() {
    use windows::core::w;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    let mutex = unsafe { CreateMutexW(None, true, w!("Local\\CodexBadge.SingleInstance")) }
        .expect("single-instance mutex failed");
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            let _ = CloseHandle(mutex);
        }
        return;
    }
    // Inspect prior-run evidence before diagnostics creates its first log.
    let initial_settings = settings::load();
    diagnostics::init();
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            let shared = Arc::new(Shared::default());
            {
                let mut m = shared.inner.lock().unwrap();
                m.settings = initial_settings;
                if settings::save(&m.settings).is_err() {
                    diagnostics::record("celebration_settings_save_failed");
                }
            }
            app.manage(shared.clone());
            match expiring_reset::Store::local().and_then(|s| s.background()) {
                Ok(background) => shared.reset_background.store(background, Ordering::Release),
                Err(error) => {
                    shared.reset_stopped.store(true, Ordering::Release);
                    shared.inner.lock().unwrap().reset_view.status = error;
                }
            }
            app.manage(update_window::Controller::load());
            app.manage(authorization_window::Controller::default());
            let handle = app.handle().clone();
            let tray_shared = shared.clone();
            let native_tray = tray::start(move |action| {
                let shared = tray_shared.clone();
                let callback_app = handle.clone();
                let _ = handle.run_on_main_thread(move || match action {
                    tray::TrayAction::Startup => {
                        change_startup(&shared, &callback_app);
                    }
                    tray::TrayAction::Topmost => {
                        let _ = change_topmost(&shared, &callback_app);
                    }
                    tray::TrayAction::ExpiringReset => {
                        change_expiring_reset(&shared, &callback_app);
                    }
                    tray::TrayAction::CheckUpdate => {
                        if let Err(error) = update_window::open(&callback_app) {
                            diagnostics::record(format!("update_popover_open_failed {error}"));
                        }
                    }
                    tray::TrayAction::Exit => callback_app.exit(0),
                });
            })
            .map_err(std::io::Error::other)?;
            {
                let m = shared.inner.lock().unwrap();
                native_tray.reset_details(m.reset_view.hint_lines());
                native_tray.sync(
                    m.settings.start_with_windows,
                    m.settings.always_on_top,
                    m.reset_view.enabled,
                    popup_palette(&m.settings),
                    update_window::notice(app.handle()),
                );
            }
            app.manage(native_tray);

            thread::spawn({
                let s = shared.clone();
                let handle = app.handle().clone();
                move || track(s, handle)
            });
            thread::spawn({
                let s = shared.clone();
                move || probe_anchor(s)
            });
            let handle = app.handle().clone();
            thread::spawn(move || quota::run(shared, handle));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            authorization_window::get_authorization_state,
            authorization_window::authorization_ready,
            authorization_window::answer_authorization,
            celebration_window::request_celebration,
            celebration_window::celebration_ready,
            celebration_window::celebration_started,
            celebration_window::celebration_failed,
            get_state,
            update_window::get_update_state,
            update_window::update_ready,
            update_window::close_update,
            update_window::retry_update,
            update_window::install_update,
            update_window::drag_update,
            update_window::move_update_drag,
            update_window::end_update_drag,
            updates::open_release,
            report_capsule_layout,
            sync_webview_scale,
            set_input_regions,
            report_detail_height,
            window_ready,
            cycle_theme,
            reset_position,
            toggle_startup,
            toggle_topmost,
            hide_menu,
            exit_app,
            toggle_credit,
            start_drag,
            stop_drag,
            open_capsule_menu,
            open_settings
        ])
        .build(tauri::generate_context!())
        .expect("Codex Badge failed")
        .run(|_app, event| {
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                api.prevent_exit();
            }
        });
    unsafe {
        let _ = CloseHandle(mutex);
    }
}

#[cfg(test)]
mod stability_tests {
    use super::*;
    #[test]
    fn popup_palette_follows_binglan_warm_fog_and_system_choices() {
        let mut settings = Settings::default();
        settings.theme = domain::Theme::Liquid;
        assert_eq!(popup_palette(&settings), 0);
        settings.theme = domain::Theme::Frost;
        assert_eq!(popup_palette(&settings), 3);
        settings.theme = domain::Theme::System;
        assert_eq!(popup_palette(&settings), popup::system_palette());
    }
    #[test]
    fn reset_background_retains_worker_without_retaining_host_webviews() {
        let (retain, display) = domain::host_policy(
            domain::HostObservation::default(),
            false,
            None,
            Instant::now(),
        );
        assert!(!retain && !display);
        assert!(!retain_quota(retain, false, false));
        assert!(retain_quota(retain, true, false));
        assert!(retain_quota(retain, false, true));
        assert!(!display);
    }
    #[test]
    fn hover_refreshes_old_or_failed_readings_but_not_recent_success() {
        let at = Instant::now();
        for (age, failed, expected) in [
            (0, false, false),
            (14, false, false),
            (16, false, true),
            (0, true, true),
        ] {
            let mut m = Model::default();
            m.snapshot = Some(domain::parse_quota(
                &json!({"rateLimits":{"primary":{"usedPercent":10,"windowDurationMins":10080,"resetsAt":epoch_now()+3600}}}),
                epoch_now() - age,
            ));
            m.quota_failed = failed;
            assert_eq!(
                request_missing_refresh(&mut m, at),
                expected,
                "age={age} failed={failed}"
            );
        }
    }
    #[test]
    fn readable_quota_hover_does_not_request_refresh() {
        for minutes in [300, 10080] {
            let mut m = Model::default();
            m.quota_failed = false;
            m.snapshot = Some(domain::parse_quota(
                &json!({"rateLimits":{"primary":{"usedPercent":35,"windowDurationMins":minutes,"resetsAt":epoch_now()+3600}}}),
                epoch_now(),
            ));
            assert!(!request_missing_refresh(&mut m, Instant::now()));
            assert!(m.last_missing_refresh.is_none());
        }
    }
    #[test]
    fn missing_quota_hover_refresh_is_rate_limited_without_changing_status() {
        let mut m = Model::default();
        let at = Instant::now();
        let status = m.quota_status.clone();
        assert!(request_missing_refresh(&mut m, at));
        assert!(!request_missing_refresh(
            &mut m,
            at + Duration::from_secs(14)
        ));
        assert!(request_missing_refresh(
            &mut m,
            at + Duration::from_secs(15)
        ));
        assert_eq!(m.quota_status, status);
    }
    #[test]
    fn weekly_state_unifies_capsule_color_countdown_and_keeps_mode_when_stale() {
        let mut m = Model::default();
        m.quota_mode = "weekly".into();
        m.snapshot = Some(domain::parse_quota(
            &json!({"rateLimits":{"primary":{"usedPercent":31,"windowDurationMins":10080,"resetsAt":epoch_now()+86400}}}),
            epoch_now(),
        ));
        let value = state_value(&mut m);
        assert_eq!(value["capsule"], "69%");
        assert_eq!(value["progressBand"], "green");
        assert_eq!(value["fiveHour"], Value::Null);
        assert!(!value["countdown"].is_null());
        m.quota_failed = true;
        let stale = state_value(&mut m);
        assert_eq!(stale["quotaMode"], "weekly");
        assert_eq!(stale["capsule"], "69%");
        m.snapshot.as_mut().unwrap().fetched_at -= 1801;
        let unavailable = state_value(&mut m);
        assert_eq!(unavailable["quotaMode"], "weekly");
        assert_eq!(unavailable["capsule"], "--");
        assert_eq!(unavailable["weekly"], Value::Null);
    }
    #[test]
    fn detail_view_requires_a_rendered_fresh_credit_and_one_second_of_visibility() {
        let at = Instant::now();
        for (visible, rendered, failed, elapsed, expected) in [
            (true, true, false, 999, false),
            (true, true, false, 1000, true),
            (true, false, false, 2000, false),
            (false, true, false, 2000, false),
            (true, true, true, 2000, false),
        ] {
            let mut m = Model::default();
            m.snapshot = Some(Snapshot {
                five_hour: None,
                weekly: None,
                credits: vec![domain::ResetCredit {
                    id: "a".into(),
                    expires_at: 10000,
                }],
                available_credits: Some(1),
                fetched_at: 100,
            });
            m.detail_visible = visible;
            m.detail_credit_hint =
                m.settings
                    .reminder_state
                    .credit_hint(m.snapshot.as_ref(), true, 100);
            m.detail_rendered_at = rendered.then_some(at);
            m.quota_failed = failed;
            assert_eq!(
                take_credit_view(&mut m, 100, at + Duration::from_millis(elapsed)).is_some(),
                expected
            );
            assert!(
                take_credit_view(&mut m, 100, at + Duration::from_secs(3)).is_none(),
                "closing twice must not consume another view"
            );
        }
    }
    #[test]
    fn resize_rebases_existing_anchor_without_touching_global_settings() {
        let mut m = Model::default();
        m.anchor = Some((344, 900));
        m.anchor_frame = Some((0, 0, 1200, 900));
        m.last_host_frame = Some((0, 0, 1200, 900));
        m.settings.always_on_top = true;
        m.settings.global_position = Some(domain::GlobalPosition {
            device: "saved".into(),
            x_dip: 17.0,
            y_dip: 25.0,
        });
        update_host_frame(&mut m, Some((200, 100, 1400, 1000)));
        assert_eq!(m.anchor, Some((544, 1100)));
        assert_eq!(m.anchor_generation, 1);
        assert_eq!(
            m.settings
                .global_position
                .as_ref()
                .map(|p| (p.x_dip, p.y_dip)),
            Some((17.0, 25.0))
        );
        update_host_frame(&mut m, None);
        update_host_frame(&mut m, Some((200, 100, 1400, 1000)));
        assert_eq!(m.anchor_generation, 1);
        assert_eq!(m.anchor, Some((544, 1100)));
    }

    #[test]
    fn uia_result_for_new_frame_is_never_translated_a_second_time() {
        let mut m = Model::default();
        m.last_host_frame = Some((0, 0, 1200, 900));
        m.anchor = Some((544, 1100));
        m.anchor_frame = Some((200, 100, 1400, 1000));
        update_host_frame(&mut m, Some((200, 100, 1400, 1000)));
        assert_eq!(m.anchor, Some((544, 1100)));
    }
    #[test]
    fn host_motion_keeps_sidebar_and_navigation_in_the_same_coordinate_frame() {
        let old = (100, 100, 1000, 900);
        let next = (150, 200, 1200, 950);
        let mut m = Model {
            last_host_frame: Some(old),
            anchor_frame: Some(old),
            anchor: Some((130, 950)),
            navigation: Some((100, 140, 65, 860)),
            sidebar: Some((100, 140, 425, 860)),
            ..Model::default()
        };
        update_host_frame(&mut m, Some(next));
        assert_eq!(m.navigation, Some((150, 240, 65, 910)));
        assert_eq!(m.sidebar, Some((150, 240, 425, 910)));
        update_host_frame(&mut m, Some(next));
        assert_eq!(m.sidebar, Some((150, 240, 425, 910)));
    }

    #[test]
    fn stale_anchor_samples_leave_current_point_and_frame_unchanged() {
        let mut m = Model::default();
        m.owner = 42;
        m.anchor_generation = 3;
        m.anchor = Some((344, 900));
        let old = (0, 0, 1200, 900);
        let new = (200, 100, 1400, 1000);
        m.anchor_frame = Some(old);
        let now = Instant::now();
        for (owner, generation, frame, current) in [
            (43, 3, Some(new), Some(new)),
            (42, 2, Some(new), Some(new)),
            (42, 3, Some(old), Some(new)),
            (42, 3, None, None),
        ] {
            assert!(!commit_anchor_sample(
                &mut m,
                AnchorSample {
                    owner,
                    generation,
                    frame,
                    point: Some((544, 1100))
                },
                current,
                now,
                now + Duration::from_secs(2),
            ));
            assert_eq!(m.anchor, Some((344, 900)));
            assert_eq!(m.anchor_frame, Some(old));
        }
    }

    #[test]
    fn fresh_sample_committed_before_geometry_update_keeps_its_frame() {
        let mut m = Model::default();
        m.owner = 42;
        m.anchor = Some((344, 900));
        m.anchor_frame = Some((0, 0, 1200, 900));
        m.last_host_frame = m.anchor_frame;
        let new = (200, 100, 1400, 1000);
        let now = Instant::now();
        assert!(commit_anchor_sample(
            &mut m,
            AnchorSample {
                owner: 42,
                generation: 0,
                frame: Some(new),
                point: Some((544, 1100))
            },
            Some(new),
            now,
            now + Duration::from_secs(2),
        ));
        update_host_frame(&mut m, Some(new));
        assert_eq!(m.anchor, Some((544, 1100)));
        assert_eq!(m.anchor_frame, Some(new));
    }

    #[test]
    fn both_modes_accept_capsule_double_click_reset() {
        let mut m = Model::default();
        m.settings.always_on_top = true;
        m.settings.global_position = Some(domain::GlobalPosition {
            device: "saved".into(),
            x_dip: 17.0,
            y_dip: 25.0,
        });
        assert!(reset_position_model(&mut m, true).is_some());
        let global_position = m.settings.global_position.clone();
        m.settings.always_on_top = false;
        m.settings.offset_x = 42.0;
        m.settings.offset_y = -9.0;
        assert!(reset_position_model(&mut m, true).is_some());
        assert_eq!((m.settings.offset_x, m.settings.offset_y), (0.0, 0.0));
        assert_eq!(
            m.settings
                .global_position
                .as_ref()
                .map(|p| (p.x_dip, p.y_dip)),
            global_position.map(|p| (p.x_dip, p.y_dip))
        );
    }
    #[test]
    fn global_capsule_menu_avoids_the_capsule_at_its_opening_point() {
        let mut m = Model::default();
        m.settings.always_on_top = true;
        m.last_capsule = Some((300, 300, 71, 30));
        request_menu(&mut m, (330, 313), MenuSource::Capsule);
        assert!(!domain::rects_intersect(
            m.menu_target.unwrap(),
            m.last_capsule.unwrap()
        ));
    }
    #[test]
    fn failed_badge_frame_does_not_skip_tray_processing() {
        let calls = std::cell::RefCell::new(Vec::new());
        run_tracking_frame(
            || {
                calls.borrow_mut().push("badge_failed");
            },
            || {
                calls.borrow_mut().push("tray");
            },
        );
        assert_eq!(*calls.borrow(), ["badge_failed", "tray"]);
    }
    #[test]
    fn forgetting_capsule_invalidates_hwnd_bound_cache_not_saved_position() {
        let mut m = Model::default();
        m.windows[0] = 123;
        m.ready[0] = true;
        m.last_capsule = Some((1, 2, 71, 30));
        m.created_at[0] = Some(Instant::now());
        forget_windows(&mut m, 0..3);
        assert_eq!(m.last_capsule, None);
        assert_eq!(m.windows[0], 0);
        assert!(!m.ready[0]);
        assert_eq!(m.created_at[0], None);
    }
    #[test]
    fn failed_initialization_cleans_only_new_resources() {
        let removed = std::cell::Cell::new(false);
        assert!(finish_initialization(Err::<(), _>("denied"), true, || removed.set(true)).is_err());
        assert!(removed.get());
        removed.set(false);
        assert!(finish_initialization(Ok::<(), &str>(()), true, || removed.set(true)).is_ok());
        assert!(!removed.get());
        assert!(
            finish_initialization(Err::<(), _>("denied"), false, || removed.set(true)).is_err()
        );
        assert!(!removed.get());
    }
    #[test]
    fn update_popover_can_subscribe_to_core_events() {
        let capability: Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        assert!(capability["windows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w == "update"));
    }
    #[test]
    fn popup_configs_never_request_initial_focus() {
        let config: tauri::Config =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config.app.windows.len(), 6);
        assert!(config.app.windows.iter().all(|w| !w.focus
            && (!w.focusable || matches!(w.label.as_str(), "update" | "authorization"))
            && !w.visible
            && !w.create));
    }
    #[test]
    fn normal_backend_opens_capsule_menu_and_old_close_cannot_hide_new_request() {
        let mut m = Model::default();
        request_menu(&mut m, (300, 300), MenuSource::Capsule);
        assert!(m.menu_target.is_some());
        for _ in 0..50 {
            request_menu(&mut m, (300, 300), MenuSource::Tray);
        }
        assert_eq!(m.menu_request_id, 51);
        assert!(!m.menu_entered);
        close_menu(&mut m, 50);
        assert!(m.menu_target.is_some());
        close_menu(&mut m, 51);
        assert!(m.menu_target.is_none());
    }

    #[test]
    fn pending_menu_prevents_hover_detail_and_close_requires_leave_then_reenter() {
        let mut m = Model::default();
        request_menu(&mut m, (300, 300), MenuSource::Tray);
        assert!(!detail_hover_inside(&mut m, true, false, false));
        m.menu_visible = true;
        m.menu_target = None;
        assert!(!detail_hover_inside(&mut m, true, false, false));
        let request_id = m.menu_request_id;
        close_menu(&mut m, request_id);
        assert!(!detail_hover_inside(&mut m, true, false, false));
        assert!(!detail_hover_inside(&mut m, false, false, false));
        assert!(detail_hover_inside(&mut m, true, false, false));
    }

    #[test]
    fn automatic_menu_close_also_blocks_detail_until_hover_rearms() {
        let now = Instant::now();
        let mut m = Model::default();
        m.menu_visible = true;
        m.menu_entered = true;
        m.menu_shown_at = Some(now - Duration::from_secs(2));
        m.menu_left_at = Some(now - Duration::from_millis(301));
        update_menu_departure(&mut m, false, now);
        assert!(!m.menu_visible);
        assert!(!detail_hover_inside(&mut m, true, false, false));
        assert!(!detail_hover_inside(&mut m, false, false, false));
        assert!(detail_hover_inside(&mut m, true, false, false));
    }

    #[test]
    fn failed_menu_show_expires_without_timing_out_open_or_newer_menu() {
        let mut m = Model::default();
        request_menu(&mut m, (300, 300), MenuSource::Tray);
        let first = m.menu_requested_at.unwrap();
        assert!(!expire_pending_menu(&mut m, first + Duration::from_secs(9)));
        assert!(m.menu_target.is_some());
        assert!(expire_pending_menu(&mut m, first + Duration::from_secs(10)));
        assert!(m.menu_target.is_none());
        assert!(!detail_hover_inside(&mut m, true, false, false));
        assert!(!detail_hover_inside(&mut m, false, false, false));
        assert!(detail_hover_inside(&mut m, true, false, false));

        request_menu(&mut m, (300, 300), MenuSource::Tray);
        m.menu_requested_at = Some(first + Duration::from_secs(8));
        assert!(!expire_pending_menu(
            &mut m,
            first + Duration::from_secs(11)
        ));
        assert!(m.menu_target.is_some());
        m.menu_target = None;
        m.menu_visible = true;
        assert!(!expire_pending_menu(
            &mut m,
            first + Duration::from_secs(60)
        ));
        assert!(
            m.menu_visible,
            "displayed menus have no pending-request deadline"
        );
    }

    #[test]
    fn hover_detail_comparison_can_disable_only_the_detail_trigger() {
        let mut m = Model::default();
        m.hover_detail_enabled = false;
        assert!(!detail_hover_inside(&mut m, true, false, false));
        m.hover_detail_enabled = true;
        assert!(detail_hover_inside(&mut m, true, false, false));
    }

    #[test]
    fn host_exit_closes_capsule_menu_but_waiting_tray_menu_remains_available() {
        for source in [MenuSource::Capsule, MenuSource::Tray] {
            let mut m = Model::default();
            request_menu(&mut m, (300, 300), source);
            m.windows[0] = 1;
            m.menu_visible = true;
            release_badge_model(&mut m);
            assert_eq!(m.windows[0], 0);
            assert_eq!(m.menu_visible, source == MenuSource::Tray);
            assert_eq!(m.menu_target.is_some(), source == MenuSource::Tray);
        }
    }

    #[test]
    fn capsule_menu_keeps_open_on_capsule_and_gap_without_keeping_broad_empty_space() {
        let capsule = (300, 300, 71, 30);
        let menu = (181, 146, 190, 148);
        assert!(domain::menu_pointer_inside((320, 310), menu, Some(capsule)));
        assert!(domain::menu_pointer_inside((320, 297), menu, Some(capsule)));
        assert!(domain::menu_pointer_inside((200, 200), menu, Some(capsule)));
        assert!(!domain::menu_pointer_inside(
            (200, 310),
            menu,
            Some(capsule)
        ));
        assert!(
            !domain::menu_pointer_inside((320, 297), menu, None),
            "tray has no capsule corridor"
        );
        let side_menu = (377, 300, 190, 148);
        assert!(domain::menu_pointer_inside(
            (374, 310),
            side_menu,
            Some(capsule)
        ));
        let now = Instant::now();
        let mut m = Model::default();
        m.menu_visible = true;
        m.menu_shown_at = Some(now);
        update_menu_departure(
            &mut m,
            domain::menu_pointer_inside((320, 310), menu, Some(capsule)),
            now + Duration::from_secs(5),
        );
        assert!(m.menu_visible, "no timeout while pointer rests on capsule");
        update_menu_departure(&mut m, false, now + Duration::from_secs(6));
        assert!(m.menu_visible);
        update_menu_departure(&mut m, false, now + Duration::from_millis(6301));
        assert!(!m.menu_visible);
    }

    #[test]
    fn disabling_global_mode_obeys_live_hidden_minimized_missing_and_visible_owner() {
        let _window_guard = native::WINDOW_TEST_LOCK.lock().unwrap();
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, ShowWindow, SW_SHOWMINNOACTIVE, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_POPUP,
        };
        struct TestWindow(windows::Win32::Foundation::HWND);
        impl TestWindow {
            fn new() -> Self {
                Self(unsafe {
                    CreateWindowExW(
                        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                        w!("STATIC"),
                        w!("Badge mode regression"),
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
                    .unwrap()
                })
            }
            fn raw(&self) -> isize {
                self.0 .0 as isize
            }
        }
        impl Drop for TestWindow {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }
        let host = TestWindow::new();
        let pill = TestWindow::new();
        for owner in [host.raw(), 0] {
            native::show(pill.raw());
            apply_badge_mode([pill.raw(), 0, 0, 0], owner, true).unwrap();
            assert!(native::is_visible(pill.raw()));
            apply_badge_mode([pill.raw(), 0, 0, 0], owner, false).unwrap();
            assert!(
                !native::is_visible(pill.raw()),
                "normal mode must not restore old visibility"
            );
            assert!(!native::is_topmost(pill.raw()));
            assert_eq!(native::owner(pill.raw()), owner);
        }
        unsafe {
            let _ = ShowWindow(host.0, SW_SHOWMINNOACTIVE);
        }
        assert!(native::is_minimized(host.raw()));
        native::show(pill.raw());
        apply_badge_mode([pill.raw(), 0, 0, 0], host.raw(), true).unwrap();
        apply_badge_mode([pill.raw(), 0, 0, 0], host.raw(), false).unwrap();
        assert!(!native::is_visible(pill.raw()));
        native::show(host.raw());
        assert!(!native::is_minimized(host.raw()));
        native::show(pill.raw());
        apply_badge_mode([pill.raw(), 0, 0, 0], host.raw(), true).unwrap();
        apply_badge_mode([pill.raw(), 0, 0, 0], host.raw(), false).unwrap();
        assert!(native::is_visible(pill.raw()));
    }
}
