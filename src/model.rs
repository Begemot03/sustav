//! Модель данных: кости, спрайты, анимации, ключи и расчёт позы.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Математика
// ---------------------------------------------------------------------------

/// Аффинное преобразование 2D: x' = a*x + c*y + tx; y' = b*x + d*y + ty.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub tx: f32,
    pub ty: f32,
}

impl Affine {
    pub const IDENTITY: Affine = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 };

    pub fn from_trs(x: f32, y: f32, rotation_deg: f32, sx: f32, sy: f32) -> Affine {
        let (s, c) = rotation_deg.to_radians().sin_cos();
        Affine { a: c * sx, b: s * sx, c: -s * sy, d: c * sy, tx: x, ty: y }
    }

    /// self ∘ o — сначала применяется `o`, затем `self`.
    pub fn mul(&self, o: &Affine) -> Affine {
        Affine {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            tx: self.a * o.tx + self.c * o.ty + self.tx,
            ty: self.b * o.tx + self.d * o.ty + self.ty,
        }
    }

    pub fn apply(&self, p: [f32; 2]) -> [f32; 2] {
        [self.a * p[0] + self.c * p[1] + self.tx, self.b * p[0] + self.d * p[1] + self.ty]
    }

    pub fn inverse(&self) -> Affine {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-12 {
            return Affine::IDENTITY;
        }
        let ia = self.d / det;
        let ib = -self.b / det;
        let ic = -self.c / det;
        let id = self.a / det;
        Affine {
            a: ia,
            b: ib,
            c: ic,
            d: id,
            tx: -(ia * self.tx + ic * self.ty),
            ty: -(ib * self.tx + id * self.ty),
        }
    }
}

// ---------------------------------------------------------------------------
// Скелет
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub x: f32,
    pub y: f32,
    /// Градусы, положительное значение — по часовой стрелке (ось Y направлена вниз).
    pub rotation: f32,
    pub scale_x: f32,
    pub scale_y: f32,
}

impl Default for Transform {
    fn default() -> Self {
        Transform { x: 0.0, y: 0.0, rotation: 0.0, scale_x: 1.0, scale_y: 1.0 }
    }
}

impl Transform {
    pub fn matrix(&self) -> Affine {
        Affine::from_trs(self.x, self.y, self.rotation, self.scale_x, self.scale_y)
    }

    pub fn get(&self, ch: Channel) -> [f32; 2] {
        match ch {
            Channel::Rotate => [self.rotation, 0.0],
            Channel::Translate => [self.x, self.y],
            Channel::Scale => [self.scale_x, self.scale_y],
            Channel::Image | Channel::Deform => [0.0, 0.0],
        }
    }

    pub fn set(&mut self, ch: Channel, v: [f32; 2]) {
        match ch {
            Channel::Rotate => self.rotation = v[0],
            Channel::Translate => {
                self.x = v[0];
                self.y = v[1];
            }
            Channel::Scale => {
                self.scale_x = v[0];
                self.scale_y = v[1];
            }
            Channel::Image | Channel::Deform => {}
        }
    }
}

/// Картинка, прикреплённая к кости.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Sprite {
    pub image: u32,
    #[serde(default)]
    pub offset: Transform,
    /// Порядок отрисовки: больше — выше.
    #[serde(default)]
    pub z: i32,
    /// Если задан — картинка рисуется сеткой, которая гнётся вслед за костями.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<MeshData>,
}

impl Sprite {
    pub fn new(image: u32) -> Sprite {
        Sprite { image, offset: Transform::default(), z: 0, mesh: None }
    }
}

/// Меш: картинка делится на сетку cols×rows, каждая вершина привязана к костям `bones`
/// с весами, которые считаются автоматически по расстоянию до костей в позе сетапа.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MeshData {
    pub cols: u32,
    pub rows: u32,
    pub bones: Vec<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Bone {
    pub id: u32,
    pub name: String,
    pub parent: Option<u32>,
    pub setup: Transform,
    pub length: f32,
    #[serde(default)]
    pub sprite: Option<Sprite>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ImageAsset {
    pub id: u32,
    pub name: String,
    /// Путь к PNG (в файле проекта — относительно папки проекта, если возможно).
    pub path: String,
}

// ---------------------------------------------------------------------------
// Анимация
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Channel {
    Rotate,
    Translate,
    Scale,
    /// Смена картинки кости (моргание, эмоции). Значение — id картинки, -1 — скрыть.
    /// Всегда ступенчатая интерполяция.
    Image,
    /// Деформация меша: смещения вершин (Key::verts) в пикселях картинки.
    Deform,
}

/// Значение ключа картинки «скрыть».
pub const IMAGE_HIDDEN: f32 = -1.0;

impl Channel {
    /// Каналы трансформации (без картинки).
    pub const TRANSFORM: [Channel; 3] = [Channel::Rotate, Channel::Translate, Channel::Scale];
    pub const ALL: [Channel; 5] = [Channel::Rotate, Channel::Translate, Channel::Scale, Channel::Image, Channel::Deform];

    pub fn label(self) -> &'static str {
        match self {
            Channel::Rotate => "Поворот",
            Channel::Translate => "Позиция",
            Channel::Scale => "Масштаб",
            Channel::Image => "Картинка",
            Channel::Deform => "Деформация",
        }
    }
}

/// Значение ключа картинки → id картинки (None — скрыта).
pub fn image_from_value(v: f32) -> Option<u32> {
    (v >= 0.0).then_some(v.round() as u32)
}

