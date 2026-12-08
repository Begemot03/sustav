//! Программная отрисовка кадров анимации в PNG (последовательность кадров и спрайт-лист).

use crate::model::{Animation, DrawItem, Project, image_from_value};
use image::RgbaImage;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub type Images = HashMap<u32, Arc<RgbaImage>>;

pub fn sizes(images: &Images) -> HashMap<u32, [f32; 2]> {
    images.iter().map(|(id, i)| (*id, [i.width() as f32, i.height() as f32])).collect()
}

/// Проверяем и базовые спрайты, и смену картинок по ключам.
pub fn check_images(project: &Project, images: &Images, animations: &[Animation]) -> Result<(), String> {
    let mut used: BTreeSet<u32> = project.bones.iter().filter_map(|b| b.sprite.as_ref().map(|s| s.image)).collect();
    for track in animations.iter().flat_map(|a| &a.tracks) {
        if project.bone(track.bone).is_some_and(|b| b.sprite.is_some()) {
            used.extend(track.image.iter().filter_map(|k| image_from_value(k.value[0])));
        }
    }
    let missing: Vec<_> = used.into_iter().filter(|id| !images.contains_key(id)).map(|id| {
        project.image(id).map(|i| i.path.clone()).unwrap_or_else(|| format!("id {id}"))
    }).collect();
    if missing.is_empty() { Ok(()) } else { Err(format!("Не загружены картинки: {}", missing.join(", "))) }
}

pub struct ExportSources {
    paths: HashSet<PathBuf>,
    files: HashSet<same_file::Handle>,
}

