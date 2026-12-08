//! Генератор демо-проекта (человечек с анимациями «ходьба» и «привет»).
//! Запуск: `cargo test -- --ignored make_demo` — файлы появятся в папке `demo/`.

use crate::model::*;
use image::{Rgba, RgbaImage};
use std::path::Path;

fn capsule(w: u32, h: u32, color: [u8; 3]) -> RgbaImage {
    let r = w as f32 / 2.0;
    let (ax, ay, by) = (w as f32 / 2.0, r, h as f32 - r);
    RgbaImage::from_fn(w, h, |x, y| {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let cy = py.clamp(ay, by);
        let d = ((px - ax).powi(2) + (py - cy).powi(2)).sqrt() - (r - 0.5);
        let a = (0.5 - d).clamp(0.0, 1.0);
        let k = if d > -2.5 { 0.55 } else { 1.0 };
        let c = color.map(|v| (v as f32 * k) as u8);
        Rgba([c[0], c[1], c[2], (a * 255.0) as u8])
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Face {
    Normal,
    Blink,
    Smile,
}

/// Голова анфас: глаза (открытые/закрытые) и рот (прямой/улыбка).
fn head(size: u32, color: [u8; 3], face: Face) -> RgbaImage {
    let mut img = capsule(size, size, color);
    let s = size as f32;
    let ink = Rgba([30, 30, 40, 255]);
    let seg = |px: f32, py: f32, a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((px - a.0) * dx + (py - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        ((px - a.0 - dx * t).powi(2) + (py - a.1 - dy * t).powi(2)).sqrt()
    };
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut on = false;
            for ex in [0.34 * s, 0.66 * s] {
                let ey = 0.42 * s;
                on |= match face {
                    Face::Blink => seg(px, py, (ex - 5.0, ey), (ex + 5.0, ey)) < 1.6,
                    _ => ((px - ex).powi(2) + (py - ey).powi(2)).sqrt() < 4.0,
                };
            }
            on |= match face {
                Face::Smile => {
                    let (cx, cy, r) = (0.5 * s, 0.56 * s, 0.2 * s);
                    let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
                    (d - r).abs() < 1.6 && py > cy + 2.0
                }
                _ => seg(px, py, (0.4 * s, 0.72 * s), (0.6 * s, 0.72 * s)) < 1.5,
            };
            if on && img.get_pixel(x, y).0[3] > 0 {
                img.put_pixel(x, y, ink);
            }
        }
    }
    img
}

/// Плащ: трапеция, расширяющаяся книзу.
fn cape(w: u32, h: u32, color: [u8; 3]) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let t = py / h as f32;
        let half = w as f32 * (0.28 + 0.22 * t);
        let dx = half - (px - w as f32 / 2.0).abs();
        let dy = (h as f32 - py).min(py);
        let d = dx.min(dy);
        let a = d.clamp(0.0, 1.0);
        let k = if d < 2.5 { 0.6 } else { 1.0 - 0.15 * t };
        let c = color.map(|v| (v as f32 * k) as u8);
        Rgba([c[0], c[1], c[2], (a * 255.0) as u8])
    })
}

struct Builder {
    p: Project,
}

impl Builder {
    fn image(&mut self, dir: &Path, name: &str, img: RgbaImage) -> u32 {
        img.save(dir.join(format!("{name}.png"))).unwrap();
        let id = self.p.alloc_id();
        self.p.images.push(ImageAsset { id, name: name.into(), path: format!("{name}.png") });
        id
    }

    #[allow(clippy::too_many_arguments)]
    fn bone(&mut self, name: &str, parent: u32, x: f32, y: f32, rot: f32, len: f32, img: Option<u32>, z: i32) -> u32 {
        let id = self.p.alloc_id();
        self.p.bones.push(Bone {
            id,
            name: name.into(),
            parent: Some(parent),
            setup: Transform { x, y, rotation: rot, ..Default::default() },
            length: len,
            // картинки нарисованы вертикально, а кость направлена по своей оси X → поворот картинки на 90°
            sprite: img.map(|image| Sprite {
                mesh: None,
                image,
                offset: Transform { x: len / 2.0, rotation: 90.0, ..Default::default() },
                z,
            }),
        });
        id
    }
}

fn rot_keys(a: &mut Animation, bone: u32, base: f32, keys: &[(i32, f32)]) {
    for &(f, d) in keys {
        a.set_key(bone, Channel::Rotate, f, [base + d, 0.0], Interp::Smooth);
    }
}

