//! Генератор иконки приложения: `cargo test -- --ignored make_icon` → assets/icon.png, assets/icon.ico.
//!
//! Плоская иконка в стиле интерфейса: тёмный квадрат, «конечность» из двух костей
//! (как они рисуются в редакторе), белые суставы и ромб ключевого кадра.

use image::{Rgba, RgbaImage, imageops::FilterType};
use std::io::Cursor;
use std::path::Path;

const BG: [u8; 4] = [0x17, 0x18, 0x1c, 255];
const ORANGE: [u8; 4] = [0xff, 0x7a, 0x1a, 255];
const PINK: [u8; 4] = [0xff, 0x3d, 0x6e, 255];
const TEAL: [u8; 4] = [0x2d, 0xd4, 0xbf, 255];
const WHITE: [u8; 4] = [0xf4, 0xf5, 0xf7, 255];

fn inside_polygon(p: [f32; 2], poly: &[[f32; 2]]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Кость как в редакторе: «воздушный змей» от начала к концу, самая широкая часть на 20% длины.
fn bone(a: [f32; 2], b: [f32; 2], width: f32) -> Vec<[f32; 2]> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    let (ux, uy) = (dx / len, dy / len);
    let (nx, ny) = (-uy, ux);
    let m = [a[0] + dx * 0.2, a[1] + dy * 0.2];
    vec![a, [m[0] + nx * width, m[1] + ny * width], b, [m[0] - nx * width, m[1] - ny * width]]
}

/// Мастер-изображение 1024×1024 без сглаживания (сглаживание даёт уменьшение).
fn master() -> RgbaImage {
    const S: f32 = 1024.0;
    let k = S / 256.0;
    let pt = |x: f32, y: f32| [x * k, y * k];
    let (j1, j2, tip) = (pt(66.0, 196.0), pt(126.0, 104.0), pt(206.0, 150.0));
    let bone1 = bone(j1, j2, 26.0 * k);
    let bone2 = bone(j2, tip, 24.0 * k);
    let key_c = pt(196.0, 62.0);
    let key_r = 30.0 * k;
    let circle = |p: [f32; 2], c: [f32; 2], r: f32| (p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2) <= r * r;

    RgbaImage::from_fn(S as u32, S as u32, |x, y| {
        let p = [x as f32 + 0.5, y as f32 + 0.5];
        // Сверху вниз: суставы, кости, ромб, фон.
        if circle(p, j2, 22.0 * k) {
            return Rgba(if circle(p, j2, 11.0 * k) { BG } else { WHITE });
        }
        if circle(p, j1, 22.0 * k) {
            return Rgba(if circle(p, j1, 11.0 * k) { BG } else { WHITE });
        }
        if inside_polygon(p, &bone2) {
            return Rgba(PINK);
        }
        if inside_polygon(p, &bone1) {
            return Rgba(ORANGE);
        }
        if (p[0] - key_c[0]).abs() + (p[1] - key_c[1]).abs() <= key_r {
            return Rgba(TEAL);
        }
        // Акцентная полоса снизу — «таймлайн».
        if p[1] >= pt(0.0, 232.0)[1] && p[1] <= pt(0.0, 240.0)[1] && p[0] >= pt(28.0, 0.0)[0] && p[0] <= pt(228.0, 0.0)[0] {
            let t = (p[0] / k - 28.0) / 200.0;
            return Rgba(if t < 0.55 { ORANGE } else { [0x2d, 0x30, 0x37, 255] });
        }
        Rgba(BG)
    })
}

fn png_bytes(img: &RgbaImage) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
    buf.into_inner()
}

/// ICO из PNG-изображений (поддерживается Windows Vista и новее).
fn ico(images: &[RgbaImage]) -> Vec<u8> {
    let pngs: Vec<Vec<u8>> = images.iter().map(png_bytes).collect();
    let mut out = vec![0, 0, 1, 0];
    out.extend((images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (img, png) in images.iter().zip(&pngs) {
        let dim = |v: u32| if v >= 256 { 0u8 } else { v as u8 };
        out.extend([dim(img.width()), dim(img.height()), 0, 0]);
        out.extend(1u16.to_le_bytes()); // плоскости
        out.extend(32u16.to_le_bytes()); // бит на пиксель
        out.extend((png.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for png in pngs {
        out.extend(png);
    }
    out
}

#[test]
#[ignore]
fn make_icon() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    std::fs::create_dir_all(&dir).unwrap();
    let m = master();
    let sizes = [256u32, 128, 64, 48, 40, 32, 24, 20, 16];
    let images: Vec<RgbaImage> = sizes.iter().map(|&s| image::imageops::resize(&m, s, s, FilterType::Lanczos3)).collect();
    images[0].save(dir.join("icon.png")).unwrap();
    std::fs::write(dir.join("icon.ico"), ico(&images)).unwrap();
}

#[test]
fn ico_header_is_valid() {
    let imgs = vec![RgbaImage::new(256, 256), RgbaImage::new(16, 16)];
    let data = ico(&imgs);
    assert_eq!(&data[..6], &[0, 0, 1, 0, 2, 0]);
    // первая запись: 256 → 0, смещение данных сразу после каталога
    assert_eq!(data[6], 0);
    assert_eq!(u32::from_le_bytes(data[18..22].try_into().unwrap()), 6 + 32);
    assert_eq!(&data[38..42], &[0x89, b'P', b'N', b'G']);
}
