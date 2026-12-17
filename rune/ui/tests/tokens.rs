//! The palette keeps text readable and the size classes match the stylesheet's media queries.

use wt_ui::Breakpoint;
use wt_ui::tokens::hex;

fn luminance(hex: u32) -> f64 {
    let ch = |shift: u32| {
        let c = f64::from((hex >> shift) & 0xFF) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
}

fn contrast(a: u32, b: u32) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[test]
fn body_text_meets_wcag_aa_on_every_ledger_surface() {
    for (fg, name) in [
        (hex::INK, "ink"),
        (hex::SOFT, "soft"),
        (hex::ERROR, "error"),
    ] {
        for (bg, bg_name) in [
            (hex::PAPER, "paper"),
            (hex::SURFACE, "surface"),
            (hex::MARKER_TINT, "marker tint"),
        ] {
            let r = contrast(fg, bg);
            assert!(r >= 4.5, "{name} on {bg_name} is {r:.2}:1");
        }
    }
    assert!(
        contrast(0xFFFFFF, hex::INK) >= 4.5,
        "white on the solid button"
    );
    assert!(
        contrast(0xFFFFFF, hex::DANGER) >= 4.5,
        "white on the danger button"
    );
    assert!(
        contrast(hex::INK, hex::MARKER) >= 4.5,
        "ink on marker yellow"
    );
    for (ink, bot) in [
        (hex::IDLE_INK, hex::IDLE_TOP),
        (hex::FOCUS_INK, hex::FOCUS_TOP),
        (hex::BREAK_INK, hex::BREAK_TOP),
    ] {
        assert!(contrast(ink, bot) >= 4.5, "scene ink on its sky");
    }
}

#[test]
fn size_classes_follow_the_stylesheet_breakpoints() {
    assert_eq!(Breakpoint::of_width(1280.0), Breakpoint::Wide);
    assert_eq!(Breakpoint::of_width(1100.0), Breakpoint::Medium);
    assert_eq!(Breakpoint::of_width(1000.0), Breakpoint::Compact);
    assert_eq!(Breakpoint::of_width(760.0), Breakpoint::Compact);
    assert_eq!(Breakpoint::of_width(720.0), Breakpoint::Narrow);
    assert_eq!(Breakpoint::of_width(390.0), Breakpoint::Narrow);
    assert_eq!(Breakpoint::of_width(360.0), Breakpoint::Tiny);
    assert!(Breakpoint::Narrow.stacks() && !Breakpoint::Compact.stacks());
    assert!(Breakpoint::Medium.shows_brand() && !Breakpoint::Compact.shows_brand());
}