#[test]
#[ignore]
fn make_demo() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo");
    std::fs::create_dir_all(&dir).unwrap();
    // Демо мог отредактировать пользователь — перезаписываем только явно.
    if dir.join("человечек.json").exists() && std::env::var_os("DEMO_FORCE").is_none() {
        panic!("demo/человечек.json уже есть; для перезаписи запустите с DEMO_FORCE=1");
    }
    let mut b = Builder { p: Project::default() };
    b.p.animations.clear();
    let root = 1;

    let skin = [240, 200, 160];
    let i_torso = b.image(&dir, "torso", capsule(46, 104, [70, 130, 200]));
    let i_head = b.image(&dir, "head", head(60, skin, Face::Normal));
    let i_blink = b.image(&dir, "head_blink", head(60, skin, Face::Blink));
    let i_smile = b.image(&dir, "head_smile", head(60, skin, Face::Smile));
    let i_arm = b.image(&dir, "arm", capsule(22, 62, [70, 130, 200]));
    let i_hand = b.image(&dir, "forearm", capsule(18, 58, skin));
    let i_leg = b.image(&dir, "leg", capsule(26, 74, [60, 60, 80]));
    let i_cape = b.image(&dir, "cape", cape(80, 118, [190, 50, 60]));

    let torso = b.bone("торс", root, 0.0, -140.0, -90.0, 90.0, Some(i_torso), 0);
    let headb = b.bone("голова", torso, 92.0, 0.0, 0.0, 50.0, Some(i_head), 2);
    let arm_r = b.bone("плечо_п", torso, 78.0, 0.0, 180.0, 56.0, Some(i_arm), 1);
    let fore_r = b.bone("предпл_п", arm_r, 56.0, 0.0, 0.0, 52.0, Some(i_hand), 1);
    let arm_l = b.bone("плечо_л", torso, 78.0, 0.0, 180.0, 56.0, Some(i_arm), -2);
    let fore_l = b.bone("предпл_л", arm_l, 56.0, 0.0, 0.0, 52.0, Some(i_hand), -2);
    let leg_r = b.bone("бедро_п", torso, 4.0, 0.0, 180.0, 66.0, Some(i_leg), -1);
    let shin_r = b.bone("голень_п", leg_r, 66.0, 0.0, 0.0, 66.0, Some(i_leg), -1);
    let leg_l = b.bone("бедро_л", torso, 4.0, 0.0, 180.0, 66.0, Some(i_leg), -3);
    let shin_l = b.bone("голень_л", leg_l, 66.0, 0.0, 0.0, 66.0, Some(i_leg), -3);
    let _ = headb;

    // Плащ: цепочка из трёх костей за спиной + меш, который гнётся по ним, + физика с ветром.
    let cape1 = b.bone("плащ1", torso, 82.0, -16.0, 180.0, 38.0, None, 0);
    let cape2 = b.bone("плащ2", cape1, 38.0, 0.0, 0.0, 38.0, None, 0);
    let cape3 = b.bone("плащ3", cape2, 38.0, 0.0, 0.0, 38.0, None, 0);
    b.p.bone_mut(cape1).unwrap().sprite = Some(Sprite {
        image: i_cape,
        offset: Transform { x: 56.0, rotation: -90.0, ..Default::default() },
        z: -5,
        mesh: Some(MeshData { cols: 4, rows: 12, bones: vec![cape1, cape2, cape3] }),
    });
    let pid = b.p.alloc_id();
    b.p.physics.push(PhysicsConstraint {
        stiffness: 0.08,
        damping: 0.08,
        gravity: 500.0,
        wind: -400.0,
        gust: 0.8,
        ..PhysicsConstraint::new(pid, cape1)
    });

    // Ходьба: 30 кадров, цикл.
    let mut walk = Animation::new("ходьба");
    walk.length = 30;
    rot_keys(&mut walk, leg_r, 180.0, &[(0, 28.0), (15, -28.0), (30, 28.0)]);
    rot_keys(&mut walk, leg_l, 180.0, &[(0, -28.0), (15, 28.0), (30, -28.0)]);
    rot_keys(&mut walk, shin_r, 0.0, &[(0, 0.0), (8, -35.0), (15, -5.0), (30, 0.0)]);
    rot_keys(&mut walk, shin_l, 0.0, &[(0, -5.0), (15, 0.0), (23, -35.0), (30, -5.0)]);
    rot_keys(&mut walk, arm_r, 180.0, &[(0, -25.0), (15, 25.0), (30, -25.0)]);
    rot_keys(&mut walk, arm_l, 180.0, &[(0, 25.0), (15, -25.0), (30, 25.0)]);
    rot_keys(&mut walk, fore_r, 0.0, &[(0, -20.0), (15, -40.0), (30, -20.0)]);
    rot_keys(&mut walk, fore_l, 0.0, &[(0, -40.0), (15, -20.0), (30, -40.0)]);
    for (f, y) in [(0, -140.0), (7, -146.0), (15, -140.0), (22, -146.0), (30, -140.0)] {
        walk.set_key(torso, Channel::Translate, f, [0.0, y], Interp::Smooth);
    }

    // Привет: машет правой рукой.
    let mut wave = Animation::new("привет");
    wave.length = 40;
    rot_keys(&mut wave, arm_r, 180.0, &[(0, 0.0), (8, -150.0), (32, -150.0), (40, 0.0)]);
    rot_keys(&mut wave, fore_r, 0.0, &[(0, 0.0), (8, -30.0), (14, 30.0), (20, -30.0), (26, 30.0), (32, -30.0), (40, 0.0)]);
    rot_keys(&mut wave, headb, 0.0, &[(0, 0.0), (10, -10.0), (30, -10.0), (40, 0.0)]);

    // Моргание в ходьбе: смена картинки головы.
    for (f, img) in [(0, i_head), (18, i_blink), (21, i_head)] {
        walk.set_key(headb, Channel::Image, f, [img as f32, 0.0], Interp::Stepped);
    }
    // Улыбка и моргание в приветствии.
    for (f, img) in [(0, i_head), (6, i_smile), (20, i_blink), (23, i_smile), (34, i_head)] {
        wave.set_key(headb, Channel::Image, f, [img as f32, 0.0], Interp::Stepped);
    }

    // Поворот головы: меш на голове + ключи деформации (черты лица уезжают вбок, как на сфере).
    b.p.bone_mut(headb).unwrap().sprite.as_mut().unwrap().mesh = Some(MeshData { cols: 12, rows: 12, bones: vec![] });
    let turn_verts = |amount: f32| -> Vec<[f32; 2]> {
        let mut v = vec![];
        for r in 0..=12 {
            for c in 0..=12 {
                // координаты вершины в картинке 60×60 (центр в нуле)
                let (x, y) = (c as f32 / 12.0 * 60.0 - 30.0, r as f32 / 12.0 * 60.0 - 30.0);
                let d2 = (x * x + y * y) / (27.0 * 27.0);
                let k = (1.0 - d2).max(0.0);
                v.push([amount * k, -amount.abs() * 0.15 * k * (y / 30.0)]);
            }
        }
        v
    };
    let mut turn = Animation::new("поворот головы");
    turn.length = 60;
    for (f, amount) in [(0, 0.0), (12, 9.0), (26, 9.0), (38, -9.0), (50, -9.0), (60, 0.0)] {
        turn.set_deform_key(headb, f, turn_verts(amount), Interp::Smooth);
    }
    rot_keys(&mut turn, headb, 0.0, &[(0, 0.0), (12, 6.0), (26, 6.0), (38, -6.0), (50, -6.0), (60, 0.0)]);
    for (f, img) in [(0, i_head), (31, i_blink), (34, i_head)] {
        turn.set_key(headb, Channel::Image, f, [img as f32, 0.0], Interp::Stepped);
    }

    b.p.animations.push(walk);
    b.p.animations.push(wave);
    b.p.animations.push(turn);
    let json = serde_json::to_string_pretty(&b.p).unwrap();
    std::fs::write(dir.join("человечек.json"), json).unwrap();
}

