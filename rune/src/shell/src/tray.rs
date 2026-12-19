//! The tray (menu bar) icon: the running clock as its title and tooltip, the two timer items
//! from `work_time_core::tray::tray_text`, then Show Work Time, Mini window and Quit.
//! Picks run on the tray's own thread and go straight to the timer or the windows, so the tray
//! answers while every window is hidden.

use std::sync::{Arc, Mutex};

use rune::{Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};
use work_time_core::model::Snapshot;
use work_time_core::tray::{TrayIconKind, TrayView, tray_icon_kind, tray_text};

use crate::desktop::Desktop;
use crate::timer::{TimerHandle, TrayAction};

pub const PRIMARY: &str = "primary";
pub const SECONDARY: &str = "secondary";
pub const SHOW: &str = "show";
pub const MINI: &str = "mini";
pub const QUIT: &str = "quit";

/// The menu for one view.
pub fn menu(view: &TrayView) -> Vec<TrayItem> {
    vec![
        TrayItem::Action {
            id: PRIMARY.into(),
            label: view.primary.0.into(),
            enabled: view.primary.1,
        },
        TrayItem::Action {
            id: SECONDARY.into(),
            label: view.secondary.0.into(),
            enabled: view.secondary.1,
        },
        TrayItem::Separator,
        TrayItem::action(SHOW, "Show Work Time"),
        TrayItem::action(MINI, "Mini window"),
        TrayItem::action(QUIT, "Quit"),
    ]
}

/// What a menu pick does.
pub fn on_pick(id: &str, timer: &TimerHandle, desktop: &dyn Desktop) {
    match id {
        PRIMARY => timer.tray(TrayAction::Primary),
        SECONDARY => timer.tray(TrayAction::Secondary),
        SHOW => desktop.show_main(),
        MINI => desktop.open_mini(),
        QUIT => desktop.request_quit(),
        _ => {}
    }
}

/// Where the timer thread sends each snapshot's tray view.
pub trait TrayPort: Send + Sync {
    fn show(&self, view: &TrayView, icon: TrayIconKind);
}

/// The live tray, filled in once the main window's first frame is up (macOS needs the main
/// thread). Updates only what changed since the last snapshot.
#[derive(Default)]
pub struct NativeTray {
    /// The icon and the view it shows, under one lock: a snapshot published while the icon is
    /// being created waits for it and then updates it, so the icon never misses one.
    live: Mutex<Live>,
}

#[derive(Default)]
struct Live {
    tray: Option<Tray>,
    shown: Option<(TrayView, TrayIconKind)>,
}

impl NativeTray {
    /// Creates the icon with the current view. A desktop without a tray host still gets one
    /// (Linux shows it once a host starts); an error leaves the app running without a tray.
    pub fn create(
        self: &Arc<Self>,
        id: &str,
        timer: TimerHandle,
        desktop: Arc<dyn Desktop>,
    ) -> Result<(), String> {
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        let view = live
            .shown
            .clone()
            .unwrap_or_else(|| (ready_view(), TrayIconKind::Base));
        let spec = TraySpec::new(id, crate::identity::TITLE, icon(view.1))
            .tooltip(view.0.tooltip.clone())
            .menu(menu(&view.0))
            .menu_on_primary_click(true);
        let tray = Tray::new(spec, move |event| {
            if let TrayEvent::Menu(id) = event {
                on_pick(&id, &timer, desktop.as_ref());
            } else if let TrayEvent::Activate { .. } = event {
                desktop.show_main();
            }
        })
        .map_err(|e| e.to_string())?;
        tray.set_title(view.0.title.clone());
        live.shown = Some(view);
        live.tray = Some(tray);
        Ok(())
    }

    /// Takes the icon down (before the process ends).
    pub fn remove(&self) {
        drop(
            self.live
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .tray
                .take(),
        );
    }
}

fn ready_view() -> TrayView {
    TrayView {
        title: String::new(),
        tooltip: "Work Time · ready".into(),
        primary: ("Start focus", true),
        secondary: ("Finish now (partial)", false),
    }
}

impl TrayPort for NativeTray {
    fn show(&self, view: &TrayView, kind: TrayIconKind) {
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        let before = live.shown.replace((view.clone(), kind));
        let Some(tray) = live.tray.as_ref() else {
            return;
        };
        let old = before.as_ref();
        if old.is_none_or(|(v, _)| v.title != view.title) {
            tray.set_title(view.title.clone());
        }
        if old.is_none_or(|(v, _)| v.tooltip != view.tooltip) {
            tray.set_tooltip(view.tooltip.clone());
        }
        if old.is_none_or(|(v, _)| v.primary != view.primary || v.secondary != view.secondary) {
            tray.set_menu(menu(view));
        }
        if old.is_none_or(|(_, k)| *k != kind) {
            let _ = tray.set_icon(icon(kind));
        }
    }
}