pub fn image_to_value(img: Option<u32>) -> f32 {
    img.map_or(IMAGE_HIDDEN, |i| i as f32)
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Interp {
    #[default]
    Linear,
    Smooth,
    Stepped,
}

impl Interp {
    pub const ALL: [Interp; 3] = [Interp::Linear, Interp::Smooth, Interp::Stepped];

    pub fn label(self) -> &'static str {
        match self {
            Interp::Linear => "Линейная",
            Interp::Smooth => "Плавная",
            Interp::Stepped => "Ступенька",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Key {
    pub frame: i32,
    /// Для поворота используется только value[0].
    pub value: [f32; 2],
    /// Интерполяция от этого ключа к следующему.
    #[serde(default)]
    pub interp: Interp,
    /// Только для деформации: смещение каждой вершины меша (в пикселях картинки).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verts: Vec<[f32; 2]>,
}

impl Key {
    pub fn new(frame: i32, value: [f32; 2], interp: Interp) -> Key {
        Key { frame, value, interp, verts: vec![] }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Track {
    pub bone: u32,
    #[serde(default)]
    pub rotate: Vec<Key>,
    #[serde(default)]
    pub translate: Vec<Key>,
    #[serde(default)]
    pub scale: Vec<Key>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub image: Vec<Key>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deform: Vec<Key>,
}

impl Track {
    pub fn new(bone: u32) -> Track {
        Track { bone, rotate: vec![], translate: vec![], scale: vec![], image: vec![], deform: vec![] }
    }

    pub fn keys(&self, ch: Channel) -> &Vec<Key> {
        match ch {
            Channel::Rotate => &self.rotate,
            Channel::Translate => &self.translate,
            Channel::Scale => &self.scale,
            Channel::Image => &self.image,
            Channel::Deform => &self.deform,
        }
    }

    pub fn keys_mut(&mut self, ch: Channel) -> &mut Vec<Key> {
        match ch {
            Channel::Rotate => &mut self.rotate,
            Channel::Translate => &mut self.translate,
            Channel::Scale => &mut self.scale,
            Channel::Image => &mut self.image,
            Channel::Deform => &mut self.deform,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rotate.is_empty() && self.translate.is_empty() && self.scale.is_empty() && self.image.is_empty() && self.deform.is_empty()
    }
}

/// Смещения вершин меша в момент `t` (ключи деформации).
pub fn sample_deform(keys: &[Key], t: f32) -> Option<Vec<[f32; 2]>> {
    let first = keys.first()?;
    let last = keys.last()?;
    if t <= first.frame as f32 {
        return Some(first.verts.clone());
    }
    if t >= last.frame as f32 {
        return Some(last.verts.clone());
    }
    let i = keys.partition_point(|k| (k.frame as f32) <= t) - 1;
    let (k0, k1) = (&keys[i], &keys[i + 1]);
    let mut u = (t - k0.frame as f32) / (k1.frame - k0.frame) as f32;
    match k0.interp {
        Interp::Stepped => return Some(k0.verts.clone()),
        Interp::Linear => {}
        Interp::Smooth => u = u * u * (3.0 - 2.0 * u),
    }
    if k0.verts.len() != k1.verts.len() {
        return Some(k0.verts.clone());
    }
    Some(k0.verts.iter().zip(&k1.verts).map(|(a, b)| [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u]).collect())
}

/// Значение канала в момент `t` (в кадрах, может быть дробным).
pub fn sample(keys: &[Key], t: f32) -> Option<[f32; 2]> {
    let first = keys.first()?;
    let last = keys.last()?;
    if t <= first.frame as f32 {
        return Some(first.value);
    }
    if t >= last.frame as f32 {
        return Some(last.value);
    }
    // keys отсортированы по кадру
    let i = keys.partition_point(|k| (k.frame as f32) <= t) - 1;
    let (k0, k1) = (&keys[i], &keys[i + 1]);
    let span = (k1.frame - k0.frame) as f32;
    let mut u = (t - k0.frame as f32) / span;
    match k0.interp {
        Interp::Stepped => return Some(k0.value),
        Interp::Linear => {}
        Interp::Smooth => u = u * u * (3.0 - 2.0 * u),
    }
    Some([
        k0.value[0] + (k1.value[0] - k0.value[0]) * u,
        k0.value[1] + (k1.value[1] - k0.value[1]) * u,
    ])
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Animation {
    pub name: String,
    pub fps: u32,
    /// Длина в кадрах. Воспроизводятся кадры 0..length, ключ на кадре `length`
    /// служит точкой замыкания цикла.
    pub length: i32,
    #[serde(default)]
    pub tracks: Vec<Track>,
}

impl Animation {
    pub fn new(name: impl Into<String>) -> Animation {
        Animation { name: name.into(), fps: 30, length: 30, tracks: vec![] }
    }

    pub fn track(&self, bone: u32) -> Option<&Track> {
        self.tracks.iter().find(|t| t.bone == bone)
    }

    pub fn track_mut(&mut self, bone: u32) -> &mut Track {
        if let Some(i) = self.tracks.iter().position(|t| t.bone == bone) {
            &mut self.tracks[i]
        } else {
            self.tracks.push(Track::new(bone));
            self.tracks.last_mut().unwrap()
        }
    }

    pub fn get_key(&self, bone: u32, ch: Channel, frame: i32) -> Option<&Key> {
        self.track(bone)?.keys(ch).iter().find(|k| k.frame == frame)
    }

    /// Создаёт или обновляет ключ. Для нового ключа используется `interp`.
    pub fn set_key(&mut self, bone: u32, ch: Channel, frame: i32, value: [f32; 2], interp: Interp) {
        let interp = if ch == Channel::Image { Interp::Stepped } else { interp };
        let keys = self.track_mut(bone).keys_mut(ch);
        match keys.binary_search_by_key(&frame, |k| k.frame) {
            Ok(i) => keys[i].value = value,
            Err(i) => keys.insert(i, Key::new(frame, value, interp)),
        }
    }

    pub fn insert_key(&mut self, bone: u32, ch: Channel, mut key: Key) {
        if ch == Channel::Image {
            key.interp = Interp::Stepped;
        }
        let keys = self.track_mut(bone).keys_mut(ch);
        match keys.binary_search_by_key(&key.frame, |k| k.frame) {
            Ok(i) => keys[i] = key,
            Err(i) => keys.insert(i, key),
        }
    }

    /// Ставит/обновляет ключ деформации меша.
    pub fn set_deform_key(&mut self, bone: u32, frame: i32, verts: Vec<[f32; 2]>, interp: Interp) {
        let keys = self.track_mut(bone).keys_mut(Channel::Deform);
        match keys.binary_search_by_key(&frame, |k| k.frame) {
            Ok(i) => keys[i].verts = verts,
            Err(i) => keys.insert(i, Key { verts, ..Key::new(frame, [0.0, 0.0], interp) }),
        }
    }

    pub fn remove_key(&mut self, bone: u32, ch: Channel, frame: i32) -> Option<Key> {
        let i = self.tracks.iter().position(|t| t.bone == bone)?;
        let keys = self.tracks[i].keys_mut(ch);
        let k = keys.iter().position(|k| k.frame == frame).map(|p| keys.remove(p));
        if self.tracks[i].is_empty() {
            self.tracks.remove(i);
        }
        k
    }

    pub fn remove_bone(&mut self, bone: u32) {
        self.tracks.retain(|t| t.bone != bone);
    }

    /// Заменяет ключи картинки кости на `count` морганий длиной `len` кадров,
    /// равномерно разнесённых по анимации (не на стыке цикла).
    pub fn add_blinks(&mut self, bone: u32, open: u32, closed: u32, count: i32, len: i32) {
        let total = self.length.max(1);
        let len = len.clamp(1, (total - 2).max(1));
        self.track_mut(bone).image.clear();
        self.set_key(bone, Channel::Image, 0, [open as f32, 0.0], Interp::Stepped);
        for i in 0..count.max(1) {
            let start = (((i as f32 + 0.6) * total as f32) / count.max(1) as f32).round() as i32;
            let start = start.clamp(1, (total - len - 1).max(1));
            self.set_key(bone, Channel::Image, start, [closed as f32, 0.0], Interp::Stepped);
            self.set_key(bone, Channel::Image, start + len, [open as f32, 0.0], Interp::Stepped);
        }
    }

    /// Кадр последнего ключа во всей анимации.
    pub fn last_key_frame(&self) -> i32 {
        self.tracks
            .iter()
            .flat_map(|t| Channel::ALL.into_iter().filter_map(|c| t.keys(c).last().map(|k| k.frame)))
            .max()
            .unwrap_or(0)
    }
}

// ---------------------------------------------------------------------------
// Проект
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Project {
    pub bones: Vec<Bone>,
    #[serde(default)]
    pub images: Vec<ImageAsset>,
    #[serde(default)]
    pub animations: Vec<Animation>,
    /// Ограничения IK, применяются по порядку после расчёта позы по ключам.
    #[serde(default)]
    pub ik: Vec<IkConstraint>,
    /// Физика (пружинящие цепочки: плащ, волосы, хвост), применяется после IK.
    #[serde(default)]
    pub physics: Vec<PhysicsConstraint>,
    pub next_id: u32,
}

/// Физика на кость `bone` и всех её потомков: кости отстают, раскачиваются,
/// провисают под гравитацией и колышутся на ветру. Работает только при проигрывании анимации.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PhysicsConstraint {
    pub id: u32,
    pub bone: u32,
    /// Насколько сильно кость тянется к позе из ключей (0..1 за кадр).
    pub stiffness: f32,
    /// Затухание скорости (0 — качается долго, 1 — сразу останавливается).
    pub damping: f32,
    /// Гравитация, пикс/с² (вниз).
    pub gravity: f32,
    /// Ветер, пикс/с² (по X; минус — влево).
    pub wind: f32,
    /// Порывистость ветра 0..1.
    pub gust: f32,
    /// Влияние 0..1.
    pub mix: f32,
}

impl PhysicsConstraint {
    pub fn new(id: u32, bone: u32) -> PhysicsConstraint {
        PhysicsConstraint { id, bone, stiffness: 0.15, damping: 0.12, gravity: 300.0, wind: 0.0, gust: 0.5, mix: 1.0 }
    }
}

/// IK: цепочка из 1 или 2 костей тянется концом к кости-цели.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct IkConstraint {
    pub id: u32,
    pub name: String,
    /// [кость] или [родитель, ребёнок]; ребёнок обязан быть прямым потомком родителя.
    pub bones: Vec<u32>,
    pub target: u32,
    /// Влияние: 0 — только ключи (FK), 1 — полностью IK.
    #[serde(default = "one")]
    pub mix: f32,
    /// Направление сгиба для цепочки из двух костей.
    #[serde(default = "yes")]
    pub bend_positive: bool,
}

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}

/// Приводит угол к диапазону [-180, 180].
pub fn wrap_deg(d: f32) -> f32 {
    (d + 180.0).rem_euclid(360.0) - 180.0
}

/// Угол (в градусах) мирового вектора `v` в локальных координатах матрицы `m`.
fn angle_in(m: &Affine, v: [f32; 2]) -> f32 {
    let inv = m.inverse();
    let x = inv.a * v[0] + inv.c * v[1];
    let y = inv.b * v[0] + inv.d * v[1];
    y.atan2(x).to_degrees()
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn dist_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    if l2 < 1e-9 {
        return dist(p, a);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0);
    dist(p, [a[0] + dx * t, a[1] + dy * t])
}

impl Default for Project {
    fn default() -> Self {
        Project {
            bones: vec![Bone {
                id: 1,
                name: "root".into(),
                parent: None,
                setup: Transform::default(),
                length: 0.0,
                sprite: None,
            }],
            images: vec![],
            animations: vec![Animation::new("анимация")],
            ik: vec![],
            physics: vec![],
            next_id: 2,
        }
    }
}

/// Поза скелета: локальные и мировые преобразования каждой кости.
#[derive(Clone, Debug, Default)]
pub struct Pose {
    pub local: HashMap<u32, Transform>,
    pub world: HashMap<u32, Affine>,
    /// Картинка, заданная ключами (перекрывает картинку сетапа); None — скрыта.
    pub image: HashMap<u32, Option<u32>>,
    /// Смещения вершин меша из ключей деформации.
    pub deform: HashMap<u32, Vec<[f32; 2]>>,
}

impl Pose {
    pub fn world(&self, bone: u32) -> Affine {
        self.world.get(&bone).copied().unwrap_or(Affine::IDENTITY)
    }

    pub fn local(&self, bone: u32) -> Transform {
        self.local.get(&bone).copied().unwrap_or_default()
    }
}

/// Готовая к отрисовке картинка: треугольники в мировых координатах.
#[derive(Clone, Debug)]
pub struct DrawItem {
    pub bone: u32,
    pub image: u32,
    pub verts: Vec<[f32; 2]>,
    /// Текстурные координаты 0..1.
    pub uvs: Vec<[f32; 2]>,
    pub tris: Vec<[u32; 3]>,
    /// Контур (индексы вершин по периметру).
    pub outline: Vec<u32>,
    pub is_mesh: bool,
}

impl DrawItem {
    /// Текстурные координаты точки `p`, если она внутри какого-либо треугольника.
    pub fn uv_at(&self, p: [f32; 2]) -> Option<[f32; 2]> {
        for t in &self.tris {
            let [a, b, c] = t.map(|i| self.verts[i as usize]);
            let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
            if det.abs() < 1e-9 {
                continue;
            }
            let l0 = ((b[1] - c[1]) * (p[0] - c[0]) + (c[0] - b[0]) * (p[1] - c[1])) / det;
            let l1 = ((c[1] - a[1]) * (p[0] - c[0]) + (a[0] - c[0]) * (p[1] - c[1])) / det;
            let l2 = 1.0 - l0 - l1;
            if l0 >= 0.0 && l1 >= 0.0 && l2 >= 0.0 {
                let [ua, ub, uc] = t.map(|i| self.uvs[i as usize]);
                return Some([
                    ua[0] * l0 + ub[0] * l1 + uc[0] * l2,
                    ua[1] * l0 + ub[1] * l1 + uc[1] * l2,
                ]);
            }
        }
        None
    }
}

impl Project {
    pub fn free_animation_name(&self, base: String) -> String {
        let mut name = base.clone();
        let mut suffix = 2;
        while self.animations.iter().any(|a| a.name == name) {
            name = format!("{base} {suffix}");
            suffix += 1;
        }
        name
    }

    pub fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn bone(&self, id: u32) -> Option<&Bone> {
        self.bones.iter().find(|b| b.id == id)
    }

    pub fn bone_mut(&mut self, id: u32) -> Option<&mut Bone> {
        self.bones.iter_mut().find(|b| b.id == id)
    }

    pub fn image(&self, id: u32) -> Option<&ImageAsset> {
        self.images.iter().find(|i| i.id == id)
    }

    /// Является ли `ancestor` предком `bone` (или им самим).
    pub fn is_ancestor(&self, ancestor: u32, bone: u32) -> bool {
        let mut cur = Some(bone);
        let mut guard = 0;
        while let Some(c) = cur {
            if c == ancestor {
                return true;
            }
            cur = self.bone(c).and_then(|b| b.parent);
            guard += 1;
            if guard > 10_000 {
                break;
            }
        }
        false
    }

    /// Кости в порядке иерархии (родитель раньше детей) с глубиной вложенности.
    pub fn hierarchy(&self) -> Vec<(u32, usize)> {
        let mut out = Vec::with_capacity(self.bones.len());
        fn visit(p: &Project, id: u32, depth: usize, out: &mut Vec<(u32, usize)>) {
            out.push((id, depth));
            for b in p.bones.iter().filter(|b| b.parent == Some(id)) {
                visit(p, b.id, depth + 1, out);
            }
        }
        for b in &self.bones {
            let orphan = match b.parent {
                None => true,
                Some(p) => self.bone(p).is_none(),
            };
            if orphan {
                visit(self, b.id, 0, &mut out);
            }
        }
        out
    }

    /// Удаляет кость вместе с дочерними.
    pub fn remove_bone(&mut self, id: u32) {
        let doomed: Vec<u32> =
            self.bones.iter().filter(|b| self.is_ancestor(id, b.id)).map(|b| b.id).collect();
        self.bones.retain(|b| !doomed.contains(&b.id));
        self.ik.retain(|c| !doomed.contains(&c.target) && c.bones.iter().all(|b| !doomed.contains(b)));
        self.physics.retain(|c| !doomed.contains(&c.bone));
        for b in &mut self.bones {
            if let Some(m) = b.sprite.as_mut().and_then(|s| s.mesh.as_mut()) {
                m.bones.retain(|x| !doomed.contains(x));
            }
        }
        for a in &mut self.animations {
            for d in &doomed {
                a.remove_bone(*d);
            }
        }
    }

    pub fn remove_image(&mut self, id: u32) {
        self.images.retain(|i| i.id != id);
        for b in &mut self.bones {
            if b.sprite.as_ref().is_some_and(|s| s.image == id) {
                b.sprite = None;
            }
        }
        for key in self.animations.iter_mut().flat_map(|a| &mut a.tracks).flat_map(|t| &mut t.image) {
            if image_from_value(key.value[0]) == Some(id) {
                key.value[0] = IMAGE_HIDDEN;
            }
        }
    }

    /// Ограничение IK, в цепочку которого входит кость (только с ненулевым влиянием).
    pub fn ik_of_chain_bone(&self, bone: u32) -> Option<&IkConstraint> {
        self.ik.iter().find(|c| c.mix > 0.0 && c.bones.contains(&bone))
    }

    /// Кость и все её потомки в порядке иерархии.
    pub fn subtree(&self, bone: u32) -> Vec<u32> {
        self.hierarchy().into_iter().map(|(id, _)| id).filter(|id| self.is_ancestor(bone, *id)).collect()
    }

    /// Ограничение физики, под действием которого находится кость.
    pub fn physics_root_of(&self, bone: u32) -> Option<&PhysicsConstraint> {
        self.physics.iter().find(|c| self.is_ancestor(c.bone, bone))
    }

    /// Поза в момент `frame` анимации (или поза сетапа, если анимации нет).
    /// С анимацией учитывается физика.
    pub fn pose(&self, anim: Option<&Animation>, frame: f32) -> Pose {
        let Some(a) = anim.filter(|_| self.has_physics()) else {
            return self.pose_static(anim, frame);
        };
        let whole = frame.floor().max(0.0) as i32;
        let mut step = self.physics_steps(a, frame - whole as f32);
        for i in 0..whole {
            step(i as f32);
        }
        step(whole as f32)
    }

    fn has_physics(&self) -> bool {
        self.physics.iter().any(|c| c.mix > 0.0 && self.bone(c.bone).is_some())
    }

    /// Копия итератора продолжает с того же состояния после прогрева.
    pub fn frame_poses<'a>(&'a self, anim: &'a Animation) -> impl Iterator<Item = Pose> + Clone + 'a {
        let mut physics = self.has_physics().then(|| self.physics_steps(anim, 0.0));
        (0..anim.length.max(1)).map(move |frame| match &mut physics {
            Some(step) => step(frame as f32),
            None => self.pose_static(Some(anim), frame as f32),
        })
    }

    /// Прогрев заканчивается перед первым кадром. Дальше вызывающий передаёт последовательные шаги.
    fn physics_steps<'a>(&'a self, anim: &'a Animation, offset: f32) -> impl FnMut(f32) -> Pose + Clone + 'a {
        let order = self.hierarchy();
        let len = anim.length.max(1);
        let dt = 1.0 / anim.fps.max(1) as f32;
        // Разгон: минимум 2 цикла и 4 секунды, чтобы колебания успели установиться.
        let warmup = (2 * len).max(4 * anim.fps.max(1) as i32);
        // Число колебаний порывов за цикл (~0.4 и ~0.9 Гц).
        let seconds = len as f32 * dt;
        let k1 = (seconds * 0.37).round().max(1.0);
        let k2 = (seconds * 0.9).round().max(k1 + 1.0);
        let groups: Vec<(&PhysicsConstraint, Vec<u32>)> = self
            .physics
            .iter()
            .filter(|c| c.mix > 0.0 && self.bone(c.bone).is_some())
            .map(|c| (c, self.subtree(c.bone)))
            .collect();
        // Положение конца кости и его положение на прошлом шаге.
        let mut state: HashMap<u32, ([f32; 2], [f32; 2])> = HashMap::new();
        let mut step = move |frame: f32| {
            let t = frame + offset;
            let ta = if t < 0.0 { t.rem_euclid(len as f32) } else { t };
            let mut pose = self.pose_static(Some(anim), ta);
            // Порывы ветра периодичны по длине анимации — цикл замыкается без рывка.
            let phase = std::f32::consts::TAU * t / len as f32;
            for (c, bones) in &groups {
                let wave = 0.6 * (phase * k1).sin() + 0.4 * (phase * k2 + 1.3).sin();
                let gust = 1.0 + c.gust.clamp(0.0, 1.0) * wave;
                let force = [c.wind * gust * dt * dt, c.gravity * dt * dt];
                let (stiff, damp) = (c.stiffness.clamp(0.0, 1.0), c.damping.clamp(0.0, 1.0));
                for &b in bones {
                    let len_b = self.bone(b).map_or(0.0, |x| x.length);
                    if len_b < 1e-3 {
                        continue;
                    }
                    let w = pose.world(b);
                    let origin = w.apply([0.0, 0.0]);
                    let target = w.apply([len_b, 0.0]);
                    let real_len = dist(origin, target);
                    let (p, prev) = state.get(&b).copied().unwrap_or((target, target));
                    let mut np = [
                        p[0] + (p[0] - prev[0]) * (1.0 - damp) + force[0],
                        p[1] + (p[1] - prev[1]) * (1.0 - damp) + force[1],
                    ];
                    np = [np[0] + (target[0] - np[0]) * stiff, np[1] + (target[1] - np[1]) * stiff];
                    // Длина кости не меняется.
                    let d = [np[0] - origin[0], np[1] - origin[1]];
                    let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
                    np = if l > 1e-4 { [origin[0] + d[0] / l * real_len, origin[1] + d[1] / l * real_len] } else { target };
                    state.insert(b, (np, p));
                    let ang = angle_in(&self.parent_world(&pose, b), d);
                    if l > 1e-4 {
                        self.aim_bone(&order, &mut pose, b, ang, c.mix.clamp(0.0, 1.0));
                    }
                }
            }
            pose
        };
        for i in -warmup..0 {
            step(i as f32);
        }
        step
    }

    /// Поза по ключам + IK, без физики.
    pub fn pose_static(&self, anim: Option<&Animation>, frame: f32) -> Pose {
        let order = self.hierarchy();
        let mut pose = Pose::default();
        for (id, _) in &order {
            let mut t = self.bone(*id).unwrap().setup;
            if let Some(track) = anim.and_then(|a| a.track(*id)) {
                for ch in Channel::TRANSFORM {
                    if let Some(v) = sample(track.keys(ch), frame) {
                        t.set(ch, v);
                    }
                }
                if let Some(v) = sample(&track.image, frame) {
                    pose.image.insert(*id, image_from_value(v[0]));
                }
                if let Some(d) = sample_deform(&track.deform, frame) {
                    pose.deform.insert(*id, d);
                }
            }
            pose.local.insert(*id, t);
        }
        self.compute_world(&order, &mut pose);
        self.apply_ik(&order, &mut pose);
        pose
    }

    fn compute_world(&self, order: &[(u32, usize)], pose: &mut Pose) {
        for (id, _) in order {
            let bone = self.bone(*id).unwrap();
            let m = pose.local(*id).matrix();
            let world = match bone.parent.and_then(|p| pose.world.get(&p).copied()) {
                Some(pw) => pw.mul(&m),
                None => m,
            };
            pose.world.insert(*id, world);
        }
    }

    fn parent_world(&self, pose: &Pose, bone: u32) -> Affine {
        self.bone(bone).and_then(|b| b.parent).map_or(Affine::IDENTITY, |p| pose.world(p))
    }

    /// Задаёт кости поворот `angle_in_parent` (в пространстве родителя) с учётом влияния `mix`
    /// и пересчитывает мировые матрицы.
    fn aim_bone(&self, order: &[(u32, usize)], pose: &mut Pose, bone: u32, angle_in_parent: f32, mix: f32) {
        let Some(t) = pose.local.get_mut(&bone) else { return };
        t.rotation += wrap_deg(angle_in_parent - t.rotation) * mix;
        self.compute_world(order, pose);
    }

    fn apply_ik(&self, order: &[(u32, usize)], pose: &mut Pose) {
        for c in &self.ik {
            let mix = c.mix.clamp(0.0, 1.0);
            if mix <= 0.0 || self.bone(c.target).is_none() {
                continue;
            }
            let target = pose.world(c.target).apply([0.0, 0.0]);
            match *c.bones.as_slice() {
                [a] if self.bone(a).is_some() => self.solve_one(order, pose, a, target, mix),
                [a, b] if self.bone(a).is_some() && self.bone(b).is_some_and(|bb| bb.parent == Some(a)) => {
                    self.solve_two(order, pose, a, b, target, mix, c.bend_positive)
                }
                _ => {}
            }
        }
    }

    fn solve_one(&self, order: &[(u32, usize)], pose: &mut Pose, a: u32, target: [f32; 2], mix: f32) {
        let local = pose.local(a);
        let p = self.parent_world(pose, a).inverse().apply(target);
        if (p[0] - local.x).abs() + (p[1] - local.y).abs() < 1e-4 {
            return;
        }
        let ang = (p[1] - local.y).atan2(p[0] - local.x).to_degrees();
        self.aim_bone(order, pose, a, ang, mix);
    }

    #[allow(clippy::too_many_arguments)]
    fn solve_two(&self, order: &[(u32, usize)], pose: &mut Pose, a: u32, b: u32, target: [f32; 2], mix: f32, bend: bool) {
        let (la, lb) = (pose.local(a), pose.local(b));
        let len_b = self.bone(b).map_or(0.0, |x| x.length);
        let pa = pose.world(a).apply([0.0, 0.0]);
        let pb = pose.world(b).apply([0.0, 0.0]);
        let tip = pose.world(b).apply([len_b, 0.0]);
        let (l1, l2) = (dist(pa, pb), dist(pb, tip));
        if l1 < 1e-3 || l2 < 1e-3 {
            // Вырожденная цепочка — достаточно навести одну кость.
            self.solve_one(order, pose, a, target, mix);
            return;
        }
        let d = dist(pa, target).max(1e-4);
        let cos = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
        let base = (target[1] - pa[1]).atan2(target[0] - pa[0]);
        let theta = base + if bend { cos.acos() } else { -cos.acos() };
        // Направление «начало A → начало B» в мире; переводим в пространство родителя A
        // и вычитаем смещение B относительно оси A.
        let dir = [theta.cos(), theta.sin()];
        let offset = (lb.y * la.scale_y).atan2(lb.x * la.scale_x).to_degrees();
        let ang_a = angle_in(&self.parent_world(pose, a), dir) - offset;
        self.aim_bone(order, pose, a, ang_a, mix);
        // Теперь B: из нового положения направляем на цель.
        let pb = pose.world(b).apply([0.0, 0.0]);
        let ang_b = angle_in(&pose.world(a), [target[0] - pb[0], target[1] - pb[1]]);
        self.aim_bone(order, pose, b, ang_b, mix);
    }

    /// Спрайты в порядке отрисовки (снизу вверх). `sizes` — размеры картинок в пикселях.
    pub fn draw_list(&self, pose: &Pose, sizes: &HashMap<u32, [f32; 2]>) -> Vec<DrawItem> {
        let order: HashMap<u32, usize> =
            self.hierarchy().into_iter().enumerate().map(|(i, (id, _))| (id, i)).collect();
        let has_mesh = self.bones.iter().any(|b| b.sprite.as_ref().is_some_and(|s| s.mesh.is_some()));
        let setup = has_mesh.then(|| self.pose_static(None, 0.0));
        let mut items: Vec<(i32, usize, DrawItem)> = self
            .bones
            .iter()
            .filter_map(|b| {
                let s = b.sprite.as_ref()?;
                let image = pose.image.get(&b.id).copied().unwrap_or(Some(s.image))?;
                self.image(image)?;
                let size = *sizes.get(&image)?;
                let item = self.sprite_geometry(b, s, image, size, pose, setup.as_ref());
                Some((s.z, order.get(&b.id).copied().unwrap_or(0), item))
            })
            .collect();
        items.sort_by_key(|(z, o, _)| (*z, *o));
        items.into_iter().map(|(_, _, d)| d).collect()
    }

    fn sprite_geometry(&self, bone: &Bone, s: &Sprite, image: u32, size: [f32; 2], pose: &Pose, setup: Option<&Pose>) -> DrawItem {
        let (cols, rows) = s.mesh.as_ref().map_or((1, 1), |m| (m.cols.clamp(1, 64), m.rows.clamp(1, 64)));
        let [w, h] = size;
        let mut uvs = Vec::with_capacity(((cols + 1) * (rows + 1)) as usize);
        for r in 0..=rows {
            for c in 0..=cols {
                uvs.push([c as f32 / cols as f32, r as f32 / rows as f32]);
            }
        }
        // Положение вершин в пикселях картинки (центр в нуле) + деформация из ключей.
        let deform = pose.deform.get(&bone.id).filter(|d| d.len() == uvs.len());
        let locals: Vec<[f32; 2]> = uvs
            .iter()
            .enumerate()
            .map(|(i, uv)| {
                let o = deform.map_or([0.0, 0.0], |d| d[i]);
                [(uv[0] - 0.5) * w + o[0], (uv[1] - 0.5) * h + o[1]]
            })
            .collect();

        let mesh_bones: Vec<u32> = s
            .mesh
            .as_ref()
            .map(|m| m.bones.iter().copied().filter(|b| self.bone(*b).is_some()).collect())
            .unwrap_or_default();
        let verts: Vec<[f32; 2]> = match setup {
            Some(setup) if !mesh_bones.is_empty() => {
                // Линейное скиннинг-смешивание: вершина в позе сетапа переносится каждой костью
                // (поза кости × обратная поза сетапа) и результаты смешиваются по весам.
                let sprite_setup = setup.world(bone.id).mul(&s.offset.matrix());
                let infl: Vec<([f32; 2], [f32; 2], Affine)> = mesh_bones
                    .iter()
                    .map(|&mb| {
                        let sw = setup.world(mb);
                        let len = self.bone(mb).map_or(0.0, |x| x.length);
                        (sw.apply([0.0, 0.0]), sw.apply([len, 0.0]), pose.world(mb).mul(&sw.inverse()))
                    })
                    .collect();
                // Веса — по исходной (недеформированной) вершине: так их можно посчитать один раз.
                locals
                    .iter()
                    .zip(&uvs)
                    .map(|(l, uv)| {
                        let base = sprite_setup.apply([(uv[0] - 0.5) * w, (uv[1] - 0.5) * h]);
                        let vs = sprite_setup.apply(*l);
                        let ws: Vec<f32> = infl.iter().map(|(a, b, _)| 1.0 / (dist_to_segment(base, *a, *b) + 1.0).powi(2)).collect();
                        let total: f32 = ws.iter().sum();
                        let mut out = [0.0, 0.0];
                        for ((_, _, m), wgt) in infl.iter().zip(ws) {
                            let p = m.apply(vs);
                            out[0] += p[0] * wgt / total;
                            out[1] += p[1] * wgt / total;
                        }
                        out
                    })
                    .collect()
            }
            _ => {
                let m = pose.world(bone.id).mul(&s.offset.matrix());
                locals.iter().map(|l| m.apply(*l)).collect()
            }
        };
        let stride = cols + 1;
        let mut tris = Vec::with_capacity((cols * rows * 2) as usize);
        for r in 0..rows {
            for c in 0..cols {
                let i0 = r * stride + c;
                let (i1, i2) = (i0 + 1, i0 + stride);
                let i3 = i2 + 1;
                tris.push([i0, i1, i3]);
                tris.push([i0, i3, i2]);
            }
        }
        let mut outline = vec![];
        outline.extend(0..=cols);
        outline.extend((1..=rows).map(|r| r * stride + cols));
        outline.extend((0..cols).rev().map(|c| rows * stride + c));
        outline.extend((1..rows).rev().map(|r| r * stride));
        DrawItem { bone: bone.id, image, verts, uvs, tris, outline, is_mesh: s.mesh.is_some() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
    }

    #[test]
    fn affine_inverse_roundtrip() {
        let m = Affine::from_trs(10.0, -5.0, 37.0, 2.0, 0.5);
        let p = [3.0, 4.0];
        assert!(close(m.inverse().apply(m.apply(p)), p));
    }

    #[test]
    fn child_follows_parent_rotation() {
        let parent = Affine::from_trs(0.0, 0.0, 90.0, 1.0, 1.0);
        let child = Affine::from_trs(10.0, 0.0, 0.0, 1.0, 1.0);
        // кость-ребёнок на расстоянии 10 по оси X родителя, родитель повёрнут на 90°
        assert!(close(parent.mul(&child).apply([0.0, 0.0]), [0.0, 10.0]));
    }

    #[test]
    fn sampling() {
        let keys = vec![
            Key::new(0, [0.0, 0.0], Interp::Linear),
            Key::new(10, [100.0, 0.0], Interp::Stepped),
            Key::new(20, [0.0, 0.0], Interp::Linear),
        ];
        assert!(close(sample(&keys, -5.0).unwrap(), [0.0, 0.0]));
        assert!(close(sample(&keys, 5.0).unwrap(), [50.0, 0.0]));
        assert!(close(sample(&keys, 15.0).unwrap(), [100.0, 0.0]));
        assert!(close(sample(&keys, 25.0).unwrap(), [0.0, 0.0]));
        assert!(sample(&[], 1.0).is_none());
    }

    #[test]
    fn keys_stay_sorted_and_tracks_cleanup() {
        let mut a = Animation::new("a");
        a.set_key(1, Channel::Rotate, 10, [1.0, 0.0], Interp::Linear);
        a.set_key(1, Channel::Rotate, 0, [2.0, 0.0], Interp::Linear);
        a.set_key(1, Channel::Rotate, 10, [3.0, 0.0], Interp::Smooth);
        let k = &a.track(1).unwrap().rotate;
        assert_eq!(k.iter().map(|k| k.frame).collect::<Vec<_>>(), vec![0, 10]);
        assert_eq!(k[1].value[0], 3.0);
        assert_eq!(k[1].interp, Interp::Linear);
        a.remove_key(1, Channel::Rotate, 0);
        a.remove_key(1, Channel::Rotate, 10);
        assert!(a.tracks.is_empty());
    }

    #[test]
    fn remove_bone_removes_children_and_tracks() {
        let mut p = Project::default();
        let a = p.alloc_id();
        p.bones.push(Bone { id: a, name: "a".into(), parent: Some(1), setup: Transform::default(), length: 10.0, sprite: None });
        let b = p.alloc_id();
        p.bones.push(Bone { id: b, name: "b".into(), parent: Some(a), setup: Transform::default(), length: 10.0, sprite: None });
        p.animations[0].set_key(b, Channel::Rotate, 0, [1.0, 0.0], Interp::Linear);
        p.remove_bone(a);
        assert_eq!(p.bones.len(), 1);
        assert!(p.animations[0].tracks.is_empty());
    }

    fn chain() -> (Project, u32, u32, u32) {
        let mut p = Project::default();
        let a = p.alloc_id();
        p.bones.push(Bone { id: a, name: "a".into(), parent: Some(1), setup: Transform { x: 10.0, ..Default::default() }, length: 50.0, sprite: None });
        let b = p.alloc_id();
        p.bones.push(Bone { id: b, name: "b".into(), parent: Some(a), setup: Transform { x: 50.0, ..Default::default() }, length: 40.0, sprite: None });
        let t = p.alloc_id();
        p.bones.push(Bone { id: t, name: "t".into(), parent: Some(1), setup: Transform { x: 40.0, y: 50.0, ..Default::default() }, length: 0.0, sprite: None });
        (p, a, b, t)
    }

    #[test]
    fn ik_two_bones_reaches_target() {
        let (mut p, a, b, t) = chain();
        for bend in [true, false] {
            p.ik = vec![IkConstraint { id: 99, name: "ik".into(), bones: vec![a, b], target: t, mix: 1.0, bend_positive: bend }];
            let pose = p.pose(None, 0.0);
            let tip = pose.world(b).apply([40.0, 0.0]);
            assert!(close(tip, [40.0, 50.0]), "bend={bend} tip={tip:?}");
            // длины костей сохраняются
            assert!(close(pose.world(a).apply([0.0, 0.0]), [10.0, 0.0]));
        }
    }

    #[test]
    fn ik_two_bones_out_of_reach_points_at_target() {
        let (mut p, a, b, t) = chain();
        p.bone_mut(t).unwrap().setup = Transform { x: 10.0, y: 500.0, ..Default::default() };
        p.ik = vec![IkConstraint { id: 99, name: "ik".into(), bones: vec![a, b], target: t, mix: 1.0, bend_positive: true }];
        let pose = p.pose(None, 0.0);
        assert!(close(pose.world(b).apply([40.0, 0.0]), [10.0, 90.0]));
    }

    #[test]
    fn ik_one_bone_and_mix() {
        let (mut p, a, _b, t) = chain();
        p.ik = vec![IkConstraint { id: 99, name: "ik".into(), bones: vec![a], target: t, mix: 1.0, bend_positive: true }];
        let pose = p.pose(None, 0.0);
        let full = 50f32.atan2(30.0).to_degrees();
        assert!((pose.local(a).rotation - full).abs() < 1e-3);
        p.ik[0].mix = 0.5;
        let pose = p.pose(None, 0.0);
        assert!((pose.local(a).rotation - full / 2.0).abs() < 1e-3);
    }

    #[test]
    fn image_keys_swap_and_hide() {
        let mut p = Project::default();
        p.images.push(ImageAsset { id: 50, name: "open".into(), path: String::new() });
        p.images.push(ImageAsset { id: 51, name: "closed".into(), path: String::new() });
        p.bones[0].sprite = Some(Sprite::new(50));
        let sizes: HashMap<u32, [f32; 2]> = [(50, [10.0, 10.0]), (51, [10.0, 10.0])].into();
        let a = &mut p.animations[0];
        a.set_key(1, Channel::Image, 0, [50.0, 0.0], Interp::Linear);
        a.set_key(1, Channel::Image, 10, [51.0, 0.0], Interp::Smooth);
        a.set_key(1, Channel::Image, 13, [IMAGE_HIDDEN, 0.0], Interp::Linear);
        assert!(a.track(1).unwrap().image.iter().all(|k| k.interp == Interp::Stepped));
        let img_at = |f: f32| p.draw_list(&p.pose(Some(&p.animations[0]), f), &sizes).first().map(|d| d.image);
        assert_eq!(img_at(5.0), Some(50));
        assert_eq!(img_at(9.9), Some(50));
        assert_eq!(img_at(11.0), Some(51));
        assert_eq!(img_at(20.0), None);
        // в сетапе — картинка сетапа
        assert_eq!(p.draw_list(&p.pose(None, 0.0), &sizes).first().map(|d| d.image), Some(50));
    }

    #[test]
    fn blinks_are_generated_inside_animation() {
        let mut a = Animation::new("a");
        a.length = 60;
        a.add_blinks(1, 10, 11, 2, 3);
        let keys: Vec<(i32, f32)> = a.track(1).unwrap().image.iter().map(|k| (k.frame, k.value[0])).collect();
        assert_eq!(keys, vec![(0, 10.0), (18, 11.0), (21, 10.0), (48, 11.0), (51, 10.0)]);
        // короткая анимация: ключи не выходят за длину
        a.length = 4;
        a.add_blinks(1, 10, 11, 1, 10);
        assert!(a.track(1).unwrap().image.iter().all(|k| k.frame < 4));
    }

    /// Две кости вдоль X (0..50 и 50..100) и картинка 100×20 поверх обеих.
    fn mesh_project() -> (Project, u32, u32, HashMap<u32, [f32; 2]>) {
        let mut p = Project::default();
        let a = p.alloc_id();
        let mut sprite = Sprite::new(100);
        sprite.offset.x = 50.0;
        sprite.mesh = Some(MeshData { cols: 10, rows: 1, bones: vec![] });
        p.bones.push(Bone { id: a, name: "a".into(), parent: Some(1), setup: Transform::default(), length: 50.0, sprite: Some(sprite) });
        let b = p.alloc_id();
        p.bones.push(Bone { id: b, name: "b".into(), parent: Some(a), setup: Transform { x: 50.0, ..Default::default() }, length: 50.0, sprite: None });
        p.bone_mut(a).unwrap().sprite.as_mut().unwrap().mesh.as_mut().unwrap().bones = vec![a, b];
        p.images.push(ImageAsset { id: 100, name: "img".into(), path: String::new() });
        p.animations[0].set_key(b, Channel::Rotate, 0, [90.0, 0.0], Interp::Linear);
        (p, a, b, [(100, [100.0, 20.0])].into())
    }

    #[test]
    fn mesh_bends_with_bones() {
        let (p, _a, _b, sizes) = mesh_project();
        // В сетапе меш совпадает с прямоугольником картинки.
        let item = &p.draw_list(&p.pose(None, 0.0), &sizes)[0];
        assert!(close(item.verts[10], [100.0, -10.0]));
        assert!(close(item.verts[0], [0.0, -10.0]));
        // Кость b повёрнута на 90°: правый край уходит вниз, левый почти на месте.
        let item = &p.draw_list(&p.pose(Some(&p.animations[0]), 0.0), &sizes)[0];
        let r = item.verts[10];
        assert!((r[0] - 61.7).abs() < 2.0 && (r[1] - 47.4).abs() < 2.0, "{r:?}");
        let l = item.verts[0];
        assert!(dist(l, [0.0, -10.0]) < 4.0, "{l:?}");
        assert_eq!(item.tris.len(), 20);
        assert_eq!(item.outline.len(), 22);
        assert!(item.uv_at([5.0, 0.0]).is_some());
    }

    #[test]
    fn physics_sags_and_is_deterministic() {
        let (mut p, a, _b, _) = mesh_project();
        p.animations[0].tracks.clear();
        let mut c = PhysicsConstraint::new(500, a);
        c.gravity = 2000.0;
        p.physics.push(c);
        let anim = p.animations[0].clone();
        let tip = |pose: &Pose| pose.world(a).apply([50.0, 0.0]);
        let p1 = p.pose(Some(&anim), 20.0);
        assert!(tip(&p1)[1] > 5.0, "кость должна провиснуть: {:?}", tip(&p1));
        assert!((dist(tip(&p1), [0.0, 0.0]) - 50.0).abs() < 1e-2, "длина сохраняется");
        let p2 = p.pose(Some(&anim), 20.0);
        assert!(close(tip(&p1), tip(&p2)));
        for (frame, streamed) in p.frame_poses(&anim).enumerate().step_by(7) {
            assert_eq!(streamed.world(a), p.pose(Some(&anim), frame as f32).world(a));
        }
        // В сетапе физики нет.
        assert!(close(tip(&p.pose(None, 0.0)), [50.0, 0.0]));
        p.physics[0].mix = 0.0;
        assert!(close(tip(&p.pose(Some(&anim), 20.0)), [50.0, 0.0]));
    }

    #[test]
    fn deform_keys_move_vertices() {
        let (mut p, a, _b, sizes) = mesh_project();
        p.animations[0].tracks.clear();
        let n = 11 * 2; // сетка 10×1 → 11×2 вершин
        let mut off = vec![[0.0, 0.0]; n];
        off[0] = [0.0, 8.0];
        p.animations[0].set_deform_key(a, 0, vec![[0.0, 0.0]; n], Interp::Linear);
        p.animations[0].set_deform_key(a, 10, off, Interp::Linear);
        let v0 = |f: f32| p.draw_list(&p.pose(Some(&p.animations[0]), f), &sizes)[0].verts[0];
        assert!(close(v0(0.0), [0.0, -10.0]));
        assert!(close(v0(5.0), [0.0, -6.0]), "{:?}", v0(5.0));
        assert!(close(v0(10.0), [0.0, -2.0]));
        // Неподходящее число вершин (сетку поменяли) — деформация игнорируется.
        p.bone_mut(a).unwrap().sprite.as_mut().unwrap().mesh.as_mut().unwrap().cols = 5;
        let item = &p.draw_list(&p.pose(Some(&p.animations[0]), 10.0), &sizes)[0];
        assert!(close(item.verts[0], [0.0, -10.0]));
    }

    #[test]
    fn pose_uses_keys() {
        let mut p = Project::default();
        p.animations[0].set_key(1, Channel::Translate, 0, [0.0, 0.0], Interp::Linear);
        p.animations[0].set_key(1, Channel::Translate, 10, [10.0, 20.0], Interp::Linear);
        let pose = p.pose(Some(&p.animations[0]), 5.0);
        assert!(close(pose.world(1).apply([0.0, 0.0]), [5.0, 10.0]));
    }
}