/// Проверка экспорта на демо-проекте: `DEMO_OUT=папка cargo test -- --ignored export_demo`.
#[test]
#[ignore]
fn export_demo() {
    use std::sync::Arc;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo");
    let out = std::path::PathBuf::from(std::env::var("DEMO_OUT").unwrap());
    let p: Project = serde_json::from_str(&std::fs::read_to_string(dir.join("человечек.json")).unwrap()).unwrap();
    let images: crate::export::Images = p
        .images
        .iter()
        .map(|i| (i.id, Arc::new(image::open(dir.join(&i.path)).unwrap().to_rgba8())))
        .collect();
    for a in &p.animations {
        let (n, _) = crate::export::export_animation(&p, &images, a, &out, Some(&dir.join("человечек.json")), || true).unwrap();
        assert_eq!(n as i32, a.length);
    }
}

/// Цикл с физикой замыкается: поза в конце цикла ≈ поза кадра 0.
#[test]
fn demo_physics_loop_is_seamless() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo");
    let p: Project = serde_json::from_str(&std::fs::read_to_string(dir.join("человечек.json")).unwrap()).unwrap();
    let a = &p.animations[0];
    let cape3 = p.bones.iter().find(|b| b.name == "плащ3").unwrap().id;
    let tip = |f: f32| p.pose(Some(a), f).world(cape3).apply([38.0, 0.0]);
    let (start, end) = (tip(0.0), tip(a.length as f32));
    let d = ((start[0] - end[0]).powi(2) + (start[1] - end[1]).powi(2)).sqrt();
    assert!(d < 3.0, "рывок на стыке цикла: {d} px ({start:?} vs {end:?})");
}