/// The tray view for a snapshot, as the timer publishes it.
pub fn publish(port: &dyn TrayPort, snap: &Snapshot) {
    port.show(&tray_text(snap), tray_icon_kind(snap));
}

const SIDE: u32 = 32;
const INK: [u8; 3] = [0x1D, 0x17, 0x12];
const YELLOW: [u8; 3] = [0xFF, 0xD4, 0x52];
const PIP: [u8; 3] = [0xEF, 0x4F, 0x35];
const WHITE: [u8; 3] = [0xFF, 0xFF, 0xFF];

/// The Work Time play mark. The badge kind adds the break-waiting mark in
/// the top-right corner (shown on Windows, where the tray has no title).
pub fn icon(kind: TrayIconKind) -> TrayIcon {
    let mut icon = TrayIcon::rgba(SIDE, SIDE, icon_pixels(kind));
    for side in [16, 20, 22, 24, 44] {
        icon = icon.with_rgba(side, side, render(side, kind));
    }
    icon
}

pub fn icon_pixels(kind: TrayIconKind) -> Vec<u8> {
    render(SIDE, kind)
}

fn render(side: u32, kind: TrayIconKind) -> Vec<u8> {
    let mut rgba = vec![0u8; (side * side * 4) as usize];
    let size = side as f32;
    let c = size / 2.0;
    let corner = (size * 0.25).round();
    let play_left = (size * 0.10).round();
    for y in 0..side {
        for x in 0..side {
            let i = ((y * side + x) * 4) as usize;
            let dx = x as f32 + 0.5 - c;
            let dy = (y as f32 + 0.5 - c).abs();
            let edge = (dx.abs() - corner).max(0.0).hypot((dy - corner).max(0.0));
            blend(&mut rgba, i, INK, coverage(edge, c - corner));
            let radius = dx.hypot(dy);
            blend(&mut rgba, i, YELLOW, coverage(radius, size * 0.375));
            blend(&mut rgba, i, PIP, coverage(radius, size * 0.23));
            let play = coverage(-dx, play_left).min(coverage(dy + dx * 0.6, size * 0.10));
            blend(&mut rgba, i, INK, play);
        }
    }
    if kind == TrayIconKind::Badge && cfg!(target_os = "windows") {
        badge(&mut rgba, side);
    }
    rgba
}

fn badge(rgba: &mut [u8], side: u32) {
    let short = side as f32;
    let radius = (short * 0.19).max(3.0);
    let ring = (short * 0.055).max(1.0);
    let outer = radius + ring;
    let cy = outer.round() + 0.5;
    let cx = short - cy;
    let stroke = (radius * 0.15).max(0.5);
    for y in 0..side {
        for x in 0..side {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let i = ((y * side + x) * 4) as usize;
            let d = (px - cx).hypot(py - cy);
            blend(rgba, i, WHITE, coverage(d, outer));
            blend(rgba, i, PIP, coverage(d, radius));
            let bar_y = py.clamp(cy - (radius * 0.45).round(), cy);
            let bar = coverage((px - cx).hypot(py - bar_y), stroke);
            let dot_y = cy + (radius * 0.5).round();
            let dot = coverage((px - cx).hypot(py - dot_y), stroke);
            blend(rgba, i, WHITE, bar.max(dot));
        }
    }
}

fn coverage(distance: f32, radius: f32) -> f32 {
    (radius + 0.5 - distance).clamp(0.0, 1.0)
}

fn blend(out: &mut [u8], i: usize, color: [u8; 3], alpha: f32) {
    let dst_a = out[i + 3] as f32 / 255.0;
    let out_a = alpha + dst_a * (1.0 - alpha);
    if out_a <= 0.0 {
        return;
    }
    for (o, ch) in color.iter().enumerate() {
        let src = *ch as f32 / 255.0;
        let dst = out[i + o] as f32 / 255.0;
        let v = (src * alpha + dst * dst_a * (1.0 - alpha)) / out_a;
        out[i + o] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    out[i + 3] = (out_a * 255.0).round() as u8;
}

#[test]
fn tray_shows_the_play_mark_inside_the_tomato_and_yellow_ring() {
    for side in [16, 32] {
        let mut pixels = render(side, TrayIconKind::Base);
        let scale = side as usize / 16;
        let pixel = |x: usize, y: usize| {
            let i = (y * side as usize + x) * scale * 4;
            &pixels[i..i + 4]
        };
        assert_eq!(pixel(0, 0)[3], 0);
        assert!(matches!(pixel(8, 8), [0..=60, 0..=60, 0..=60, 255]));
        assert!(matches!(pixel(5, 8), [200..=255, 0..=120, 0..=100, 255]));
        assert!(matches!(pixel(3, 8), [220..=255, 170..=255, 0..=120, 255]));
        badge(&mut pixels, side);
        assert!(pixels.as_chunks::<4>().0.contains(&[255; 4]));
        let center = (side * side / 2 + side / 2) as usize * 4;
        assert!(pixels[center] <= 60);
    }
}
