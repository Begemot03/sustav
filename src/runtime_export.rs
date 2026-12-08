//! Экспорт для игр: открытый JSON-формат + атлас текстур + JS-проигрыватель (папка runtime/).
//!
//! Формат описан в runtime/README.md. Все ссылки — индексы в массивах (кости идут
//! в порядке иерархии: родитель раньше потомка).

use crate::export::{ExportSources, Images, check_images};
use crate::model::*;
use image::RgbaImage;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub const FORMAT: &str = "sustav-runtime";
pub const VERSION: u32 = 1;

/// Файлы проигрывателя кладутся рядом с экспортом, чтобы версии всегда совпадали.
const RUNTIME_FILES: [(&str, &str); 3] = [
    ("sustav.js", include_str!("../runtime/sustav.js")),
    ("sustav-pixi.js", include_str!("../runtime/sustav-pixi.js")),
    ("sustav-phaser.js", include_str!("../runtime/sustav-phaser.js")),
];

/// Страницы-примеры (имя файла скелета подставляется вместо __NAME__).
const TEMPLATES: [(&str, &str); 3] = [
    ("preview.html", include_str!("../runtime/templates/preview.html")),
    ("example-pixi.html", include_str!("../runtime/templates/example-pixi.html")),
    ("example-phaser.html", include_str!("../runtime/templates/example-phaser.html")),
];

/// Округление, чтобы JSON был компактнее (точность 0.001 px / градуса).
fn r(v: f32) -> f64 {
    ((v as f64) * 1000.0).round() / 1000.0
}

fn interp_code(i: Interp) -> u8 {
    match i {
        Interp::Linear => 0,
        Interp::Smooth => 1,
        Interp::Stepped => 2,
    }
}

fn transform_json(t: &Transform) -> Value {
    json!({ "x": r(t.x), "y": r(t.y), "rotation": r(t.rotation), "scaleX": r(t.scale_x), "scaleY": r(t.scale_y) })
}

pub struct Atlas {
    pub image: RgbaImage,
    /// id картинки → (x, y, w, h) в атласе.
    pub regions: HashMap<u32, [u32; 4]>,
}

/// Упаковка «полками»: картинки по убыванию высоты, отступ 2 px с продлением краевых пикселей
/// (чтобы при сглаживании текстур не было ореолов на стыках).
pub fn pack_atlas(project: &Project, images: &Images) -> Atlas {
    const PAD: u32 = 2;
    let mut list: Vec<(u32, &RgbaImage)> =
        project.images.iter().filter_map(|i| images.get(&i.id).map(|img| (i.id, img.as_ref()))).collect();
    list.sort_by_key(|(id, img)| (std::cmp::Reverse(img.height()), *id));
    let area: u64 = list.iter().map(|(_, i)| ((i.width() + PAD * 2) * (i.height() + PAD * 2)) as u64).sum();
    let widest = list.iter().map(|(_, i)| i.width() + PAD * 2).max().unwrap_or(1);
    let max_w = ((area as f64).sqrt().ceil() as u32).max(widest).next_power_of_two().min(8192).max(widest);

    let (mut x, mut y, mut shelf_h, mut used_w) = (0u32, 0u32, 0u32, 0u32);
    let mut places = vec![];
    for (id, img) in &list {
        let (w, h) = (img.width() + PAD * 2, img.height() + PAD * 2);
        if x + w > max_w {
            x = 0;
            y += shelf_h;
            shelf_h = 0;
        }
        places.push((*id, x + PAD, y + PAD));
        x += w;
        used_w = used_w.max(x);
        shelf_h = shelf_h.max(h);
    }
    let (aw, ah) = (used_w.max(1), (y + shelf_h).max(1));
    let mut atlas = RgbaImage::new(aw, ah);
    let mut regions = HashMap::new();
    for ((id, px, py), (_, img)) in places.into_iter().zip(&list) {
        let (w, h) = (img.width(), img.height());
        // картинка + продление краёв на 1 px
        for yy in -1i64..=h as i64 {
            for xx in -1i64..=w as i64 {
                let sx = xx.clamp(0, w as i64 - 1) as u32;
                let sy = yy.clamp(0, h as i64 - 1) as u32;
                atlas.put_pixel((px as i64 + xx) as u32, (py as i64 + yy) as u32, *img.get_pixel(sx, sy));
            }
        }
        regions.insert(id, [px, py, w, h]);
    }
    Atlas { image: atlas, regions }
}