/// Эталон для проверки JS-проигрывателя: экспорт демо + вершины, посчитанные редактором.
/// `RUNTIME_OUT=папка cargo test -- --ignored runtime_fixture`, затем
/// `node runtime/tests/verify.mjs папка`.
#[test]
#[ignore]
fn runtime_fixture() {
    use std::sync::Arc;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo");
    let out = std::path::PathBuf::from(std::env::var("RUNTIME_OUT").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let p: Project = serde_json::from_str(&std::fs::read_to_string(dir.join("человечек.json")).unwrap()).unwrap();
    let images: crate::export::Images = p
        .images
        .iter()
        .filter_map(|i| Some((i.id, Arc::new(image::open(dir.join(&i.path)).ok()?.to_rgba8()))))
        .collect();
    // Второй вариант: тот же персонаж + IK на ногу (2 кости) и руку (1 кость), неравномерный масштаб.
    let mut q = p.clone();
    let find = |q: &Project, n: &str| q.bones.iter().find(|b| b.name == n).map(|b| b.id).unwrap();
    let (thigh, shin, fore, root) = (find(&q, "бедро_п"), find(&q, "голень_п"), find(&q, "предпл_л"), q.bones[0].id);
    let (t1, t2, c1, c2) = (q.alloc_id(), q.alloc_id(), q.alloc_id(), q.alloc_id());
    for (id, x, y) in [(t1, 40.0, -20.0), (t2, -60.0, -150.0)] {
        q.bones.push(Bone { id, name: format!("цель{id}"), parent: Some(root), setup: Transform { x, y, ..Default::default() }, length: 0.0, sprite: None });
    }
    q.bone_mut(thigh).unwrap().setup.scale_x = 1.2;
    q.ik.push(IkConstraint { id: c1, name: "ik1".into(), bones: vec![thigh, shin], target: t1, mix: 1.0, bend_positive: false });
    q.ik.push(IkConstraint { id: c2, name: "ik2".into(), bones: vec![fore], target: t2, mix: 0.7, bend_positive: true });
    for a in &mut q.animations {
        a.set_key(t1, Channel::Translate, 0, [40.0, -20.0], Interp::Smooth);
        a.set_key(t1, Channel::Translate, a.length / 2, [10.0, -60.0], Interp::Smooth);
    }
    crate::runtime_export::export(&q, &images, &out, "demo_ik", Some(&dir.join("человечек.json"))).unwrap();
    std::fs::write(out.join("expected_ik.json"), serde_json::to_string(&fixture(&q, &images)).unwrap()).unwrap();

    crate::runtime_export::export(&p, &images, &out, "demo", Some(&dir.join("человечек.json"))).unwrap();
    std::fs::write(out.join("expected.json"), serde_json::to_string(&fixture(&p, &images)).unwrap()).unwrap();
}

#[cfg(test)]
fn fixture(p: &Project, images: &crate::export::Images) -> Vec<serde_json::Value> {
    let sizes = crate::export::sizes(images);
    let mut cases = vec![];
    for a in &p.animations {
        for f in [0.0, 3.0, 7.5, 12.0, a.length as f32 * 0.5, a.length as f32 - 1.0] {
            let pose = p.pose(Some(a), f);
            let items: Vec<serde_json::Value> = p
                .draw_list(&pose, &sizes)
                .iter()
                .map(|d| {
                    let flat: Vec<f32> = d.verts.iter().flat_map(|v| [v[0], v[1]]).collect();
                    serde_json::json!({ "bone": p.bone(d.bone).unwrap().name, "verts": flat })
                })
                .collect();
            cases.push(serde_json::json!({ "anim": a.name, "frame": f, "items": items }));
        }
    }
    cases
}
