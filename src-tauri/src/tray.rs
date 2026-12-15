use tauri::image::Image;

use crate::model::Snapshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconKind {
    Base,
    Badge,
}

pub fn tray_icon_kind(snap: &Snapshot) -> TrayIconKind {
    if snap.badge {
        TrayIconKind::Badge
    } else {
        TrayIconKind::Base
    }
}

const TOMATO: [u8; 3] = [0xEF, 0x4F, 0x35];
const WHITE: [u8; 3] = [0xFF, 0xFF, 0xFF];

/// Returns a copy of `base` with a high-contrast break-waiting badge in the
/// top-right corner. Dimensions match the base icon so Windows scales it like
/// the normal tray icon.
pub fn badge_icon(base: &Image<'_>) -> Image<'static> {
    let width = base.width();
    let height = base.height();
    let mut rgba = base.rgba().to_vec();
    if width == 0 || height == 0 || rgba.len() != (width as usize * height as usize * 4) {
        return Image::new_owned(rgba, width, height);
    }

    let short = width.min(height) as f32;
    let radius = (short * 0.24).max(3.0);
    let ring = (short * 0.055).max(1.0);
    let margin = (short * 0.02).max(0.5);
    let outer = radius + ring;
    let cx = width as f32 - outer - margin;
    let cy = outer + margin;

    let bar_radius = radius * 0.14;
    let bar_top_y = cy - radius * 0.38;
    let bar_bottom_y = cy + radius * 0.04;
    let dot_radius = radius * 0.15;
    let dot_center_y = cy + radius * 0.43;

    for y in 0..height {
        for x in 0..width {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let i = ((y * width + x) * 4) as usize;
            let dx = px - cx;
            let dy = py - cy;

            let outer_cov = coverage(dx.hypot(dy), outer);
            if outer_cov > 0.0 {
                blend_pixel(&mut rgba, i, WHITE, outer_cov);
            }

            let inner_cov = coverage(dx.hypot(dy), radius);
            if inner_cov > 0.0 {
                blend_pixel(&mut rgba, i, TOMATO, inner_cov);

                let bar_dist = distance_to_vertical_segment(px, py, cx, bar_top_y, bar_bottom_y);
                let bar_cov = coverage(bar_dist, bar_radius);
                let dot_dist = (px - cx).hypot(py - dot_center_y);
                let dot_cov = coverage(dot_dist, dot_radius);
                let glyph_cov = bar_cov.max(dot_cov) * inner_cov;
                if glyph_cov > 0.0 {
                    blend_pixel(&mut rgba, i, WHITE, glyph_cov);
                }
            }
        }
    }

    Image::new_owned(rgba, width, height)
}

fn coverage(distance: f32, radius: f32) -> f32 {
    (radius + 0.5 - distance).clamp(0.0, 1.0)
}

fn distance_to_vertical_segment(px: f32, py: f32, x: f32, top: f32, bottom: f32) -> f32 {
    let y = py.clamp(top, bottom);
    (px - x).hypot(py - y)
}

fn blend_pixel(out: &mut [u8], i: usize, color: [u8; 3], alpha: f32) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }
    let dst_a = out[i + 3] as f32 / 255.0;
    let out_a = alpha + dst_a * (1.0 - alpha);
    if out_a <= 0.0 {
        return;
    }
    for (offset, channel) in color.iter().enumerate() {
        let src = *channel as f32 / 255.0;
        let dst = out[i + offset] as f32 / 255.0;
        let premul = src * alpha + dst * dst_a * (1.0 - alpha);
        out[i + offset] = ((premul / out_a).clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    out[i + 3] = (out_a * 255.0).round() as u8;
}