/// Данные скелета в формате проигрывателя.
pub fn build_json(project: &Project, atlas: &Atlas, atlas_file: &str) -> Value {
    let order: Vec<u32> = project.hierarchy().into_iter().map(|(id, _)| id).collect();
    let bone_idx: HashMap<u32, usize> = order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let img_ids: Vec<u32> = project.images.iter().map(|i| i.id).filter(|id| atlas.regions.contains_key(id)).collect();
    let img_idx: HashMap<u32, usize> = img_ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let img_ref = |v: f32| -> i64 { image_from_value(v).and_then(|id| img_idx.get(&id)).map_or(-1, |i| *i as i64) };

    let images: Vec<Value> = img_ids
        .iter()
        .map(|id| {
            let [x, y, w, h] = atlas.regions[id];
            json!({ "name": project.image(*id).map(|i| i.name.clone()).unwrap_or_default(), "x": x, "y": y, "w": w, "h": h })
        })
        .collect();

    let bones: Vec<Value> = order
        .iter()
        .map(|id| {
            let b = project.bone(*id).unwrap();
            let parent = b.parent.and_then(|p| bone_idx.get(&p)).map_or(-1, |i| *i as i64);
            json!({
                "name": b.name, "parent": parent, "length": r(b.length),
                "x": r(b.setup.x), "y": r(b.setup.y), "rotation": r(b.setup.rotation),
                "scaleX": r(b.setup.scale_x), "scaleY": r(b.setup.scale_y),
            })
        })
        .collect();

    // Слоты — картинки костей в порядке отрисовки (как в редакторе: по Z, затем по иерархии).
    let mut slot_bones: Vec<(i32, usize, u32)> = order
        .iter()
        .enumerate()
        .filter_map(|(i, id)| project.bone(*id)?.sprite.as_ref().map(|s| (s.z, i, *id)))
        .collect();
    slot_bones.sort_by_key(|(z, i, _)| (*z, *i));
    let slots: Vec<Value> = slot_bones
        .iter()
        .map(|(z, _, id)| {
            let b = project.bone(*id).unwrap();
            let s = b.sprite.as_ref().unwrap();
            let mesh = s.mesh.as_ref().map(|m| {
                let mb: Vec<usize> = m.bones.iter().filter_map(|x| bone_idx.get(x).copied()).collect();
                json!({ "cols": m.cols.clamp(1, 64), "rows": m.rows.clamp(1, 64), "bones": mb })
            });
            json!({
                "name": b.name, "bone": bone_idx[id], "z": z,
                "image": img_idx.get(&s.image).map_or(-1, |i| *i as i64),
                "offset": transform_json(&s.offset), "mesh": mesh,
            })
        })
        .collect();

    let ik: Vec<Value> = project
        .ik
        .iter()
        .filter_map(|c| {
            let bones: Option<Vec<usize>> = c.bones.iter().map(|b| bone_idx.get(b).copied()).collect();
            Some(json!({
                "name": c.name, "bones": bones?, "target": bone_idx.get(&c.target)?,
                "mix": r(c.mix), "bendPositive": c.bend_positive,
            }))
        })
        .collect();

    let physics: Vec<Value> = project
        .physics
        .iter()
        .filter_map(|c| {
            Some(json!({
                "bone": bone_idx.get(&c.bone)?, "stiffness": r(c.stiffness), "damping": r(c.damping),
                "gravity": r(c.gravity), "wind": r(c.wind), "gust": r(c.gust), "mix": r(c.mix),
            }))
        })
        .collect();

    let animations: Vec<Value> = project
        .animations
        .iter()
        .map(|a| {
            let tracks: Vec<Value> = a
                .tracks
                .iter()
                .filter_map(|t| {
                    let bone = *bone_idx.get(&t.bone)?;
                    let mut o = serde_json::Map::new();
                    o.insert("bone".into(), json!(bone));
                    if !t.rotate.is_empty() {
                        o.insert("rotate".into(), t.rotate.iter().map(|k| json!([k.frame, r(k.value[0]), interp_code(k.interp)])).collect());
                    }
                    for (name, keys) in [("translate", &t.translate), ("scale", &t.scale)] {
                        if !keys.is_empty() {
                            let v: Vec<Value> =
                                keys.iter().map(|k| json!([k.frame, r(k.value[0]), r(k.value[1]), interp_code(k.interp)])).collect();
                            o.insert(name.into(), v.into());
                        }
                    }
                    if !t.image.is_empty() {
                        o.insert("image".into(), t.image.iter().map(|k| json!([k.frame, img_ref(k.value[0])])).collect());
                    }
                    if !t.deform.is_empty() {
                        let v: Vec<Value> = t
                            .deform
                            .iter()
                            .map(|k| {
                                let flat: Vec<f64> = k.verts.iter().flat_map(|p| [r(p[0]), r(p[1])]).collect();
                                json!([k.frame, interp_code(k.interp), flat])
                            })
                            .collect();
                        o.insert("deform".into(), v.into());
                    }
                    Some(Value::Object(o))
                })
                .collect();
            json!({ "name": a.name, "fps": a.fps.max(1), "length": a.length.max(1), "tracks": tracks })
        })
        .collect();

    json!({
        "format": FORMAT, "version": VERSION,
        "atlas": { "image": atlas_file, "width": atlas.image.width(), "height": atlas.image.height() },
        "images": images, "bones": bones, "slots": slots, "ik": ik, "physics": physics, "animations": animations,
    })
}