impl ExportSources {
    pub fn new(project: &Project, project_path: Option<&Path>) -> Result<Self, String> {
        let mut sources = Self { paths: HashSet::new(), files: HashSet::new() };
        let dir = project_path.and_then(Path::parent).unwrap_or(Path::new("."));
        for path in project.images.iter().map(|i| dir.join(&i.path)).chain(project_path.map(Path::to_owned)) {
            // Путь нужен и для удалённого исходника, идентификатор файла — для ссылок и регистра имени.
            sources.paths.insert(normalized_path(&path)?);
            match same_file::Handle::from_path(&path) {
                Ok(handle) => { sources.files.insert(handle); }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
        Ok(sources)
    }

    pub fn check(&self, path: &Path) -> Result<(), String> {
        let collision = self.paths.contains(&normalized_path(path)?) || match same_file::Handle::from_path(path) {
            Ok(handle) => self.files.contains(&handle),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if path.is_symlink() { return Err(format!("Цель ссылки недоступна: {}", path.display())); }
                false
            }
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        if collision { Err(format!("Экспорт перезапишет исходник {}. Выберите другую папку.", path.display())) } else { Ok(()) }
    }
}

fn normalized_path(path: &Path) -> Result<PathBuf, String> {
    let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
    match absolute.canonicalize() {
        Ok(path) => Ok(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let parent = absolute.parent().ok_or_else(|| e.to_string())?;
            Ok(normalized_path(parent)?.join(absolute.file_name().ok_or_else(|| e.to_string())?))
        }
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn bounds_of(frames: impl Iterator<Item = Vec<DrawItem>>) -> Option<[f32; 4]> {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut any = false;
    for p in frames.flatten().flat_map(|i| i.verts) {
        b[0] = b[0].min(p[0]);
        b[1] = b[1].min(p[1]);
        b[2] = b[2].max(p[0]);
        b[3] = b[3].max(p[1]);
        any = true;
    }
    any.then_some(b)
}

#[cfg(test)]
pub fn bounds(project: &Project, images: &Images, anim: &Animation) -> Option<[f32; 4]> {
    let sizes = sizes(images);
    bounds_of(project.frame_poses(anim).map(|p| project.draw_list(&p, &sizes)))
}

fn sample_bilinear(img: &RgbaImage, u: f32, v: f32) -> [f32; 4] {
    // u, v — координаты в пикселях; возвращает premultiplied RGBA 0..1
    let (w, h) = (img.width() as i32, img.height() as i32);
    let x = u - 0.5;
    let y = v - 0.5;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let px = |xi: i32, yi: i32| -> [f32; 4] {
        // края картинки «прилипают», чтобы на стыках треугольников не было щелей
        let p = img.get_pixel(xi.clamp(0, w - 1) as u32, yi.clamp(0, h - 1) as u32).0;
        let a = p[3] as f32 / 255.0;
        [p[0] as f32 / 255.0 * a, p[1] as f32 / 255.0 * a, p[2] as f32 / 255.0 * a, a]
    };
    let (p00, p10, p01, p11) = (px(x0, y0), px(x0 + 1, y0), px(x0, y0 + 1), px(x0 + 1, y0 + 1));
    let mut out = [0.0; 4];
    for i in 0..4 {
        let top = p00[i] + (p10[i] - p00[i]) * fx;
        let bot = p01[i] + (p11[i] - p01[i]) * fx;
        out[i] = top + (bot - top) * fy;
    }
    out
}

/// Рисует треугольники картинки в буфер (premultiplied alpha).
fn draw_item(buf: &mut [[f32; 4]], bw: u32, bh: u32, origin: [f32; 2], item: &DrawItem, img: &RgbaImage) {
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    for t in &item.tris {
        let [a, b, c] = t.map(|i| {
            let v = item.verts[i as usize];
            [v[0] - origin[0], v[1] - origin[1]]
        });
        let [ua, ub, uc] = t.map(|i| item.uvs[i as usize]);
        let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
        if det.abs() < 1e-9 {
            continue;
        }
        let x0 = (a[0].min(b[0]).min(c[0]).floor().max(0.0)) as u32;
        let y0 = (a[1].min(b[1]).min(c[1]).floor().max(0.0)) as u32;
        let x1 = (a[0].max(b[0]).max(c[0]).ceil().max(0.0) as u32).min(bw);
        let y1 = (a[1].max(b[1]).max(c[1]).ceil().max(0.0) as u32).min(bh);
        for py in y0..y1 {
            for px in x0..x1 {
                let (x, y) = (px as f32 + 0.5, py as f32 + 0.5);
                let l0 = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / det;
                let l1 = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / det;
                let l2 = 1.0 - l0 - l1;
                // Ребро, общее для двух треугольников, рисуется один раз.
                let eps = -1e-6;
                if l0 < eps || l1 < eps || l2 < eps || (l0 <= 0.0 && det < 0.0) {
                    continue;
                }
                let u = (ua[0] * l0 + ub[0] * l1 + uc[0] * l2) * iw;
                let v = (ua[1] * l0 + ub[1] * l1 + uc[1] * l2) * ih;
                let s = sample_bilinear(img, u, v);
                if s[3] <= 0.0 {
                    continue;
                }
                let d = &mut buf[(py * bw + px) as usize];
                for i in 0..4 {
                    d[i] = s[i] + d[i] * (1.0 - s[3]);
                }
            }
        }
    }
}

fn render_items(items: &[DrawItem], images: &Images, rect: [i32; 4]) -> RgbaImage {
    let (w, h) = (rect[2].max(1) as u32, rect[3].max(1) as u32);
    // Смешиваем в f32 полосами: даже для кадра 8192×8192 рабочий буфер не больше 16 МиБ.
    let strip_rows = h.min((1024 * 1024 / w).max(1));
    let mut buf = vec![[0.0f32; 4]; (w * strip_rows) as usize];
    let mut out = RgbaImage::new(w, h);
    for y in (0..h).step_by(strip_rows as usize) {
        let rows = strip_rows.min(h - y);
        buf.fill([0.0; 4]);
        for item in items {
            if let Some(img) = images.get(&item.image) {
                draw_item(&mut buf, w, rows, [rect[0] as f32, rect[1] as f32 + y as f32], item, img);
            }
        }
        for (dst, c) in out.as_mut()[(y * w * 4) as usize..].chunks_exact_mut(4).take((rows * w) as usize).zip(&buf) {
            let a = c[3].clamp(0.0, 1.0);
            if a > 0.0 {
                let un = |v: f32| ((v / a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                dst.copy_from_slice(&[un(c[0]), un(c[1]), un(c[2]), (a * 255.0 + 0.5) as u8]);
            }
        }
    }
    out
}

/// Рисует кадр в прямоугольнике мира `rect` = [min_x, min_y, width, height] (1 единица = 1 пиксель).
#[cfg(test)]
pub fn render_frame(project: &Project, images: &Images, anim: &Animation, frame: f32, rect: [i32; 4]) -> RgbaImage {
    let items = project.draw_list(&project.pose(Some(anim), frame), &sizes(images));
    render_items(&items, images, rect)
}

/// Экспорт: кадры `<имя>_000.png …` и спрайт-лист `<имя>_sheet.png` в папку `dir`.
/// Возвращает количество кадров и признак сохранённого спрайт-листа.
pub fn export_animation(
    project: &Project, images: &Images, anim: &Animation, dir: &Path, project_path: Option<&Path>,
    accept_frames_only: impl FnOnce() -> bool,
) -> Result<(usize, bool), String> {
    check_images(project, images, std::slice::from_ref(anim))?;
    let sizes = sizes(images);
    let frames = project.frame_poses(anim).map(|p| project.draw_list(&p, &sizes));
    let b = bounds_of(frames.clone()).ok_or("В анимации нет спрайтов для экспорта")?;
    let (w, h) = (b[2].ceil() - b[0].floor() + 2.0, b[3].ceil() - b[1].floor() + 2.0);
    if !(1.0..=8192.0).contains(&w) || !(1.0..=8192.0).contains(&h) {
        return Err(format!("Слишком большой кадр: {w}x{h}"));
    }
    let rect = [(b[0].floor() as i32).saturating_sub(1), (b[1].floor() as i32).saturating_sub(1), w as i32, h as i32];
    let n = anim.length.max(1) as u32;
    let root = n.isqrt();
    let cols = root + u32::from(root * root < n);
    let rows = n.div_ceil(cols);
    let (fw, fh) = (w as u32, h as u32);
    let (sw, sh) = (fw * cols, fh * rows);
    const MAX_BYTES: u64 = 256 * 1024 * 1024;
    let frame_pixels = u64::from(fw) * u64::from(fh);
    let frame_bytes = frame_pixels * 4 + frame_pixels.min(1024 * 1024) * 16;
    let with_sheet = u64::from(sw) * u64::from(sh) <= MAX_BYTES.saturating_sub(frame_bytes) / 4;
    if !with_sheet && !accept_frames_only() {
        return Err("Экспорт отменён".into());
    }
    let base: String = anim
        .name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let sources = ExportSources::new(project, project_path)?;
    let frame_path = |f: u32| dir.join(format!("{base}_{f:03}.png"));
    let sheet_path = dir.join(format!("{base}_sheet.png"));
    for f in 0..n {
        sources.check(&frame_path(f))?;
    }
    if with_sheet {
        sources.check(&sheet_path)?;
    }
    let mut sheet = with_sheet.then(|| RgbaImage::new(sw, sh));
    for (f, items) in (0..n).zip(frames) {
        let img = render_items(&items, images, rect);
        if let Some(sheet) = &mut sheet {
            image::imageops::replace(sheet, &img, ((f % cols) * fw).into(), ((f / cols) * fh).into());
        }
        img.save(frame_path(f)).map_err(|e| e.to_string())?;
    }
    if let Some(sheet) = sheet {
        sheet.save(sheet_path).map_err(|e| e.to_string())?;
    }
    Ok((n as usize, with_sheet))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    #[test]
    fn renders_sprite_into_frame() {
        let mut p = Project::default();
        p.images.push(ImageAsset { id: 100, name: "red".into(), path: String::new() });
        p.bones[0].sprite = Some(Sprite::new(100));
        let mut images = Images::new();
        images.insert(100, Arc::new(RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]))));
        let anim = &p.animations[0];
        let b = bounds(&p, &images, anim).unwrap();
        assert_eq!(b, [-2.0, -2.0, 2.0, 2.0]);
        let img = render_frame(&p, &images, anim, 0.0, [-4, -4, 8, 8]);
        assert_eq!(img.get_pixel(4, 4).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(0, 0).0[3], 0);
    }
}
