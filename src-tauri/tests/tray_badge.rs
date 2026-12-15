//! Windows tray badge icon generation.
use tauri::image::Image;
use work_time_lib::tray::badge_icon;

const TOMATO: [u8; 3] = [0xEF, 0x4F, 0x35];

fn write_ppm(path: &std::path::Path, image: &Image<'_>) {
    let mut bytes = format!("P6\n{} {}\n255\n", image.width(), image.height()).into_bytes();
    for px in image.rgba().chunks_exact(4) {
        bytes.extend_from_slice(&px[..3]);
    }
    std::fs::write(path, bytes).unwrap();
}

fn assert_badge(base: &Image<'_>, evidence_name: &str) -> Image<'static> {
    let size = base.width();
    assert_eq!(base.height(), size);
    let badge = badge_icon(base);
    assert_eq!((badge.width(), badge.height()), (size, size));
    assert_eq!(badge.rgba().len(), base.rgba().len());

    let mut changed = 0usize;
    let mut tomato = 0usize;
    let mut white = 0usize;
    let mut opaque = 0usize;
    let mut base_transparent = 0usize;
    for (b, n) in base
        .rgba()
        .chunks_exact(4)
        .zip(badge.rgba().chunks_exact(4))
    {
        if b != n {
            changed += 1;
        }
        if n[3] == 255 {
            opaque += 1;
        }
        if n[..3] == TOMATO && n[3] == 255 {
            tomato += 1;
        }
        if n[..3] == [255, 255, 255] && n[3] == 255 {
            white += 1;
        }
        if b[3] == 0 && n[3] > 0 {
            base_transparent += 1;
        }
    }
    assert!(changed > size as usize, "badge changes the icon visibly");
    assert!(tomato > size as usize, "tomato badge fill is opaque");
    assert!(white > 4, "white ring and glyph are opaque");
    assert!(
        base_transparent > 0,
        "badge is opaque over transparent corners"
    );
    assert!(opaque >= size as usize);

    // A bottom-left pixel outside the badge stays identical to the base icon.
    let x = 1usize;
    let y = size as usize - 2;
    let i = (y * size as usize + x) * 4;
    assert_eq!(&badge.rgba()[i..i + 4], &base.rgba()[i..i + 4]);

    if let Some(dir) = std::env::var_os("WORK_TIME_TRAY_EVIDENCE_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_ppm(&dir.join(format!("{evidence_name}-before.ppm")), base);
        write_ppm(&dir.join(format!("{evidence_name}-after.ppm")), &badge);
    }
    badge
}

#[test]
fn badge_icon_marks_the_32px_tray_icon() {
    let base = Image::from_bytes(include_bytes!("../icons/32x32.png")).unwrap();
    assert_badge(&base, "tray-32x32");
}

#[test]
fn badge_icon_marks_the_128px_icon_proportionally() {
    let base = Image::from_bytes(include_bytes!("../icons/128x128.png")).unwrap();
    assert_badge(&base, "tray-128x128");
}

#[test]
fn badge_icon_handles_a_small_16px_icon() {
    let base = Image::new_owned(vec![0u8; 16 * 16 * 4], 16, 16);
    let badge = badge_icon(&base);
    assert_eq!((badge.width(), badge.height()), (16, 16));
    assert!(badge
        .rgba()
        .chunks_exact(4)
        .any(|px| px[..3] == TOMATO && px[3] == 255));
}