/// Записывает `<name>.json`, `<name>.png` и файлы проигрывателя в `dir`. Возвращает размер JSON в байтах.
pub fn export(project: &Project, images: &Images, dir: &Path, name: &str, project_path: Option<&Path>) -> Result<u64, String> {
    let mut names = HashSet::new();
    for anim in &project.animations {
        if !names.insert(&anim.name) {
            return Err(format!("Имя анимации «{}» повторяется. Переименуйте один из клипов.", anim.name));
        }
    }
    check_images(project, images, &project.animations)?;
    if project.images.iter().all(|i| !images.contains_key(&i.id)) {
        return Err("В проекте нет загруженных картинок".into());
    }
    let sources = ExportSources::new(project, project_path)?;
    let png = format!("{name}.png");
    let json = format!("{name}.json");
    for file in [png.as_str(), json.as_str()].into_iter().chain(RUNTIME_FILES.iter().chain(&TEMPLATES).map(|(file, _)| *file)) {
        sources.check(&dir.join(file))?;
    }
    let atlas = pack_atlas(project, images);
    atlas.image.save(dir.join(&png)).map_err(|e| e.to_string())?;
    let data = build_json(project, &atlas, &png);
    let text = serde_json::to_string(&data).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(json), &text).map_err(|e| e.to_string())?;
    for (file, src) in RUNTIME_FILES {
        std::fs::write(dir.join(file), src).map_err(|e| e.to_string())?;
    }
    for (file, src) in TEMPLATES {
        std::fs::write(dir.join(file), src.replace("__NAME__", name)).map_err(|e| e.to_string())?;
    }
    Ok(text.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn atlas_contains_images_exactly() {
        let mut p = Project::default();
        let mut images = Images::new();
        for (id, w, h, c) in [(10, 30, 50, 10u8), (11, 64, 20, 20), (12, 5, 5, 30)] {
            p.images.push(ImageAsset { id, name: format!("i{id}"), path: String::new() });
            images.insert(id, Arc::new(RgbaImage::from_fn(w, h, |x, y| image::Rgba([c, x as u8, y as u8, 255]))));
        }
        let atlas = pack_atlas(&p, &images);
        for (id, img) in &images {
            let [x, y, w, h] = atlas.regions[id];
            assert_eq!((w, h), (img.width(), img.height()));
            for yy in 0..h {
                for xx in 0..w {
                    assert_eq!(atlas.image.get_pixel(x + xx, y + yy), img.get_pixel(xx, yy));
                }
            }
        }
        // регионы не пересекаются
        let rs: Vec<[u32; 4]> = atlas.regions.values().copied().collect();
        for (i, a) in rs.iter().enumerate() {
            for b in &rs[i + 1..] {
                let overlap = a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3];
                assert!(!overlap);
            }
        }
        let j = build_json(&p, &atlas, "a.png");
        assert_eq!(j["format"], FORMAT);
        assert_eq!(j["images"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn export_to_project_directory_preserves_source_files() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("hero.json");
        std::fs::write(&source, "original").unwrap();
        let mut project = Project::default();
        project.images.push(ImageAsset { id: 10, name: "arm".into(), path: "arm.png".into() });
        let images = Images::from([(10, Arc::new(RgbaImage::new(1, 1)))]);
        assert!(export(&project, &images, dir.path(), "hero", Some(&source)).is_err());
        assert_eq!(std::fs::read_to_string(&source).unwrap(), "original");
        assert!(!dir.path().join("hero.png").exists());
    }
}
