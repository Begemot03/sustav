//! Интерфейс редактора: вьюпорт, панели, таймлайн.

use crate::export::{self, Images};
use crate::model::*;
use crate::theme::{self, pal};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Event, FontId, Key as EKey, KeyboardShortcut, Mesh, Modifiers,
    PointerButton, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, TextureHandle, Vec2, pos2, vec2,
};
use image::RgbaImage;
use std::collections::{BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

type KeyRef = (u32, Channel, i32);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Setup,
    Animate,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Rotate,
    Move,
    Scale,
    Create,
    /// Кисть деформации меша (только в режиме анимации).
    Deform,
}

#[derive(Clone)]
struct LoadedImage {
    rgba: Arc<RgbaImage>,
    tex: TextureHandle,
}

type ImageCache = Arc<HashMap<u32, LoadedImage>>;

enum ProjectAction {
    New,
    Open(PathBuf),
    Close,
}

enum ViewDrag {
    Pan,
    Rotate { bone: u32, start: f32, last_angle: f32, accum: f32 },
    Move { bone: u32, start: [f32; 2], start_mouse: [f32; 2] },
    Scale { bone: u32, start: [f32; 2], start_dist: f32 },
    Create { parent: Option<u32>, from: [f32; 2] },
    /// Кисть: вершины сдвигаются вслед за мышью с весами `weights`.
    Deform { bone: u32, start: Vec<[f32; 2]>, weights: Vec<f32>, start_mouse: [f32; 2], inv: Affine },
}

enum TlDrag {
    Scrub,
    Keys { orig: Animation, sel: Vec<KeyRef>, start_x: f32, delta: i32 },
}

#[derive(Clone, Copy)]
struct Row {
    bone: u32,
    ch: Option<Channel>,
    depth: usize,
}

pub struct App {
    project: Project,
    saved: Project,
    path: Option<PathBuf>,
    images: ImageCache,

    mode: Mode,
    tool: Tool,
    selected: Option<u32>,
    anim: usize,
    frame: f32,
    playing: bool,
    looping: bool,
    onion: bool,
    onion_step: i32,
    show_bones: bool,
    new_interp: Interp,

    cam_offset: Vec2,
    zoom: f32,
    view_drag: Option<ViewDrag>,
    view_mouse: Option<Pos2>,

    tl_drag: Option<TlDrag>,
    key_sel: BTreeSet<KeyRef>,
    clipboard: Vec<(u32, Channel, Key)>,

    undo: Vec<(Project, ImageCache)>,
    redo: Vec<(Project, ImageCache)>,
    change_in_progress: bool,
    history_skip: bool,
    allow_close: bool,
    pending_action: Option<ProjectAction>,

    status: String,
    title: String,
    view_rect: Rect,
    fit_pending: bool,
    show_setup_timeline: bool,
    show_help: bool,
    logo: Option<TextureHandle>,
    /// Радиус кисти деформации, пикселей экрана.
    brush: f32,
    blink_image: Option<u32>,
    blink_count: i32,
    blink_len: i32,
    #[cfg(debug_assertions)]
    dbg_frames: u32,
}

const MAX_UNDO: usize = 200;

fn channel_color(ch: Option<Channel>) -> Color32 {
    match ch {
        None => pal::CH_BONE,
        Some(Channel::Rotate) => pal::CH_ROTATE,
        Some(Channel::Translate) => pal::CH_TRANSLATE,
        Some(Channel::Scale) => pal::CH_SCALE,
        Some(Channel::Image) => pal::CH_IMAGE,
        Some(Channel::Deform) => pal::CH_DEFORM,
    }
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 < 1e-6 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> App {
        crate::theme::apply(&cc.egui_ctx);
        let mut app = App::empty();
        // Файл проекта можно передать аргументом (например, «Открыть с помощью…» в Windows).
        if let Some(arg) = std::env::args_os().nth(1) {
            app.open_path(&cc.egui_ctx, PathBuf::from(arg));
        }
        app
    }

    fn empty() -> App {
        let project = Project::default();
        App {
            saved: project.clone(),
            project,
            path: None,
            images: Arc::default(),
            mode: Mode::Setup,
            tool: Tool::Rotate,
            selected: None,
            anim: 0,
            frame: 0.0,
            playing: false,
            looping: true,
            onion: false,
            onion_step: 3,
            show_bones: true,
            new_interp: Interp::Linear,
            cam_offset: Vec2::ZERO,
            zoom: 1.0,
            view_drag: None,
            view_mouse: None,
            tl_drag: None,
            key_sel: BTreeSet::new(),
            clipboard: vec![],
            undo: vec![],
            redo: vec![],
            change_in_progress: false,
            history_skip: false,
            allow_close: false,
            pending_action: None,
            status: "Новый проект".into(),
            title: String::new(),
            view_rect: Rect::NOTHING,
            fit_pending: true,
            show_setup_timeline: false,
            show_help: false,
            logo: None,
            brush: 30.0,
            blink_image: None,
            blink_count: 2,
            blink_len: 3,
            #[cfg(debug_assertions)]
            dbg_frames: 0,
        }
    }

    // ------------------------------------------------------------------
    // Общие помощники
    // ------------------------------------------------------------------

    fn is_dirty(&self) -> bool {
        self.project != self.saved
    }

    fn cur_anim(&self) -> Option<&Animation> {
        if self.mode == Mode::Animate { self.project.animations.get(self.anim) } else { None }
    }

    fn anim_mut(&mut self) -> Option<&mut Animation> {
        self.project.animations.get_mut(self.anim)
    }

    fn cur_frame(&self) -> i32 {
        self.frame.round() as i32
    }

    fn pose(&self) -> Pose {
        self.project.pose(self.cur_anim(), self.frame)
    }

    /// Изменение канала кости: в режиме сетапа меняет исходную позу,
    /// в режиме анимации — ставит/обновляет ключ на текущем кадре.
    fn edit_channel(&mut self, bone: u32, ch: Channel, v: [f32; 2]) {
        match self.mode {
            Mode::Setup => {
                if let Some(b) = self.project.bone_mut(bone) {
                    b.setup.set(ch, v);
                }
            }
            Mode::Animate => {
                let f = self.cur_frame();
                let interp = self.new_interp;
                if let Some(a) = self.anim_mut() {
                    a.set_key(bone, ch, f, v, interp);
                }
            }
        }
    }

    fn key_selected_bone(&mut self) {
        let Some(bone) = self.selected else { return };
        if self.mode != Mode::Animate {
            self.status = "Ключи ставятся в режиме «Анимация».".into();
            return;
        }
        let local = self.pose().local(bone);
        for ch in Channel::TRANSFORM {
            self.edit_channel(bone, ch, local.get(ch));
        }
    }

    fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.playing = false;
        self.view_drag = None;
        if mode == Mode::Animate {
            if self.project.animations.is_empty() {
                self.project.animations.push(Animation::new("анимация"));
            }
            if self.tool == Tool::Create {
                self.tool = Tool::Rotate;
            }
        } else if self.tool == Tool::Deform {
            self.tool = Tool::Rotate;
        }
    }

    fn set_frame(&mut self, f: f32) {
        let len = self.project.animations.get(self.anim).map_or(0, |a| a.length);
        self.frame = f.clamp(0.0, len as f32);
    }

    fn undo(&mut self) {
        if let Some((project, images)) = self.undo.pop() {
            self.redo.push((std::mem::replace(&mut self.project, project), std::mem::replace(&mut self.images, images)));
            self.history_skip = true;
            self.view_drag = None;
            self.tl_drag = None;
        }
    }

    fn redo(&mut self) {
        if let Some((project, images)) = self.redo.pop() {
            self.undo.push((std::mem::replace(&mut self.project, project), std::mem::replace(&mut self.images, images)));
            self.history_skip = true;
            self.view_drag = None;
            self.tl_drag = None;
        }
    }

    fn delete_selected_keys(&mut self) {
        let sel: Vec<KeyRef> = std::mem::take(&mut self.key_sel).into_iter().collect();
        if let Some(a) = self.anim_mut() {
            for (b, ch, f) in sel {
                a.remove_key(b, ch, f);
            }
        }
    }

    fn set_selected_interp(&mut self, interp: Interp) {
        let sel: Vec<KeyRef> = self.key_sel.iter().copied().collect();
        if let Some(a) = self.anim_mut() {
            for (b, ch, f) in sel {
                if let Some(k) = a.get_key(b, ch, f).cloned() {
                    a.insert_key(b, ch, Key { interp, ..k });
                }
            }
        }
    }

    fn copy_keys(&mut self, ctx: &egui::Context) {
        if self.mode != Mode::Animate {
            return;
        }
        let Some(a) = self.project.animations.get(self.anim) else { return };
        self.clipboard.clear();
        if self.key_sel.is_empty() {
            // Нет выделенных ключей — копируем текущую позу выбранной кости.
            let Some(bone) = self.selected else { return };
            let local = self.pose().local(bone);
            for ch in Channel::TRANSFORM {
                self.clipboard.push((bone, ch, Key::new(0, local.get(ch), self.new_interp)));
            }
            self.status = "Поза кости скопирована (Ctrl+V — вставить на текущий кадр).".into();
        } else {
            let min = self.key_sel.iter().map(|k| k.2).min().unwrap_or(0);
            for &(b, ch, f) in &self.key_sel {
                if let Some(k) = a.get_key(b, ch, f) {
                    self.clipboard.push((b, ch, Key { frame: f - min, ..k.clone() }));
                }
            }
            self.status = format!("Скопировано ключей: {}", self.clipboard.len());
        }
        // Чтобы Ctrl+V сгенерировал событие вставки, в системном буфере должен быть текст.
        ctx.copy_text("sustav: ключи".into());
    }

    fn paste_keys(&mut self) {
        if self.mode != Mode::Animate || self.clipboard.is_empty() {
            return;
        }
        let at = self.cur_frame();
        let clip = self.clipboard.clone();
        let mut sel = BTreeSet::new();
        if let Some(a) = self.anim_mut() {
            for (b, ch, k) in clip {
                let f = at + k.frame;
                a.insert_key(b, ch, Key { frame: f, ..k });
                sel.insert((b, ch, f));
            }
        }
        self.key_sel = sel;
    }

    fn add_child_bone(&mut self) {
        let parent = self.selected.filter(|id| self.project.bone(*id).is_some());
        let x = parent.and_then(|p| self.project.bone(p)).map_or(0.0, |b| b.length);
        let id = self.project.alloc_id();
        self.project.bones.push(Bone {
            id,
            name: format!("кость{}", id),
            parent,
            setup: Transform { x, ..Default::default() },
            length: 60.0,
            sprite: None,
        });
        self.selected = Some(id);
    }

    /// Начало работы кистью деформации по картинке кости `bone`.
    fn start_deform(
        &mut self,
        bone: u32,
        press: Pos2,
        wp: [f32; 2],
        pose: &Pose,
        to_screen: &impl Fn([f32; 2]) -> Pos2,
    ) -> Option<ViewDrag> {
        // Для деформации нужен меш; если его нет — включаем плотную сетку без привязки к другим костям.
        let sprite = self.project.bone_mut(bone)?.sprite.as_mut()?;
        if sprite.mesh.is_none() {
            sprite.mesh = Some(MeshData { cols: 16, rows: 16, bones: vec![] });
            self.status = "Для деформации у картинки включён меш 16×16 (настраивается в «Сетапе»).".into();
        }
        let offset = sprite.offset;
        self.selected = Some(bone);
        let pose = if pose.deform.contains_key(&bone) { pose.clone() } else { self.pose() };
        let item = self.draw_list(&pose).into_iter().find(|i| i.bone == bone)?;
        let n = item.verts.len();
        let start = pose.deform.get(&bone).filter(|d| d.len() == n).cloned().unwrap_or_else(|| vec![[0.0, 0.0]; n]);
        let r = self.brush.max(1.0);
        let weights = item
            .verts
            .iter()
            .map(|v| {
                let d = to_screen(*v).distance(press) / r;
                if d < 1.0 { (1.0 - d * d).powi(2) } else { 0.0 }
            })
            .collect();
        let inv = pose.world(bone).mul(&offset.matrix()).inverse();
        Some(ViewDrag::Deform { bone, start, weights, start_mouse: wp, inv })
    }

    /// Ставит ключ деформации на текущем кадре. Если это первый ключ и кадр не нулевой —
    /// добавляет на кадр 0 «нулевой» ключ, чтобы до этого момента картинка была исходной.
    fn set_deform(&mut self, bone: u32, verts: Vec<[f32; 2]>) {
        let frame = self.cur_frame();
        let interp = self.new_interp;
        let n = verts.len();
        if let Some(a) = self.anim_mut() {
            if frame > 0 && a.track(bone).is_none_or(|t| t.deform.is_empty()) {
                a.set_deform_key(bone, 0, vec![[0.0, 0.0]; n], interp);
            }
            a.set_deform_key(bone, frame, verts, interp);
        }
    }

    /// Режим анимации: ключ деформации меша на текущем кадре.
    fn deform_ui(&mut self, ui: &mut egui::Ui, id: u32, s: &Sprite, pose: &Pose, frame: i32) {
        if s.mesh.is_some() {
            ui.label(egui::RichText::new("Меш: картинка гнётся вслед за костями.").size(12.0).color(pal::TEXT_FAINT));
        }
        let has_key = self.project.animations.get(self.anim).is_some_and(|a| a.get_key(id, Channel::Deform, frame).is_some());
        ui.horizontal(|ui| {
            ui.label("Деформация:");
            let hint = if has_key { "Удалить ключ деформации" } else { "Поставить ключ с текущей формой" };
            if key_toggle(ui, has_key, channel_color(Some(Channel::Deform))).on_hover_text(hint).clicked() {
                if has_key {
                    if let Some(a) = self.anim_mut() {
                        a.remove_key(id, Channel::Deform, frame);
                    }
                } else if let Some(d) = pose.deform.get(&id).cloned() {
                    self.set_deform(id, d);
                } else if s.mesh.is_some() {
                    let n = self.draw_list(pose).iter().find(|i| i.bone == id).map_or(0, |i| i.verts.len());
                    self.set_deform(id, vec![[0.0, 0.0]; n]);
                }
            }
            if ui.button("Исходная форма").on_hover_text("Ключ без деформации на этом кадре").clicked() {
                let n = self.draw_list(pose).iter().find(|i| i.bone == id).map_or(0, |i| i.verts.len());
                if n > 0 {
                    self.set_deform(id, vec![[0.0, 0.0]; n]);
                }
            }
        });
        ui.label(
            egui::RichText::new("Инструмент «Кисть» (D) меняет форму картинки. Между ключами форма меняется плавно.")
                .size(12.0).color(pal::TEXT_FAINT),
        );
    }

    /// Режим анимации: какая картинка показана на текущем кадре + быстрое моргание.
    fn image_keys_section(&mut self, ui: &mut egui::Ui, id: u32, bone: &Bone, pose: &Pose, frame: i32, has_key: bool) {
        let Some(sprite) = &bone.sprite else {
            ui.label(
                egui::RichText::new("Чтобы менять картинку по ключам (моргание, эмоции), сначала назначьте кости картинку в «Сетапе».")
                    .size(12.0).color(pal::TEXT_FAINT),
            );
            return;
        };
        let base = sprite.image;
        let current = pose.image.get(&id).copied().unwrap_or(Some(base));
        let name = |p: &Project, i: Option<u32>| i.and_then(|i| p.image(i)).map_or("(скрыта)".to_string(), |i| i.name.clone());
        let mut chosen = current;
        ui.horizontal(|ui| {
            ui.label(format!("На кадре {frame}:"));
            egui::ComboBox::from_id_salt("frame_img").selected_text(name(&self.project, current)).show_ui(ui, |ui| {
                for i in &self.project.images {
                    ui.selectable_value(&mut chosen, Some(i.id), &i.name);
                }
                ui.selectable_value(&mut chosen, None, "(скрыть)");
            });
            let hint = if has_key { "Удалить ключ картинки" } else { "Поставить ключ картинки" };
            if key_toggle(ui, has_key, channel_color(Some(Channel::Image))).on_hover_text(hint).clicked()
                && let Some(a) = self.anim_mut()
                && a.remove_key(id, Channel::Image, frame).is_none()
            {
                a.set_key(id, Channel::Image, frame, [image_to_value(current), 0.0], Interp::Stepped);
            }
        });
        if chosen != current {
            let v = image_to_value(chosen);
            if let Some(a) = self.anim_mut() {
                a.set_key(id, Channel::Image, frame, [v, 0.0], Interp::Stepped);
            }
        }
        ui.label(
            egui::RichText::new("Выбор картинки ставит ключ: так делаются улыбка, моргание, смена кисти и т. п.")
                .size(12.0).color(pal::TEXT_FAINT),
        );

        egui::CollapsingHeader::new("Быстро: моргание").id_salt("blink").show(ui, |ui| {
            // Догадка: картинка с «закрыт»/«blink»/«closed» в имени.
            if self.blink_image.is_none_or(|i| self.project.image(i).is_none()) {
                self.blink_image = self
                    .project
                    .images
                    .iter()
                    .find(|i| {
                        let n = i.name.to_lowercase();
                        i.id != base && ["blink", "close", "закры", "морг"].iter().any(|k| n.contains(k))
                    })
                    .map(|i| i.id);
            }
            ui.horizontal(|ui| {
                ui.label("Открытые:");
                ui.label(egui::RichText::new(name(&self.project, Some(base))).strong());
            });
            ui.horizontal(|ui| {
                ui.label("Закрытые:");
                let mut sel = self.blink_image;
                egui::ComboBox::from_id_salt("blink_img")
                    .selected_text(sel.map_or("выберите…".to_string(), |i| name(&self.project, Some(i))))
                    .show_ui(ui, |ui| {
                        for i in &self.project.images {
                            ui.selectable_value(&mut sel, Some(i.id), &i.name);
                        }
                    });
                self.blink_image = sel;
            });
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.blink_count).range(1..=20).suffix(" раз"));
                ui.label("за анимацию, по");
                ui.add(egui::DragValue::new(&mut self.blink_len).range(1..=30).suffix(" к"));
            });
            let can = self.blink_image.is_some();
            if ui
                .add_enabled(can, egui::Button::new("Добавить моргание"))
                .on_hover_text("Заменит ключи картинки этой кости в текущей анимации")
                .clicked()
                && let Some(closed) = self.blink_image
            {
                let (count, len) = (self.blink_count, self.blink_len);
                if let Some(a) = self.anim_mut() {
                    a.add_blinks(id, base, closed, count, len);
                }
                self.status = format!("Добавлено морганий: {count}");
            }
            if !can {
                ui.label(egui::RichText::new("Импортируйте PNG с закрытыми глазами (той же формы, что и открытые).").size(12.0).color(pal::TEXT_FAINT));
            }
        });
    }

    /// Настройки меша картинки (только в сетапе).
    fn mesh_ui(&self, ui: &mut egui::Ui, id: u32, s: &mut Sprite) {
        let mut on = s.mesh.is_some();
        if ui
            .checkbox(&mut on, "Меш: гнётся по костям")
            .on_hover_text("Картинка делится на сетку, вершины привязываются к костям автоматически (по расстоянию)")
            .changed()
        {
            s.mesh = on.then(|| {
                // По умолчанию: эта кость и все дочерние; если дочерних нет — ещё и родитель.
                let mut bones = self.project.subtree(id);
                if bones.len() == 1
                    && let Some(p) = self.project.bone(id).and_then(|b| b.parent)
                {
                    bones.insert(0, p);
                }
                MeshData { cols: 6, rows: 10, bones }
            });
        }
        let Some(m) = &mut s.mesh else { return };
        ui.horizontal(|ui| {
            ui.label("Сетка");
            ui.add(egui::DragValue::new(&mut m.cols).range(1..=40));
            ui.label("×");
            ui.add(egui::DragValue::new(&mut m.rows).range(1..=40));
        });
        egui::CollapsingHeader::new(format!("Кости меша ({})", m.bones.len())).id_salt("mesh_bones").show(ui, |ui| {
            for (bid, depth) in self.project.hierarchy() {
                let name = self.project.bone(bid).map(|b| b.name.clone()).unwrap_or_default();
                let mut inside = m.bones.contains(&bid);
                ui.horizontal(|ui| {
                    ui.add_space(theme::hierarchy_indent(depth, 10.0, ui.available_width()));
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    if ui.checkbox(&mut inside, &name).on_hover_text(&name).changed() {
                        if inside {
                            m.bones.push(bid);
                        } else {
                            m.bones.retain(|b| *b != bid);
                        }
                    }
                });
            }
        });
        ui.label(
            egui::RichText::new("Совет: проведите цепочку костей вдоль картинки (например, по плащу сверху вниз) — меш будет гнуться плавно.")
                .size(12.0).color(pal::TEXT_FAINT),
        );
    }

    fn physics_section(&mut self, ui: &mut egui::Ui, id: u32, setup: bool) {
        let constraint = self.project.physics.iter().position(|c| self.project.is_ancestor(c.bone, id));
        if !setup && constraint.is_none() {
            return;
        }
        ui.add_space(6.0);
        ui.separator();
        theme::section(ui, "Физика");
        let Some(ci) = constraint else {
            if ui
                .button("Физика на цепочку")
                .on_hover_text("Действует на эту кость и все дочерние")
                .clicked()
            {
                let pid = self.project.alloc_id();
                self.project.physics.push(PhysicsConstraint::new(pid, id));
                self.status = "Физика добавлена. Включите «Анимация» и нажмите Пробел, чтобы увидеть её.".into();
            }
            ui.label(
                egui::RichText::new("Выберите верхнюю кость цепочки (плащ, прядь, хвост). Кости будут отставать, качаться и провисать.")
                    .size(12.0).color(pal::TEXT_FAINT),
            );
            return;
        };
        let root = self.project.physics[ci].bone;
        ui.horizontal(|ui| {
            let name = self.project.bone(root).map(|b| b.name.clone()).unwrap_or_default();
            ui.label(format!("Цепочка от: {name}"));
            if root != id && ui.small_button("выбрать").clicked() {
                self.selected = Some(root);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Пресеты:");
            let presets: [(&str, [f32; 5]); 4] = [
                ("Плащ на ветру", [0.08, 0.08, 500.0, -400.0, 0.8]),
                ("Ткань", [0.12, 0.12, 400.0, 0.0, 0.0]),
                ("Волосы", [0.2, 0.15, 250.0, 0.0, 0.3]),
                ("Желе", [0.1, 0.03, 0.0, 0.0, 0.0]),
            ];
            for (name, v) in presets {
                if ui.small_button(name).clicked() {
                    let c = &mut self.project.physics[ci];
                    (c.stiffness, c.damping, c.gravity, c.wind, c.gust) = (v[0], v[1], v[2], v[3], v[4]);
                }
            }
        });
        let c = &mut self.project.physics[ci];
        ui.add(egui::Slider::new(&mut c.stiffness, 0.01..=1.0).text("Упругость"));
        ui.add(egui::Slider::new(&mut c.damping, 0.0..=1.0).text("Затухание"));
        ui.add(egui::Slider::new(&mut c.gravity, -2000.0..=2000.0).text("Гравитация"));
        ui.add(egui::Slider::new(&mut c.wind, -2000.0..=2000.0).text("Ветер (минус — влево)"));
        ui.add(egui::Slider::new(&mut c.gust, 0.0..=1.0).text("Порывы"));
        ui.add(egui::Slider::new(&mut c.mix, 0.0..=1.0).text("Влияние"));
        ui.label(egui::RichText::new("Видна в режиме «Анимация» (проигрывание, перемотка, экспорт).").size(12.0).color(pal::TEXT_FAINT));
        if ui.button("Удалить физику").clicked() {
            self.project.physics.remove(ci);
        }
    }

    /// Создаёт IK для кости `end`: цепочка из 1 кости или из 2 (родитель + `end`),
    /// и кость-цель у конца `end`.
    fn create_ik(&mut self, end: u32, two: bool) {
        let Some(bone) = self.project.bone(end).cloned() else { return };
        let chain = match (two, bone.parent) {
            (true, Some(p)) => vec![p, end],
            (true, None) => return,
            (false, _) => vec![end],
        };
        let pose = self.project.pose(None, 0.0);
        let tip = pose.world(end).apply([bone.length, 0.0]);
        // Цель кладём под самую верхнюю кость над цепочкой (обычно root),
        // чтобы она не зависела от костей цепочки.
        let mut top = None;
        let mut cur = self.project.bone(chain[0]).and_then(|b| b.parent);
        while let Some(c) = cur {
            top = Some(c);
            cur = self.project.bone(c).and_then(|b| b.parent);
        }
        let lp = top.map_or(Affine::IDENTITY, |t| pose.world(t)).inverse().apply(tip);
        // Направление сгиба — как в текущей позе.
        let bend_positive = if chain.len() == 2 {
            let pa = pose.world(chain[0]).apply([0.0, 0.0]);
            let pb = pose.world(end).apply([0.0, 0.0]);
            let (u, v) = ([tip[0] - pa[0], tip[1] - pa[1]], [pb[0] - pa[0], pb[1] - pa[1]]);
            u[0] * v[1] - u[1] * v[0] >= 0.0
        } else {
            true
        };
        let target = self.project.alloc_id();
        self.project.bones.push(Bone {
            id: target,
            name: format!("цель_{}", bone.name),
            parent: top,
            setup: Transform { x: lp[0], y: lp[1], ..Default::default() },
            length: 0.0,
            sprite: None,
        });
        let id = self.project.alloc_id();
        self.project.ik.push(IkConstraint {
            id,
            name: format!("IK {}", bone.name),
            bones: chain,
            target,
            mix: 1.0,
            bend_positive,
        });
        self.selected = Some(target);
        self.tool = Tool::Move;
        self.status = "IK создан. Двигайте цель (или любую кость цепочки) — конечность последует.".into();
    }

    fn ik_section(&mut self, ui: &mut egui::Ui, id: u32, setup: bool) {
        let constraint = self.project.ik.iter().position(|c| c.target == id || c.bones.contains(&id));
        if !setup && constraint.is_none() {
            return;
        }
        ui.add_space(6.0);
        ui.separator();
        theme::section(ui, "IK — инверсная кинематика");
        let name = |p: &Project, b: u32| p.bone(b).map_or("?".to_string(), |b| b.name.clone());
        let Some(ci) = constraint else {
            let has_parent = self.project.bone(id).is_some_and(|b| b.parent.is_some());
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(has_parent, egui::Button::new("IK на 2 кости"))
                    .on_hover_text("Родитель + эта кость (рука, нога)")
                    .clicked()
                {
                    self.create_ik(id, true);
                }
                if ui.button("IK на 1 кость").on_hover_text("Кость поворачивается к цели").clicked() {
                    self.create_ik(id, false);
                }
            });
            ui.label(
                egui::RichText::new("Выберите конечную кость (кисть, голень) — у её конца появится цель IK.")
                    .size(12.0).color(pal::TEXT_FAINT),
            );
            return;
        };
        let c = self.project.ik[ci].clone();
        let chain: Vec<String> = c.bones.iter().map(|b| name(&self.project, *b)).collect();
        ui.label(format!("Цепочка: {}", chain.join(" ➡ ")));
        ui.horizontal(|ui| {
            ui.label(format!("Цель: {}", name(&self.project, c.target)));
            if c.target != id && ui.small_button("выбрать").clicked() {
                self.selected = Some(c.target);
            }
        });
        let mut mix = c.mix;
        ui.add(egui::Slider::new(&mut mix, 0.0..=1.0).text("Влияние"));
        let mut bend = c.bend_positive;
        if c.bones.len() == 2 && ui.button("Перевернуть изгиб").clicked() {
            bend = !bend;
        }
        if c.bones.contains(&id) && c.mix > 0.0 {
            ui.label(egui::RichText::new("Поворот этой кости задаёт IK — двигайте цель.").size(12.0).color(pal::TEXT_FAINT));
        }
        let c = &mut self.project.ik[ci];
        c.mix = mix;
        c.bend_positive = bend;
        if setup && ui.button("Удалить IK").on_hover_text("Кость-цель останется, её можно удалить отдельно").clicked() {
            self.project.ik.remove(ci);
        }
    }

    fn delete_selected_bone(&mut self) {
        if let Some(id) = self.selected.take() {
            self.project.remove_bone(id);
            self.key_sel.clear();
        }
    }

    // ------------------------------------------------------------------
    // Файлы
    // ------------------------------------------------------------------

    fn load_image_file(&mut self, ctx: &egui::Context, id: u32, path: &Path) -> Result<(), String> {
        let rgba = image::open(path).map_err(|e| format!("{}: {e}", path.display()))?.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        let tex = ctx.load_texture(format!("img{id}"), color, egui::TextureOptions::LINEAR);
        Arc::make_mut(&mut self.images).insert(id, LoadedImage { rgba: Arc::new(rgba), tex });
        Ok(())
    }

    fn import_images(&mut self, ctx: &egui::Context) {
        if !self.dialogs_ok() {
            return;
        }
        let Some(files) = rfd::FileDialog::new().add_filter("PNG", &["png"]).set_title("Импорт картинок").pick_files()
        else {
            return;
        };
        let mut count = 0;
        for file in files {
            let path = std::path::absolute(&file).unwrap_or(file);
            let id = self.project.alloc_id();
            match self.load_image_file(ctx, id, &path) {
                Ok(()) => {
                    let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    self.project.images.push(ImageAsset { id, name, path: path.to_string_lossy().to_string() });
                    count += 1;
                    // Удобство: если у выбранной кости нет картинки — сразу назначаем.
                    if let Some(bone) = self.selected.and_then(|s| self.project.bone_mut(s))
                        && bone.sprite.is_none() {
                            bone.sprite = Some(Sprite::new(id));
                        }
                }
                Err(e) => self.status = format!("Ошибка загрузки: {e}"),
            }
        }
        if count > 0 {
            self.status = format!("Импортировано картинок: {count}");
        }
    }

    /// Есть ли системные диалоги выбора файлов. Если нет — пишет подсказку в строку состояния.
    fn dialogs_ok(&mut self) -> bool {
        let ok = dialogs_available();
        if !ok {
            self.status = "Нет системного диалога выбора файлов. В WSL/Linux установите zenity: sudo apt install zenity".into();
        }
        ok
    }

    fn request_action(&mut self, ctx: &egui::Context, action: ProjectAction) {
        if self.is_dirty() {
            self.pending_action.get_or_insert(action);
        } else {
            self.finish_action(ctx, action);
        }
    }

    fn finish_action(&mut self, ctx: &egui::Context, action: ProjectAction) {
        match action {
            ProjectAction::New => self.new_project(),
            ProjectAction::Open(path) => self.open_path(ctx, path),
            ProjectAction::Close => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn discard_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending_action.take() else { return };
        let mut proceed = false;
        let mut cancel = false;
        let modal = egui::Modal::new("discard_changes".into()).show(ctx, |ui| {
            ui.heading("Сохранить изменения в проекте?");
            ui.horizontal(|ui| {
                if ui.add_enabled(self.path.is_some() || dialogs_available(), egui::Button::new("Сохранить")).clicked() {
                    proceed = self.save(false);
                }
                proceed |= ui.button("Отбросить изменения").clicked();
                cancel = ui.button("Отмена").clicked();
            });
            if self.path.is_none() && !dialogs_available() {
                ui.label("Для первого сохранения нужен системный диалог выбора файла.");
            } else if self.status.starts_with("Ошибка сохранения") {
                ui.label(&self.status);
            }
        });
        if proceed {
            self.finish_action(ctx, action);
        } else if !cancel && !modal.should_close() {
            self.pending_action = Some(action);
        }
    }

    fn reset_view_state(&mut self) {
        self.selected = None;
        self.anim = 0;
        self.frame = 0.0;
        self.playing = false;
        self.key_sel.clear();
        self.view_drag = None;
        self.tl_drag = None;
        self.undo.clear();
        self.redo.clear();
        self.history_skip = true;
        self.fit_pending = true;
    }

    fn new_project(&mut self) {
        self.project = Project::default();
        self.saved = self.project.clone();
        self.images = Arc::default();
        self.path = None;
        self.reset_view_state();
        self.status = "Новый проект.".into();
    }

    fn open(&mut self, ctx: &egui::Context) {
        if !self.dialogs_ok() {
            return;
        }
        let Some(path) = rfd::FileDialog::new().add_filter("Проект аниматора", &["json"]).pick_file() else {
            return;
        };
        self.request_action(ctx, ProjectAction::Open(path));
    }

    fn open_path(&mut self, ctx: &egui::Context, path: PathBuf) {
        let path = std::path::absolute(&path).unwrap_or(path);
        let res = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|s| serde_json::from_str::<Project>(&s).map_err(|e| e.to_string()));
        match res {
            Ok(mut p) => {
                let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
                for img in &mut p.images {
                    let ip = Path::new(&img.path);
                    if ip.is_relative() {
                        img.path = dir.join(ip).to_string_lossy().to_string();
                    }
                }
                self.images = Arc::default();
                let mut errors = vec![];
                for img in p.images.clone() {
                    if let Err(e) = self.load_image_file(ctx, img.id, Path::new(&img.path)) {
                        errors.push(e);
                    }
                }
                self.saved = p.clone();
                self.project = p;
                self.path = Some(path.clone());
                self.reset_view_state();
                self.status = if errors.is_empty() {
                    format!("Открыт: {}", path.display())
                } else {
                    format!("Открыт, но не найдены картинки: {}", errors.join("; "))
                };
            }
            Err(e) => self.status = format!("Не удалось открыть: {e}"),
        }
    }

    /// Возвращает true, если сохранение прошло успешно.
    fn save(&mut self, save_as: bool) -> bool {
        let path = match (&self.path, save_as) {
            (Some(p), false) => p.clone(),
            _ => {
                if !self.dialogs_ok() {
                    return false;
                }
                let Some(p) = rfd::FileDialog::new()
                    .add_filter("Проект аниматора", &["json"])
                    .set_file_name("проект.json")
                    .save_file()
                else {
                    return false;
                };
                p
            }
        };
        let mut p = self.project.clone();
        if let Some(dir) = path.parent() {
            for img in &mut p.images {
                if let Ok(rel) = Path::new(&img.path).strip_prefix(dir) {
                    img.path = rel.to_string_lossy().replace('\\', "/");
                }
            }
        }
        let res = (|| -> std::io::Result<()> {
            let target = if path.is_symlink() { path.canonicalize()? } else { path.clone() };
            let mut tmp = tempfile::NamedTempFile::new_in(target.parent().unwrap_or(Path::new(".")))?;
            match target.metadata() {
                Ok(meta) if meta.permissions().readonly() => return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied, "Файл проекта доступен только для чтения",
                )),
                Ok(meta) => tmp.as_file().set_permissions(meta.permissions())?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            let mut writer = std::io::BufWriter::new(tmp.as_file_mut());
            serde_json::to_writer_pretty(&mut writer, &p)?;
            writer.flush()?;
            drop(writer);
            tmp.as_file().sync_all()?;
            tmp.persist(target)?;
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.saved = self.project.clone();
                self.status = format!("Сохранено: {}", path.display());
                self.path = Some(path);
                true
            }
            Err(e) => {
                self.status = format!("Ошибка сохранения: {e}");
                false
            }
        }
    }

    /// Экспорт скелета для игровых движков: JSON + атлас + JS-проигрыватель.
    fn export_runtime(&mut self) {
        if !self.dialogs_ok() {
            return;
        }
        let name: String = self
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or("skeleton".to_string(), |s| s.to_string_lossy().to_string())
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let mut dialog = rfd::FileDialog::new().set_title("Папка для экспорта (JSON + атлас)");
        if let Some(parent) = self.path.as_deref().and_then(Path::parent) {
            let dir = parent.join("export");
            dialog = dialog.set_directory(if dir.is_dir() { &dir } else { parent });
        }
        let Some(dir) = dialog.pick_folder() else { return };
        let images: Images = self.images.iter().map(|(k, v)| (*k, v.rgba.clone())).collect();
        self.status = match crate::runtime_export::export(&self.project, &images, &dir, &name, self.path.as_deref()) {
            Ok(bytes) => format!(
                "Экспортировано: {name}.json ({:.1} КБ) + {name}.png + sustav*.js → {}",
                bytes as f64 / 1024.0,
                dir.display()
            ),
            Err(e) => format!("Ошибка экспорта: {e}"),
        };
    }

    fn export_png(&mut self) {
        let Some(anim) = self.project.animations.get(self.anim).cloned() else { return };
        if !self.dialogs_ok() {
            return;
        }
        let Some(dir) = rfd::FileDialog::new().set_title("Папка для экспорта кадров").pick_folder() else {
            return;
        };
        let images: Images = self.images.iter().map(|(k, v)| (*k, v.rgba.clone())).collect();
        self.status = match export::export_animation(&self.project, &images, &anim, &dir, self.path.as_deref(), || {
            rfd::MessageDialog::new().set_title("Слишком большой спрайт-лист")
                .set_description("Буферы кадра и спрайт-листа превышают 256 МиБ. Экспортировать только отдельные кадры?")
                .set_buttons(rfd::MessageButtons::YesNo).show() == rfd::MessageDialogResult::Yes
        }) {
            Ok((n, sheet)) => format!("Экспортировано кадров: {n} в {}. {}", dir.display(),
                if sheet { "Спрайт-лист сохранён." } else { "Спрайт-лист пропущен." }),
            Err(e) => format!("Ошибка экспорта: {e}"),
        };
    }

    // ------------------------------------------------------------------
    // Горячие клавиши и воспроизведение
    // ------------------------------------------------------------------

    fn hotkeys(&mut self, ctx: &egui::Context) {
        let sc = |m: Modifiers, k: EKey| KeyboardShortcut::new(m, k);
        let shift_cmd = Modifiers::COMMAND | Modifiers::SHIFT;
        if ctx.input_mut(|i| i.consume_shortcut(&sc(shift_cmd, EKey::Z))) {
            self.redo();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&sc(Modifiers::COMMAND, EKey::Z))) {
            self.undo();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&sc(Modifiers::COMMAND, EKey::Y))) {
            self.redo();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&sc(shift_cmd, EKey::S))) {
            self.save(true);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&sc(Modifiers::COMMAND, EKey::S))) {
            self.save(false);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&sc(Modifiers::COMMAND, EKey::O))) {
            self.open(ctx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&sc(Modifiers::COMMAND, EKey::N))) {
            self.request_action(ctx, ProjectAction::New);
        }

        if ctx.wants_keyboard_input() {
            return;
        }
        let (copy, paste) = ctx.input(|i| {
            (
                i.events.iter().any(|e| matches!(e, Event::Copy)),
                i.events.iter().any(|e| matches!(e, Event::Paste(_))),
            )
        });
        if copy {
            self.copy_keys(ctx);
        }
        if paste {
            self.paste_keys();
        }

        // Клавиши «съедаются», чтобы кнопка в фокусе не сработала повторно (Пробел/Tab/стрелки).
        let pressed = |k: EKey| ctx.input_mut(|i| !i.modifiers.command && i.consume_key(Modifiers::NONE, k));
        if pressed(EKey::R) {
            self.tool = Tool::Rotate;
        }
        if pressed(EKey::T) {
            self.tool = Tool::Move;
        }
        if pressed(EKey::S) {
            self.tool = Tool::Scale;
        }
        if pressed(EKey::B) {
            if self.mode == Mode::Animate {
                self.set_mode(Mode::Setup);
            }
            self.tool = Tool::Create;
        }
        if pressed(EKey::D) {
            if self.mode == Mode::Setup {
                self.set_mode(Mode::Animate);
            }
            self.tool = Tool::Deform;
        }
        if self.tool == Tool::Deform && pressed(EKey::OpenBracket) {
            self.brush = (self.brush / 1.25).max(4.0);
        }
        if self.tool == Tool::Deform && pressed(EKey::CloseBracket) {
            self.brush = (self.brush * 1.25).min(400.0);
        }
        if pressed(EKey::Tab) {
            self.set_mode(if self.mode == Mode::Setup { Mode::Animate } else { Mode::Setup });
        }
        if pressed(EKey::F) {
            self.fit_pending = true;
        }
        if pressed(EKey::K) {
            self.key_selected_bone();
        }
        if pressed(EKey::Space) && self.mode == Mode::Animate {
            self.toggle_play();
        }
        if pressed(EKey::ArrowLeft) {
            self.playing = false;
            self.set_frame((self.frame.round() - 1.0).max(0.0));
        }
        if pressed(EKey::ArrowRight) {
            self.playing = false;
            self.set_frame(self.frame.round() + 1.0);
        }
        if pressed(EKey::Home) {
            self.set_frame(0.0);
        }
        if pressed(EKey::End) {
            self.set_frame(f32::MAX);
        }
        if pressed(EKey::Delete) || pressed(EKey::Backspace) {
            if !self.key_sel.is_empty() {
                self.delete_selected_keys();
            } else if self.mode == Mode::Setup {
                self.delete_selected_bone();
            }
        }
        if pressed(EKey::Escape) {
            self.key_sel.clear();
            self.view_drag = None;
        }
    }

    fn toggle_play(&mut self) {
        if self.playing {
            self.playing = false;
            self.frame = self.frame.floor();
        } else {
            let len = self.project.animations.get(self.anim).map_or(0, |a| a.length) as f32;
            if self.frame >= len {
                self.frame = 0.0;
            }
            self.playing = true;
        }
    }

    fn advance_playback(&mut self, ctx: &egui::Context) {
        if !self.playing || self.mode != Mode::Animate {
            self.playing = false;
            return;
        }
        let Some(a) = self.project.animations.get(self.anim) else { return };
        let (fps, len) = (a.fps.max(1) as f32, a.length.max(1) as f32);
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        self.frame += dt * fps;
        if self.frame >= len {
            if self.looping {
                self.frame %= len;
            } else {
                self.frame = len;
                self.playing = false;
            }
        }
        ctx.request_repaint();
    }

    fn fix_state(&mut self) {
        if self.project.animations.is_empty() {
            self.project.animations.push(Animation::new("анимация"));
        }
        self.anim = self.anim.min(self.project.animations.len() - 1);
        if let Some(s) = self.selected
            && self.project.bone(s).is_none() {
                self.selected = None;
            }
        if !self.playing {
            let len = self.project.animations[self.anim].length as f32;
            self.frame = self.frame.clamp(0.0, len);
        }
    }

    // ------------------------------------------------------------------
    // Верхняя панель
    // ------------------------------------------------------------------

    fn top_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::menu::bar(ui, |ui| {
            // Логотип: иконка приложения + название.
            let logo = self.logo.get_or_insert_with(|| {
                let img = image::load_from_memory(include_bytes!("../assets/icon.png")).unwrap().to_rgba8();
                let img = image::imageops::resize(&img, 64, 64, image::imageops::FilterType::Lanczos3);
                let color = egui::ColorImage::from_rgba_unmultiplied([64, 64], img.as_raw());
                ctx.load_texture("logo", color, egui::TextureOptions::LINEAR)
            });
            ui.add(egui::Image::new(egui::load::SizedTexture::new(logo.id(), vec2(20.0, 20.0))));
            ui.label(egui::RichText::new("Sustav").font(theme::semibold(15.0)).color(pal::TEXT));
            theme::vsep(ui);
            ui.menu_button("Файл", |ui| {
                ui.set_min_width(260.0);
                let item = |ui: &mut egui::Ui, text: &str, keys: &str| {
                    ui.add(egui::Button::new(text).shortcut_text(keys).fill(Color32::TRANSPARENT)).clicked()
                };
                if item(ui, "Новый проект", "Ctrl+N") {
                    ui.close_menu();
                    self.request_action(ctx, ProjectAction::New);
                }
                if item(ui, "Открыть…", "Ctrl+O") {
                    ui.close_menu();
                    self.open(ctx);
                }
                if item(ui, "Сохранить", "Ctrl+S") {
                    ui.close_menu();
                    self.save(false);
                }
                if item(ui, "Сохранить как…", "Ctrl+Shift+S") {
                    ui.close_menu();
                    self.save(true);
                }
                ui.separator();
                if item(ui, "Импорт PNG…", "") {
                    ui.close_menu();
                    self.import_images(ctx);
                }
                if item(ui, "Экспорт для игры (JSON + атлас)…", "") {
                    ui.close_menu();
                    self.export_runtime();
                }
                if item(ui, "Экспорт анимации в PNG-кадры…", "") {
                    ui.close_menu();
                    self.export_png();
                }
                ui.separator();
                if item(ui, "Выход", "") {
                    ui.close_menu();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Правка", |ui| {
                ui.set_min_width(220.0);
                let undo = egui::Button::new("Отменить").shortcut_text("Ctrl+Z").fill(Color32::TRANSPARENT);
                if ui.add_enabled(!self.undo.is_empty(), undo).clicked() {
                    ui.close_menu();
                    self.undo();
                }
                let redo = egui::Button::new("Повторить").shortcut_text("Ctrl+Y").fill(Color32::TRANSPARENT);
                if ui.add_enabled(!self.redo.is_empty(), redo).clicked() {
                    ui.close_menu();
                    self.redo();
                }
            });
            ui.menu_button("Вид", |ui| {
                ui.checkbox(&mut self.show_bones, "Показать кости");
                ui.checkbox(&mut self.show_setup_timeline, "Таймлайн в сетапе");
                if ui.button("Вписать скелет в окно").on_hover_text("F").clicked() {
                    self.fit_pending = true;
                    ui.close_menu();
                }
            });
            theme::vsep(ui);

            // Режим — сегментный переключатель.
            let setup = self.mode == Mode::Setup;
            ui.spacing_mut().button_padding.x = 8.0;
            ui.spacing_mut().item_spacing.x = 4.0;
            if theme::seg(ui, "Сетап", setup).on_hover_text("Скелет, картинки, IK, физика (Tab)").clicked() {
                self.set_mode(Mode::Setup);
            }
            if theme::seg(ui, "Анимация", !setup)
                .on_hover_text("Любое изменение ставит ключ на текущем кадре (Tab)")
                .clicked()
            {
                self.set_mode(Mode::Animate);
            }
            ui.spacing_mut().item_spacing.x = 8.0;
            theme::vsep(ui);

            // Инструменты.
            ui.spacing_mut().item_spacing.x = 2.0;
            let tools = [
                (Tool::Rotate, "Поворот", "R — тянуть кость, Shift — шаг 15°", true),
                (Tool::Move, "Сдвиг", "T — перемещение кости", true),
                (Tool::Scale, "Масштаб", "S — масштаб, Shift — только по длине", true),
                (Tool::Create, "Кость", "B — нажать и протянуть. Новая кость станет дочерней выбранной", setup),
                (Tool::Deform, "Кисть", "D — кисть: тяните картинку, вершины меша сдвигаются. Только в анимации", !setup),
            ];
            for (t, label, hint, enabled) in tools {
                if enabled && theme::seg(ui, label, self.tool == t).on_hover_text(hint).clicked() {
                    self.tool = t;
                }
            }
            ui.spacing_mut().item_spacing.x = 8.0;
            if self.tool == Tool::Deform && !setup {
                ui.add(egui::DragValue::new(&mut self.brush).range(4.0..=400.0).prefix("кисть ").suffix(" px"))
                    .on_hover_text("Радиус кисти; клавиши [ и ]");
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Справка").clicked() {
                    self.show_help = !self.show_help;
                }
            });
        });
    }

    // ------------------------------------------------------------------
    // Левая панель: кости и картинки
    // ------------------------------------------------------------------

    fn left_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let setup = self.mode == Mode::Setup;
        ui.horizontal(|ui| {
            theme::section(ui, "Кости");
            if !setup {
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(self.selected.is_some(), egui::Button::new("Удалить").small())
                    .on_hover_text("Удалить кость и все дочерние (Del)")
                    .clicked()
                {
                    self.delete_selected_bone();
                }
                if ui.small_button("+ Кость").on_hover_text("Добавить дочернюю кость к выбранной").clicked() {
                    self.add_child_bone();
                }
            });
        });
        egui::ScrollArea::vertical().id_salt("bones").max_height(ui.available_height() * 0.58).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (id, depth) in self.project.hierarchy() {
                let Some(bone) = self.project.bone(id) else { continue };
                let mut tags: Vec<(&str, Color32)> = vec![];
                if bone.sprite.as_ref().is_some_and(|s| s.mesh.is_some()) {
                    tags.push(("МЕШ", pal::CH_DEFORM));
                }
                if self.project.physics.iter().any(|c| c.bone == id) {
                    tags.push(("ФИЗ", pal::PHYS));
                }
                if self.project.ik.iter().any(|c| c.target == id) {
                    tags.push(("ЦЕЛЬ", pal::IK));
                } else if self.project.ik.iter().any(|c| c.bones.contains(&id)) {
                    tags.push(("IK", pal::IK));
                }
                let name = if bone.sprite.is_some() { format!("{}  🖼", bone.name) } else { bone.name.clone() };
                if theme::list_row(ui, depth, &name, self.selected == Some(id), &tags).clicked() {
                    self.selected = Some(id);
                }
            }
        });
        ui.add_space(6.0);
        ui.separator();
        ui.horizontal(|ui| {
            theme::section(ui, "Картинки");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new("Импорт PNG").small()).clicked() {
                    self.import_images(ctx);
                }
            });
        });
        let mut remove = None;
        let mut assign = None;
        let used = self.selected.and_then(|s| self.project.bone(s)).and_then(|b| b.sprite.as_ref()).map(|s| s.image);
        egui::ScrollArea::vertical().id_salt("images").auto_shrink([false, true]).show(ui, |ui| {
            if self.project.images.is_empty() {
                theme::hint(ui, "Пока пусто. Импортируйте PNG — части персонажа по отдельности.");
            }
            for img in &self.project.images {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                    ui.painter().rect_filled(r, CornerRadius::ZERO, pal::BG);
                    if let Some(li) = self.images.get(&img.id) {
                        let s = li.tex.size_vec2();
                        let k = 26.0 / s.x.max(s.y).max(1.0);
                        let ir = Rect::from_center_size(r.center(), s * k);
                        ui.painter().image(li.tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    } else {
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, "⚠", FontId::proportional(14.0), pal::ANIM);
                    }
                    let color = if used == Some(img.id) { pal::ACCENT } else { pal::TEXT };
                    ui.label(egui::RichText::new(&img.name).color(color)).on_hover_text(&img.path);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new("✖").small().fill(Color32::TRANSPARENT)).on_hover_text("Удалить картинку").clicked() {
                            remove = Some(img.id);
                        }
                        if ui
                            .add_enabled(self.selected.is_some(), egui::Button::new("➡").small().fill(Color32::TRANSPARENT))
                            .on_hover_text("Назначить выбранной кости")
                            .clicked()
                        {
                            assign = Some(img.id);
                        }
                    });
                });
            }
        });
        if let Some(id) = remove {
            self.project.remove_image(id);
            Arc::make_mut(&mut self.images).remove(&id);
        }
        if let (Some(img), Some(bone)) = (assign, self.selected)
            && let Some(b) = self.project.bone_mut(bone) {
                match &mut b.sprite {
                    Some(s) => s.image = img,
                    None => b.sprite = Some(Sprite::new(img)),
                }
            }
    }

    // ------------------------------------------------------------------
    // Правая панель: свойства
    // ------------------------------------------------------------------

    fn right_panel(&mut self, ui: &mut egui::Ui, pose: &Pose) {
        let Some(id) = self.selected else {
            theme::section(ui, "Свойства");
            theme::hint(ui, "Выберите кость на холсте или в списке слева.");
            return;
        };
        let Some(bone) = self.project.bone(id).cloned() else { return };
        let setup = self.mode == Mode::Setup;

        theme::section(ui, "Кость");
        let mut name = bone.name.clone();
        let resp = ui.add(
            egui::TextEdit::singleline(&mut name)
                .font(theme::semibold(16.0))
                .desired_width(f32::INFINITY)
                .margin(vec2(8.0, 6.0)),
        );
        if resp.changed()
            && let Some(b) = self.project.bone_mut(id)
        {
            b.name = name;
        }

        if setup {
            let parent_name = |p: Option<u32>| p.and_then(|p| self.project.bone(p)).map_or("(нет)".to_string(), |b| b.name.clone());
            let mut parent = bone.parent;
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Родитель").color(pal::TEXT_DIM));
                egui::ComboBox::from_id_salt("parent").selected_text(parent_name(parent)).show_ui(ui, |ui| {
                    ui.selectable_value(&mut parent, None, "(нет)");
                    for b in &self.project.bones {
                        if !self.project.is_ancestor(id, b.id) {
                            ui.selectable_value(&mut parent, Some(b.id), &b.name);
                        }
                    }
                });
            });
            if parent != bone.parent
                && let Some(b) = self.project.bone_mut(id) {
                    b.parent = parent;
                }
        }

        ui.add_space(4.0);
        ui.separator();
        let header = if setup { "Трансформация".to_string() } else { format!("Трансформация · кадр {}", self.cur_frame()) };
        theme::section(ui, &header);

        let local = pose.local(id);
        let frame = self.cur_frame();
        let anim = self.project.animations.get(self.anim);
        let has_key = |ch: Channel| anim.is_some_and(|a| a.get_key(id, ch, frame).is_some());
        let keys: Vec<bool> = Channel::TRANSFORM.iter().map(|c| has_key(*c)).collect();
        let image_key = has_key(Channel::Image);

        let mut edits: Vec<(Channel, [f32; 2])> = vec![];
        let mut toggles: Vec<Channel> = vec![];
        egui::Grid::new("transform").num_columns(4).spacing([6.0, 4.0]).show(ui, |ui| {
            for (ci, ch) in Channel::TRANSFORM.into_iter().enumerate() {
                let mut v = local.get(ch);
                ui.horizontal(|ui| {
                    theme::swatch(ui, channel_color(Some(ch)));
                    ui.label(egui::RichText::new(ch.label()).color(pal::TEXT_DIM));
                });
                let (speed, dec) = match ch {
                    Channel::Rotate => (0.5, 1),
                    Channel::Translate => (0.5, 1),
                    Channel::Scale | Channel::Image | Channel::Deform => (0.01, 2),
                };
                let mut changed = ui.add(egui::DragValue::new(&mut v[0]).speed(speed).max_decimals(dec)).changed();
                if ch == Channel::Rotate {
                    ui.label("°");
                } else {
                    changed |= ui.add(egui::DragValue::new(&mut v[1]).speed(speed).max_decimals(dec)).changed();
                }
                if changed {
                    edits.push((ch, v));
                }
                if !setup {
                    let hint = if keys[ci] { "Удалить ключ на этом кадре" } else { "Поставить ключ" };
                    if key_toggle(ui, keys[ci], channel_color(Some(ch))).on_hover_text(hint).clicked() {
                        toggles.push(ch);
                    }
                }
                ui.end_row();
            }
        });
        for (ch, v) in edits {
            self.edit_channel(id, ch, v);
        }
        for ch in toggles {
            let interp = self.new_interp;
            let v = local.get(ch);
            if let Some(a) = self.anim_mut()
                && a.remove_key(id, ch, frame).is_none() {
                    a.set_key(id, ch, frame, v, interp);
                }
        }

        if setup {
            let mut len = bone.length;
            ui.horizontal(|ui| {
                ui.label("Длина");
                if ui.add(egui::DragValue::new(&mut len).speed(0.5).range(0.0..=10000.0).max_decimals(1)).changed()
                    && let Some(b) = self.project.bone_mut(id) {
                        b.length = len;
                    }
            });
        } else if ui.button("Ключ на все каналы (K)").clicked() {
            self.key_selected_bone();
        }

        self.ik_section(ui, id, setup);
        self.physics_section(ui, id, setup);

        // --- Картинка ---
        ui.add_space(6.0);
        ui.separator();
        theme::section(ui, "Картинка");
        if !setup {
            self.image_keys_section(ui, id, &bone, pose, frame, image_key);
        }
        let mut sprite = bone.sprite.clone();
        let img_name = |sid: Option<u32>| sid.and_then(|i| self.project.image(i)).map_or("(нет)".to_string(), |i| i.name.clone());
        let mut img = sprite.as_ref().map(|s| s.image);
        if !setup {
            ui.label(egui::RichText::new("Картинка сетапа и её положение:").size(12.0).color(pal::TEXT_FAINT));
        }
        ui.add_enabled_ui(setup, |ui| egui::ComboBox::from_id_salt("sprite_img").selected_text(img_name(img)).show_ui(ui, |ui| {
            ui.selectable_value(&mut img, None, "(нет)");
            for i in &self.project.images {
                ui.selectable_value(&mut img, Some(i.id), &i.name);
            }
        }));
        match (img, &mut sprite) {
            (None, s) => *s = None,
            (Some(i), Some(s)) => s.image = i,
            (Some(i), s @ None) => *s = Some(Sprite::new(i)),
        }
        if let Some(s) = &mut sprite {
            ui.add_enabled_ui(setup, |ui| {
                egui::Grid::new("sprite").num_columns(3).spacing([6.0, 4.0]).show(ui, |ui| {
                    let o = &mut s.offset;
                    ui.label("Смещение");
                    ui.add(egui::DragValue::new(&mut o.x).speed(0.5).max_decimals(1));
                    ui.add(egui::DragValue::new(&mut o.y).speed(0.5).max_decimals(1));
                    ui.end_row();
                    ui.label("Поворот");
                    ui.add(egui::DragValue::new(&mut o.rotation).speed(0.5).max_decimals(1));
                    ui.label("°");
                    ui.end_row();
                    ui.label("Масштаб");
                    ui.add(egui::DragValue::new(&mut o.scale_x).speed(0.01).max_decimals(2));
                    ui.add(egui::DragValue::new(&mut o.scale_y).speed(0.01).max_decimals(2));
                    ui.end_row();
                    ui.label("Слой (Z)");
                    ui.add(egui::DragValue::new(&mut s.z).speed(0.1));
                    ui.end_row();
                });
            });
            if setup {
                self.mesh_ui(ui, id, s);
            } else {
                self.deform_ui(ui, id, s, pose, frame);
            }
        }
        if sprite != bone.sprite
            && let Some(b) = self.project.bone_mut(id) {
                b.sprite = sprite;
            }

        ui.add_space(8.0);
        ui.separator();
        if setup {
            ui.horizontal(|ui| {
                if ui.button("+ Дочерняя кость").clicked() {
                    self.add_child_bone();
                }
                if ui.button("Удалить кость").clicked() {
                    self.delete_selected_bone();
                }
            });
        } else if ui.button("Сбросить кадр к сетапу").on_hover_text("Удалить ключи этой кости на текущем кадре").clicked()
            && let Some(a) = self.anim_mut() {
                for ch in Channel::ALL {
                    a.remove_key(id, ch, frame);
                }
            }
    }

    // ------------------------------------------------------------------
    // Вьюпорт
    // ------------------------------------------------------------------

    fn pick(&self, pose: &Pose, pos: Pos2, to_screen: &impl Fn([f32; 2]) -> Pos2) -> Option<u32> {
        if self.show_bones {
            let mut best: Option<(f32, u32)> = None;
            for (id, _) in self.project.hierarchy() {
                let bone = self.project.bone(id).unwrap();
                let w = pose.world(id);
                let a = to_screen(w.apply([0.0, 0.0]));
                let b = to_screen(w.apply([bone.length, 0.0]));
                let d = dist_to_segment(pos, a, b);
                let thr = if a.distance(b) < 4.0 { 9.0 } else { 7.0 };
                if d <= thr && best.is_none_or(|(bd, _)| d <= bd) {
                    best = Some((d, id));
                }
            }
            if let Some((_, id)) = best {
                return Some(id);
            }
        }
        // Попадание по непрозрачному пикселю картинки (сверху вниз).
        let zoom = self.zoom;
        let world = {
            let origin = to_screen([0.0, 0.0]);
            [(pos.x - origin.x) / zoom, (pos.y - origin.y) / zoom]
        };
        for item in self.draw_list(pose).iter().rev() {
            let Some(li) = self.images.get(&item.image) else { continue };
            let Some(uv) = item.uv_at(world) else { continue };
            let (w, h) = (li.rgba.width(), li.rgba.height());
            let (u, v) = (((uv[0] * w as f32) as u32).min(w - 1), ((uv[1] * h as f32) as u32).min(h - 1));
            if li.rgba.get_pixel(u, v).0[3] > 20 {
                return Some(item.bone);
            }
        }
        None
    }

    fn sizes(&self) -> HashMap<u32, [f32; 2]> {
        self.images.iter().map(|(id, li)| (*id, [li.rgba.width() as f32, li.rgba.height() as f32])).collect()
    }

    fn draw_list(&self, pose: &Pose) -> Vec<DrawItem> {
        self.project.draw_list(pose, &self.sizes())
    }

    /// Подгоняет камеру так, чтобы весь скелет с картинками был виден.
    fn fit_view(&mut self, pose: &Pose) {
        let mut pts: Vec<[f32; 2]> = vec![];
        for b in &self.project.bones {
            let w = pose.world(b.id);
            pts.push(w.apply([0.0, 0.0]));
            pts.push(w.apply([b.length, 0.0]));
        }
        for item in self.draw_list(pose) {
            pts.extend(item.verts);
        }
        let (mut mn, mut mx) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in &pts {
            for i in 0..2 {
                mn[i] = mn[i].min(p[i]);
                mx[i] = mx[i].max(p[i]);
            }
        }
        let (bw, bh) = ((mx[0] - mn[0]).max(100.0), (mx[1] - mn[1]).max(100.0));
        let rect = self.view_rect;
        if pts.is_empty() || rect.width() < 10.0 {
            self.cam_offset = Vec2::ZERO;
            self.zoom = 1.0;
            return;
        }
        self.zoom = (rect.width() * 0.75 / bw).min(rect.height() * 0.75 / bh).clamp(0.05, 3.0);
        let c = [(mn[0] + mx[0]) / 2.0, (mn[1] + mx[1]) / 2.0];
        self.cam_offset = vec2(-c[0] * self.zoom, -c[1] * self.zoom);
    }

    fn draw_sprites(&self, painter: &egui::Painter, items: &[DrawItem], to_screen: &impl Fn([f32; 2]) -> Pos2, tint: Color32) {
        for item in items {
            let Some(li) = self.images.get(&item.image) else { continue };
            let mut mesh = Mesh::with_texture(li.tex.id());
            for (v, uv) in item.verts.iter().zip(&item.uvs) {
                mesh.vertices.push(egui::epaint::Vertex { pos: to_screen(*v), uv: pos2(uv[0], uv[1]), color: tint });
            }
            for t in &item.tris {
                mesh.add_triangle(t[0], t[1], t[2]);
            }
            painter.add(Shape::mesh(mesh));
        }
    }

    fn viewport(&mut self, ui: &mut egui::Ui, pose: &Pose) {
        let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = resp.rect;
        let previous_height = self.view_rect.height();
        self.view_rect = rect;
        if self.fit_pending {
            self.fit_pending = false;
            self.fit_view(pose);
        } else if previous_height > 0.0 && rect.height() > 0.0 && rect.height() != previous_height {
            let zoom = (self.zoom * rect.height() / previous_height).clamp(0.05, 20.0);
            self.cam_offset *= zoom / self.zoom;
            self.zoom = zoom;
        }

        // Масштаб колесом относительно курсора.
        if let Some(hover) = resp.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let c = rect.center() + self.cam_offset;
                let w = (hover - c) / self.zoom;
                let nz = (self.zoom * (scroll * 0.0025).exp()).clamp(0.05, 20.0);
                self.cam_offset = hover - w * nz - rect.center();
                self.zoom = nz;
            }
        }
        if resp.dragged_by(PointerButton::Middle) || resp.dragged_by(PointerButton::Secondary) {
            self.cam_offset += resp.drag_delta();
        }

        let center = rect.center() + self.cam_offset;
        let zoom = self.zoom;
        let to_screen = move |p: [f32; 2]| pos2(center.x + p[0] * zoom, center.y + p[1] * zoom);
        let to_world = move |p: Pos2| [(p.x - center.x) / zoom, (p.y - center.y) / zoom];
        let parents: HashMap<u32, Option<u32>> = self.project.bones.iter().map(|b| (b.id, b.parent)).collect();
        let parent_world =
            |bone: u32| parents.get(&bone).copied().flatten().map_or(Affine::IDENTITY, |p| pose.world(p));

        // --- Взаимодействие ---
        let mouse = resp.interact_pointer_pos().or(resp.hover_pos());
        self.view_mouse = mouse;
        let shift = ui.input(|i| i.modifiers.shift);

        if resp.drag_started_by(PointerButton::Primary) {
            let press = ui.input(|i| i.pointer.press_origin()).or(mouse).unwrap_or(rect.center());
            let wp = to_world(press);
            self.playing = false;
            let hit = self.pick(pose, press, &to_screen);
            if self.tool == Tool::Create && self.mode == Mode::Setup {
                self.view_drag = Some(ViewDrag::Create { parent: hit.or(self.selected), from: wp });
            } else if self.tool == Tool::Deform && self.mode == Mode::Animate {
                // Картинка под курсором, иначе — картинка выбранной кости.
                let target = self
                    .draw_list(pose)
                    .iter()
                    .rev()
                    .find(|i| i.uv_at(wp).is_some())
                    .map(|i| i.bone)
                    .or(self.selected.filter(|b| self.project.bone(*b).is_some_and(|b| b.sprite.is_some())));
                self.view_drag = match target {
                    Some(bone) => self.start_deform(bone, press, wp, pose, &to_screen),
                    None => Some(ViewDrag::Pan),
                };
            } else if let Some(mut bone) = hit {
                // Кость в IK-цепочке тянем за цель: поворачивать её вручную бессмысленно.
                let mut tool = self.tool;
                if let Some(c) = self.project.ik_of_chain_bone(bone) {
                    bone = c.target;
                    tool = Tool::Move;
                }
                self.selected = Some(bone);
                let local = pose.local(bone);
                let inv = parent_world(bone).inverse();
                let pm = inv.apply(wp);
                self.view_drag = Some(match tool {
                    Tool::Rotate | Tool::Create | Tool::Deform => {
                        let ang = (pm[1] - local.y).atan2(pm[0] - local.x).to_degrees();
                        ViewDrag::Rotate { bone, start: local.rotation, last_angle: ang, accum: 0.0 }
                    }
                    Tool::Move => ViewDrag::Move { bone, start: [local.x, local.y], start_mouse: pm },
                    Tool::Scale => {
                        let o = pose.world(bone).apply([0.0, 0.0]);
                        let d = ((wp[0] - o[0]).powi(2) + (wp[1] - o[1]).powi(2)).sqrt().max(1e-3);
                        ViewDrag::Scale { bone, start: [local.scale_x, local.scale_y], start_dist: d }
                    }
                });
            } else {
                self.view_drag = Some(ViewDrag::Pan);
            }
        }

        if resp.dragged_by(PointerButton::Primary)
            && let Some(m) = mouse {
                let wm = to_world(m);
                let mut edit: Option<(u32, Channel, [f32; 2])> = None;
                let mut deform: Option<(u32, Vec<[f32; 2]>)> = None;
                match &mut self.view_drag {
                    Some(ViewDrag::Pan) => self.cam_offset += resp.drag_delta(),
                    Some(ViewDrag::Rotate { bone, start, last_angle, accum }) => {
                        let local = pose.local(*bone);
                        let pm = parent_world(*bone).inverse().apply(wm);
                        let ang = (pm[1] - local.y).atan2(pm[0] - local.x).to_degrees();
                        *accum += wrap_deg(ang - *last_angle);
                        *last_angle = ang;
                        let mut r = *start + *accum;
                        if shift {
                            r = (r / 15.0).round() * 15.0;
                        }
                        edit = Some((*bone, Channel::Rotate, [r, 0.0]));
                    }
                    Some(ViewDrag::Move { bone, start, start_mouse }) => {
                        let pm = parent_world(*bone).inverse().apply(wm);
                        edit = Some((*bone, Channel::Translate, [start[0] + pm[0] - start_mouse[0], start[1] + pm[1] - start_mouse[1]]));
                    }
                    Some(ViewDrag::Scale { bone, start, start_dist }) => {
                        let o = pose.world(*bone).apply([0.0, 0.0]);
                        let d = ((wm[0] - o[0]).powi(2) + (wm[1] - o[1]).powi(2)).sqrt();
                        let f = d / *start_dist;
                        let v = if shift { [start[0] * f, start[1]] } else { [start[0] * f, start[1] * f] };
                        edit = Some((*bone, Channel::Scale, v));
                    }
                    Some(ViewDrag::Deform { bone, start, weights, start_mouse, inv }) => {
                        let (dx, dy) = (wm[0] - start_mouse[0], wm[1] - start_mouse[1]);
                        let (lx, ly) = (inv.a * dx + inv.c * dy, inv.b * dx + inv.d * dy);
                        let verts = start.iter().zip(weights.iter()).map(|(s, w)| [s[0] + lx * w, s[1] + ly * w]).collect();
                        deform = Some((*bone, verts));
                    }
                    Some(ViewDrag::Create { .. }) | None => {}
                }
                if let Some((b, ch, v)) = edit {
                    self.edit_channel(b, ch, v);
                }
                if let Some((b, verts)) = deform {
                    self.set_deform(b, verts);
                }
            }

        if resp.drag_stopped() {
            if let (Some(ViewDrag::Create { parent, from }), Some(m)) = (self.view_drag.take(), mouse) {
                let to = to_world(m);
                let screen_len = to_screen(from).distance(m);
                if screen_len > 4.0 {
                    let parent = parent.filter(|p| self.project.bone(*p).is_some());
                    let inv = parent.map_or(Affine::IDENTITY, |p| pose.world(p)).inverse();
                    let (p, q) = (inv.apply(from), inv.apply(to));
                    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
                    let id = self.project.alloc_id();
                    self.project.bones.push(Bone {
                        id,
                        name: format!("кость{id}"),
                        parent,
                        setup: Transform { x: p[0], y: p[1], rotation: dy.atan2(dx).to_degrees(), scale_x: 1.0, scale_y: 1.0 },
                        length: (dx * dx + dy * dy).sqrt(),
                        sprite: None,
                    });
                    self.selected = Some(id);
                }
            }
            self.view_drag = None;
        }

        if resp.clicked()
            && let Some(m) = mouse {
                self.selected = self.pick(pose, m, &to_screen);
            }

        // --- Отрисовка ---
        painter.rect_filled(rect, CornerRadius::ZERO, pal::BG);
        let mut step = 25.0;
        while step * zoom < 14.0 {
            step *= 2.0;
        }
        let wmin = to_world(rect.min);
        let wmax = to_world(rect.max);
        // Мелкая сетка + каждая 4-я линия ярче.
        let minor = stk(1.0, Color32::from_rgb(0x18, 0x1a, 0x1e));
        let major = stk(1.0, Color32::from_rgb(0x21, 0x24, 0x29));
        let mut gx = (wmin[0] / step).floor() * step;
        while gx <= wmax[0] {
            let x = to_screen([gx, 0.0]).x;
            let m = ((gx / step).round() as i64).rem_euclid(4) == 0;
            painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], if m { major } else { minor });
            gx += step;
        }
        let mut gy = (wmin[1] / step).floor() * step;
        while gy <= wmax[1] {
            let y = to_screen([0.0, gy]).y;
            let m = ((gy / step).round() as i64).rem_euclid(4) == 0;
            painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], if m { major } else { minor });
            gy += step;
        }
        let o = to_screen([0.0, 0.0]);
        painter.line_segment([pos2(rect.left(), o.y), pos2(rect.right(), o.y)], stk(1.0, pal::ANIM.gamma_multiply(0.35)));
        painter.line_segment([pos2(o.x, rect.top()), pos2(o.x, rect.bottom())], stk(1.0, pal::CH_ROTATE.gamma_multiply(0.35)));

        // Луковая кожура: соседние кадры полупрозрачно.
        if self.mode == Mode::Animate && self.onion && !self.playing
            && let Some(a) = self.project.animations.get(self.anim) {
                let f = self.frame.round();
                let step = self.onion_step as f32;
                if f - step >= 0.0 {
                    let p = self.project.pose(Some(a), f - step);
                    self.draw_sprites(&painter, &self.draw_list(&p), &to_screen, Color32::from_rgba_unmultiplied(255, 90, 90, 70));
                }
                if f + step <= a.length as f32 {
                    let p = self.project.pose(Some(a), f + step);
                    self.draw_sprites(&painter, &self.draw_list(&p), &to_screen, Color32::from_rgba_unmultiplied(90, 255, 120, 70));
                }
            }

        let items = self.draw_list(pose);
        self.draw_sprites(&painter, &items, &to_screen, Color32::WHITE);

        // Рамка вокруг картинки выбранной кости; у меша — ещё и сетка.
        if let Some(sel) = self.selected {
            for item in items.iter().filter(|i| i.bone == sel) {
                if item.is_mesh && (self.show_bones || self.tool == Tool::Deform) {
                    let wire = stk(1.0, Color32::from_rgba_unmultiplied(120, 220, 255, 70));
                    for t in &item.tris {
                        let [a, b, c] = t.map(|i| to_screen(item.verts[i as usize]));
                        painter.line_segment([a, b], wire);
                        painter.line_segment([b, c], wire);
                        painter.line_segment([c, a], wire);
                    }
                }
                let pts: Vec<Pos2> = item.outline.iter().map(|i| to_screen(item.verts[*i as usize])).collect();
                painter.add(Shape::closed_line(pts, stk(1.0, Color32::from_rgba_unmultiplied(255, 170, 40, 120))));
            }
        }

        if self.show_bones {
            let hover_bone = if self.view_drag.is_none() { resp.hover_pos().and_then(|h| self.pick(pose, h, &to_screen)) } else { None };
            let ik_color = pal::IK;
            // Линии от конца IK-цепочки к цели.
            for c in &self.project.ik {
                let (Some(&end), Some(end_bone)) = (c.bones.last(), c.bones.last().and_then(|b| self.project.bone(*b))) else {
                    continue;
                };
                let tip = to_screen(pose.world(end).apply([end_bone.length, 0.0]));
                let t = to_screen(pose.world(c.target).apply([0.0, 0.0]));
                painter.add(Shape::dashed_line(&[tip, t], stk(1.0, ik_color.gamma_multiply(0.7)), 3.0, 3.0));
            }
            for (id, _) in self.project.hierarchy() {
                let bone = self.project.bone(id).unwrap();
                let w = pose.world(id);
                let a = to_screen(w.apply([0.0, 0.0]));
                let b = to_screen(w.apply([bone.length, 0.0]));
                let selected = self.selected == Some(id);
                let is_target = self.project.ik.iter().any(|c| c.target == id);
                let in_chain = self.project.ik_of_chain_bone(id).is_some();
                let (fill, stroke) = if selected {
                    (pal::ACCENT.gamma_multiply(0.55), pal::ACCENT)
                } else if hover_bone == Some(id) {
                    (Color32::from_white_alpha(70), Color32::WHITE)
                } else if is_target || in_chain {
                    (ik_color.gamma_multiply(0.3), ik_color)
                } else if self.project.physics_root_of(id).is_some() {
                    (pal::PHYS.gamma_multiply(0.22), pal::PHYS.gamma_multiply(0.85))
                } else {
                    (Color32::from_white_alpha(28), Color32::from_rgb(0xc4, 0xc8, 0xd0))
                };
                if let Some(p) = bone.parent.filter(|_| bone.setup.x.abs() + bone.setup.y.abs() > 0.01) {
                    // пунктир к родителю, если кость не начинается в его начале
                    let pa = to_screen(pose.world(p).apply([0.0, 0.0]));
                    painter.add(Shape::dashed_line(&[pa, a], stk(1.0, Color32::from_rgba_unmultiplied(160, 160, 170, 60)), 4.0, 4.0));
                }
                let len = a.distance(b);
                if is_target {
                    // Цель IK: кольцо с перекрестием.
                    painter.circle_filled(a, 9.0, fill);
                    painter.circle_stroke(a, 9.0, stk(2.0, stroke));
                    painter.circle_stroke(a, 3.5, stk(1.5, stroke));
                    painter.line_segment([a - vec2(13.0, 0.0), a - vec2(6.0, 0.0)], stk(1.5, stroke));
                    painter.line_segment([a + vec2(6.0, 0.0), a + vec2(13.0, 0.0)], stk(1.5, stroke));
                    painter.line_segment([a - vec2(0.0, 13.0), a - vec2(0.0, 6.0)], stk(1.5, stroke));
                    painter.line_segment([a + vec2(0.0, 6.0), a + vec2(0.0, 13.0)], stk(1.5, stroke));
                } else if len < 4.0 {
                    painter.circle_filled(a, 6.0, fill);
                    painter.circle_stroke(a, 6.0, stk(1.5, stroke));
                    painter.line_segment([a - vec2(9.0, 0.0), a + vec2(9.0, 0.0)], stk(1.0, stroke));
                    painter.line_segment([a - vec2(0.0, 9.0), a + vec2(0.0, 9.0)], stk(1.0, stroke));
                } else {
                    let dir = (b - a) / len;
                    let n = vec2(-dir.y, dir.x);
                    let wdt = (len * 0.12).clamp(3.0, 9.0);
                    let m = a + dir * (len * 0.2);
                    let pts = vec![a, m + n * wdt, b, m - n * wdt];
                    painter.add(Shape::convex_polygon(pts, fill, stk(1.5, stroke)));
                    painter.circle_stroke(a, wdt * 0.6, stk(1.5, stroke));
                }
                if selected {
                    painter.text(b + vec2(6.0, -6.0), Align2::LEFT_BOTTOM, &bone.name, FontId::proportional(12.0), stroke);
                }
            }
        }

        if self.tool == Tool::Deform && self.mode == Mode::Animate
            && let Some(m) = mouse.filter(|m| rect.contains(*m))
        {
            let c = Color32::from_rgb(80, 215, 200);
            painter.circle_stroke(m, self.brush, stk(1.5, c));
            painter.circle_stroke(m, self.brush * 0.5, stk(1.0, c.gamma_multiply(0.4)));
        }

        if let (Some(ViewDrag::Create { from, .. }), Some(m)) = (&self.view_drag, mouse) {
            let a = to_screen(*from);
            painter.line_segment([a, m], stk(2.0, Color32::from_rgb(120, 220, 255)));
            painter.circle_stroke(a, 4.0, stk(1.5, Color32::from_rgb(120, 220, 255)));
        }

        theme::chip(
            &painter,
            rect.right_top() + vec2(-12.0, 12.0),
            Align2::RIGHT_TOP,
            &format!("{:.0}%", self.zoom * 100.0),
            pal::SURFACE,
            pal::TEXT_DIM,
        );
        if self.mode == Mode::Setup && self.project.images.is_empty() && self.project.bones.len() <= 1 && self.view_drag.is_none() {
            let hint = if self.tool == Tool::Create { "Потяните мышью, чтобы создать кость" } else { "Выберите «Кость» (B), чтобы начать" };
            painter.text(rect.center_top() + vec2(0.0, 52.0), Align2::CENTER_TOP, hint, FontId::proportional(14.0), pal::TEXT_DIM);
        }
    }

    // ------------------------------------------------------------------
    // Таймлайн
    // ------------------------------------------------------------------

    fn timeline_rows(&self) -> Vec<Row> {
        let mut rows = vec![];
        for (id, depth) in self.project.hierarchy() {
            rows.push(Row { bone: id, ch: None, depth });
            if self.selected == Some(id) {
                // Строка «Картинка» — только если кости есть что менять.
                let has_sprite = self.project.bone(id).is_some_and(|b| b.sprite.is_some());
                let has_img_keys = self
                    .project
                    .animations
                    .get(self.anim)
                    .and_then(|a| a.track(id))
                    .is_some_and(|t| !t.image.is_empty());
                let has_mesh = self.project.bone(id).is_some_and(|b| b.sprite.as_ref().is_some_and(|s| s.mesh.is_some()));
                let has_deform = self
                    .project
                    .animations
                    .get(self.anim)
                    .and_then(|a| a.track(id))
                    .is_some_and(|t| !t.deform.is_empty());
                for ch in Channel::ALL {
                    let show = match ch {
                        Channel::Image => has_sprite || has_img_keys,
                        Channel::Deform => has_mesh || has_deform,
                        _ => true,
                    };
                    if show {
                        rows.push(Row { bone: id, ch: Some(ch), depth: depth + 1 });
                    }
                }
            }
        }
        rows
    }

    fn row_keys(&self, row: &Row) -> Vec<(i32, Interp)> {
        let Some(t) = self.project.animations.get(self.anim).and_then(|a| a.track(row.bone)) else { return vec![] };
        match row.ch {
            Some(ch) => t.keys(ch).iter().map(|k| (k.frame, k.interp)).collect(),
            None => {
                let mut m: std::collections::BTreeMap<i32, Interp> = Default::default();
                for ch in Channel::ALL {
                    for k in t.keys(ch) {
                        m.entry(k.frame).or_insert(k.interp);
                    }
                }
                m.into_iter().collect()
            }
        }
    }

    fn row_refs(&self, row: &Row, frame: i32) -> Vec<KeyRef> {
        let Some(a) = self.project.animations.get(self.anim) else { return vec![] };
        let chans: Vec<Channel> = row.ch.map_or(Channel::ALL.to_vec(), |c| vec![c]);
        chans.into_iter().filter(|c| a.get_key(row.bone, *c, frame).is_some()).map(|c| (row.bone, c, frame)).collect()
    }

    fn timeline(&mut self, ui: &mut egui::Ui) {
        let animate = self.mode == Mode::Animate;
        // --- Строка 1: анимации ---
        ui.horizontal(|ui| {
            theme::section(ui, "Анимация");
            let names: Vec<String> = self.project.animations.iter().map(|a| a.name.clone()).collect();
            let mut idx = self.anim;
            egui::ComboBox::from_id_salt("anim_select")
                .width(170.0)
                .selected_text(egui::RichText::new(names.get(idx).cloned().unwrap_or_default()).font(theme::semibold(14.0)))
                .show_ui(ui, |ui| {
                    for (i, n) in names.iter().enumerate() {
                        ui.selectable_value(&mut idx, i, n);
                    }
                });
            if idx != self.anim {
                self.anim = idx;
                self.key_sel.clear();
                self.frame = 0.0;
            }
            ui.spacing_mut().item_spacing.x = 2.0;
            if ui.button("✚").on_hover_text("Новая анимация").clicked() {
                let name = self.project.free_animation_name(format!("анимация{}", self.project.animations.len() + 1));
                self.project.animations.push(Animation::new(name));
                self.anim = self.project.animations.len() - 1;
                self.key_sel.clear();
            }
            if ui.button("Копия").on_hover_text("Дублировать анимацию").clicked()
                && let Some(mut a) = self.project.animations.get(self.anim).cloned() {
                    a.name = self.project.free_animation_name(format!("{} копия", a.name));
                    self.project.animations.push(a);
                    self.anim = self.project.animations.len() - 1;
                }
            if ui
                .add_enabled(self.project.animations.len() > 1, egui::Button::new("✖"))
                .on_hover_text("Удалить анимацию")
                .clicked()
            {
                self.project.animations.remove(self.anim);
                self.anim = self.anim.saturating_sub(1);
                self.key_sel.clear();
            }
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.menu_button("Параметры", |ui| {
                if let Some(a) = self.project.animations.get_mut(self.anim) {
                    egui::Grid::new("clip_settings").num_columns(2).show(ui, |ui| {
                        ui.label("Название");
                        ui.add(egui::TextEdit::singleline(&mut a.name).desired_width(130.0));
                        ui.end_row();
                        ui.label("Кадров/с");
                        ui.add(egui::DragValue::new(&mut a.fps).range(1..=120));
                        ui.end_row();
                        ui.label("Длина");
                        ui.add(egui::DragValue::new(&mut a.length).range(1..=100_000).suffix(" кадр."));
                        ui.end_row();
                    });
                    if ui.button("Подогнать длину по ключам").clicked() {
                        a.length = a.last_key_frame().max(1);
                        ui.close_menu();
                    }
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(animate, |ui| {
                    if self.onion {
                        ui.add(egui::DragValue::new(&mut self.onion_step).range(1..=30).prefix("±"));
                    }
                    if theme::seg(ui, "Калька", self.onion)
                        .on_hover_text("Показывать соседние кадры (onion skin)")
                        .clicked()
                    {
                        self.onion = !self.onion;
                    }
                });
            });
        });

        // --- Строка 2: транспорт и ключи ---
        ui.horizontal(|ui| {
            ui.add_enabled_ui(animate, |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if ui.button("⏮").on_hover_text("В начало (Home)").clicked() {
                    self.set_frame(0.0);
                }
                if ui.button("⏴").on_hover_text("Кадр назад (⬅)").clicked() {
                    self.playing = false;
                    self.set_frame(self.frame.round() - 1.0);
                }
                let (play, color) = if self.playing { ("⏸  Пауза", pal::ANIM) } else { ("⏵  Пуск", pal::ACCENT) };
                if theme::primary(ui, play, color).on_hover_text("Пуск/пауза (Пробел)").clicked() {
                    self.toggle_play();
                }
                if ui.button("⏵").on_hover_text("Кадр вперёд (➡)").clicked() {
                    self.playing = false;
                    self.set_frame(self.frame.round() + 1.0);
                }
                if ui.button("⏭").on_hover_text("В конец (End)").clicked() {
                    self.set_frame(f32::MAX);
                }
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add_space(4.0);
                let len = self.project.animations.get(self.anim).map_or(0, |a| a.length);
                ui.label(
                    egui::RichText::new(format!("{:03}", self.frame.floor() as i32))
                        .font(FontId::monospace(18.0))
                        .color(if animate { pal::TEXT } else { pal::TEXT_FAINT }),
                );
                ui.label(egui::RichText::new(format!("/ {len:03}")).font(FontId::monospace(13.0)).color(pal::TEXT_FAINT));
                if theme::seg(ui, "Цикл", self.looping).clicked() {
                    self.looping = !self.looping;
                }
                theme::vsep(ui);
                if ui.button("+ Ключ").on_hover_text("Ключ на все каналы выбранной кости (K)").clicked() {
                    self.key_selected_bone();
                }
                ui.label(egui::RichText::new("новые:").color(pal::TEXT_FAINT));
                egui::ComboBox::from_id_salt("new_interp").width(110.0).selected_text(self.new_interp.label()).show_ui(ui, |ui| {
                    for i in Interp::ALL {
                        ui.selectable_value(&mut self.new_interp, i, i.label());
                    }
                });
                if !self.key_sel.is_empty() {
                    theme::vsep(ui);
                    ui.label(egui::RichText::new(format!("выделено {}", self.key_sel.len())).color(pal::ACCENT));
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for i in Interp::ALL {
                        if ui.button(i.label()).on_hover_text("Интерполяция выделенных ключей").clicked() {
                            self.set_selected_interp(i);
                        }
                    }
                    if ui.button("✖").on_hover_text("Удалить выделенные ключи (Del)").clicked() {
                        self.delete_selected_keys();
                    }
                }
            });
            if !animate {
                theme::hint(ui, "Таймлайн работает в режиме «Анимация» (Tab).");
            }
        });
        ui.add_space(4.0);

        // --- Линейка и дорожки ---
        let length = self.project.animations.get(self.anim).map_or(1, |a| a.length.max(1));
        let name_w = 170.0;
        let row_h = 22.0;
        let full = ui.available_rect_before_wrap();
        let x0 = full.left() + name_w + 10.0;
        let x1 = (full.right() - 20.0).max(x0 + 10.0);
        let ppf = (x1 - x0) / length as f32;
        let fx = move |f: f32| x0 + f * ppf;
        let frame_at = move |x: f32| ((x - x0) / ppf).round().clamp(0.0, length as f32);

        let (rresp, rp) = ui.allocate_painter(vec2(full.width(), 24.0), Sense::click_and_drag());
        let rr = rresp.rect;
        rp.rect_filled(rr, CornerRadius::ZERO, pal::BG);
        let mut label_step = 1;
        for s in [1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 5000] {
            label_step = s;
            if s as f32 * ppf >= 36.0 {
                break;
            }
        }
        for f in 0..=length {
            let x = fx(f as f32);
            if f % label_step == 0 {
                rp.line_segment([pos2(x, rr.bottom() - 7.0), pos2(x, rr.bottom())], stk(1.0, pal::TEXT_FAINT));
                rp.text(pos2(x + 3.0, rr.top() + 3.0), Align2::LEFT_TOP, f.to_string(), FontId::monospace(10.5), pal::TEXT_DIM);
            } else if ppf >= 4.0 {
                rp.line_segment([pos2(x, rr.bottom() - 3.0), pos2(x, rr.bottom())], stk(1.0, pal::BORDER));
            }
        }
        if animate && rresp.is_pointer_button_down_on()
            && let Some(p) = rresp.interact_pointer_pos() {
                self.playing = false;
                self.frame = frame_at(p.x);
            }

        let rows = self.timeline_rows();
        let content_h = rows.len() as f32 * row_h + 4.0;
        let cur_x = fx(self.frame);
        let end_x = fx(length as f32);
        // Зона после конца анимации приглушена.
        rp.rect_filled(Rect::from_min_max(pos2(end_x, rr.top()), rr.max), CornerRadius::ZERO, Color32::from_black_alpha(90));
        rp.line_segment([pos2(end_x, rr.top()), pos2(end_x, rr.bottom())], stk(1.0, pal::TEXT_FAINT));
        if animate {
            // Головка плейхеда с номером кадра.
            let g = rp.layout_no_wrap(format!("{}", self.frame.floor() as i32), theme::semibold(11.0), pal::INK);
            let w = g.size().x + 10.0;
            let head = Rect::from_center_size(pos2(cur_x, rr.center().y), vec2(w, rr.height() - 4.0));
            rp.rect_filled(head, CornerRadius::ZERO, pal::ANIM);
            rp.galley(head.center() - g.size() / 2.0, g, pal::INK);
        }

        egui::ScrollArea::vertical().id_salt("tracks").auto_shrink([false, false]).drag_to_scroll(false).show(ui, |ui| {
            let h = content_h.max(ui.available_height());
            let (resp, p) = ui.allocate_painter(vec2(ui.available_width(), h), Sense::click_and_drag());
            let r = resp.rect;
            let row_at = |y: f32| -> Option<usize> {
                let i = ((y - r.top()) / row_h).floor();
                (i >= 0.0 && (i as usize) < rows.len()).then_some(i as usize)
            };
            let key_at = |app: &App, pos: Pos2| -> Option<(usize, i32)> {
                let ri = row_at(pos.y)?;
                let row = rows[ri];
                app.row_keys(&row)
                    .into_iter()
                    .map(|(f, _)| (f, (fx(f as f32) - pos.x).abs()))
                    .filter(|(_, d)| *d <= 6.0f32.max(ppf * 0.5))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(f, _)| (ri, f))
            };
            let shift = ui.input(|i| i.modifiers.shift);

            if animate {
                // нажатие и перетаскивание
                if resp.drag_started_by(PointerButton::Primary) {
                    let press = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
                    if press.x >= x0 - 6.0 {
                        if let Some((ri, f)) = key_at(self, press) {
                            let refs = self.row_refs(&rows[ri], f);
                            if !refs.iter().all(|k| self.key_sel.contains(k)) {
                                if !shift {
                                    self.key_sel.clear();
                                }
                                self.key_sel.extend(refs);
                            }
                            if let Some(a) = self.project.animations.get(self.anim) {
                                self.tl_drag = Some(TlDrag::Keys {
                                    orig: a.clone(),
                                    sel: self.key_sel.iter().copied().collect(),
                                    start_x: press.x,
                                    delta: 0,
                                });
                            }
                        } else {
                            self.tl_drag = Some(TlDrag::Scrub);
                        }
                        self.playing = false;
                    }
                }
                if resp.dragged_by(PointerButton::Primary)
                    && let Some(m) = resp.interact_pointer_pos() {
                        match &mut self.tl_drag {
                            Some(TlDrag::Scrub) => self.frame = frame_at(m.x),
                            Some(TlDrag::Keys { orig, sel, start_x, delta }) => {
                                let d = ((m.x - *start_x) / ppf).round() as i32;
                                let min_f = sel.iter().map(|k| k.2).min().unwrap_or(0);
                                let d = d.max(-min_f);
                                if d != *delta {
                                    *delta = d;
                                    let mut a = orig.clone();
                                    let mut moved = vec![];
                                    for &(b, ch, f) in sel.iter() {
                                        if let Some(k) = a.remove_key(b, ch, f) {
                                            moved.push((b, ch, k));
                                        }
                                    }
                                    let mut new_sel = BTreeSet::new();
                                    for (b, ch, k) in moved {
                                        let f = k.frame + d;
                                        a.insert_key(b, ch, Key { frame: f, ..k });
                                        new_sel.insert((b, ch, f));
                                    }
                                    self.key_sel = new_sel;
                                    self.project.animations[self.anim] = a;
                                }
                            }
                            None => {}
                        }
                    }
                if resp.drag_stopped() {
                    self.tl_drag = None;
                }
                if resp.clicked()
                    && let Some(m) = resp.interact_pointer_pos() {
                        if let Some(ri) = row_at(m.y) {
                            self.selected = Some(rows[ri].bone);
                        }
                        if m.x >= x0 - 6.0 {
                            if let Some((ri, f)) = key_at(self, m) {
                                let refs = self.row_refs(&rows[ri], f);
                                if shift {
                                    for k in refs {
                                        if !self.key_sel.remove(&k) {
                                            self.key_sel.insert(k);
                                        }
                                    }
                                } else {
                                    self.key_sel = refs.into_iter().collect();
                                }
                                self.frame = f as f32;
                            } else {
                                self.key_sel.clear();
                                self.frame = frame_at(m.x);
                            }
                            self.playing = false;
                        }
                    }
                if resp.secondary_clicked()
                    && let Some(m) = resp.interact_pointer_pos()
                        && let Some((ri, f)) = key_at(self, m) {
                            let refs = self.row_refs(&rows[ri], f);
                            if !refs.iter().all(|k| self.key_sel.contains(k)) {
                                self.key_sel = refs.into_iter().collect();
                            }
                        }
                resp.context_menu(|ui| {
                    ui.add_enabled_ui(!self.key_sel.is_empty(), |ui| {
                        for i in Interp::ALL {
                            if ui.button(format!("Интерполяция: {}", i.label())).clicked() {
                                self.set_selected_interp(i);
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        if ui.button("Копировать  (Ctrl+C)").clicked() {
                            self.copy_keys(ui.ctx());
                            ui.close_menu();
                        }
                    });
                    if ui.add_enabled(!self.clipboard.is_empty(), egui::Button::new("Вставить на текущий кадр  (Ctrl+V)")).clicked() {
                        self.paste_keys();
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.add_enabled(!self.key_sel.is_empty(), egui::Button::new("Удалить ключи  (Del)")).clicked() {
                        self.delete_selected_keys();
                        ui.close_menu();
                    }
                });
            } else if resp.clicked()
                && let Some(ri) = resp.interact_pointer_pos().and_then(|m| row_at(m.y)) {
                    self.selected = Some(rows[ri].bone);
                }

            // отрисовка дорожек
            p.rect_filled(r, CornerRadius::ZERO, pal::BG);
            for (i, row) in rows.iter().enumerate() {
                let y = r.top() + i as f32 * row_h;
                let rr = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), row_h));
                if !p.clip_rect().intersects(rr) {
                    continue;
                }
                let sel_bone = self.selected == Some(row.bone);
                let bg = if sel_bone && row.ch.is_none() {
                    pal::ACCENT.gamma_multiply(0.14)
                } else if row.ch.is_some() {
                    Color32::from_rgb(0x14, 0x15, 0x19)
                } else if i % 2 == 0 {
                    Color32::from_rgb(0x16, 0x17, 0x1b)
                } else {
                    pal::BG
                };
                p.rect_filled(rr, CornerRadius::ZERO, bg);
                if sel_bone && row.ch.is_none() {
                    p.rect_filled(Rect::from_min_size(rr.min, vec2(3.0, row_h)), CornerRadius::ZERO, pal::ACCENT);
                }
                let name = match row.ch {
                    Some(ch) => ch.label().to_string(),
                    None => self.project.bone(row.bone).map(|b| b.name.clone()).unwrap_or_default(),
                };
                let tc = match row.ch {
                    Some(_) => channel_color(row.ch),
                    None if sel_bone => Color32::WHITE,
                    None => pal::TEXT_DIM,
                };
                let left = r.left() + 10.0;
                let right = x0 - 10.0;
                let tx = left + theme::hierarchy_indent(row.depth, 10.0, right - left);
                if row.ch.is_some() {
                    p.rect_filled(Rect::from_center_size(pos2(tx + 3.0, y + row_h / 2.0), vec2(6.0, 6.0)), CornerRadius::ZERO, tc);
                }
                let text_x = if row.ch.is_some() { tx + 12.0 } else { tx };
                let label_rect = Rect::from_min_max(pos2(text_x, rr.top()), pos2(right, rr.bottom()));
                if theme::row_label(&p, label_rect, &name, FontId::proportional(13.0), tc)
                    && resp.hover_pos().is_some_and(|pos| label_rect.contains(pos))
                {
                    resp.clone().on_hover_text(&name);
                }
                if !animate {
                    continue;
                }
                let keys = self.row_keys(row);
                let cy = y + row_h / 2.0;
                // соединительные линии между ключами
                for w in keys.windows(2) {
                    if w[0].1 != Interp::Stepped {
                        p.line_segment(
                            [pos2(fx(w[0].0 as f32), cy), pos2(fx(w[1].0 as f32), cy)],
                            stk(2.0, channel_color(row.ch).gamma_multiply(0.3)),
                        );
                    }
                }
                for (f, interp) in keys {
                    let x = fx(f as f32);
                    let selected = self.row_refs(row, f).iter().any(|k| self.key_sel.contains(k));
                    let fill = if selected { Color32::WHITE } else { channel_color(row.ch) };
                    let stroke = if selected { stk(2.0, pal::ACCENT) } else { stk(1.0, pal::BG) };
                    let c = pos2(x, cy);
                    let s = 6.0;
                    match interp {
                        Interp::Linear => {
                            let pts = vec![c + vec2(0.0, -s), c + vec2(s, 0.0), c + vec2(0.0, s), c + vec2(-s, 0.0)];
                            p.add(Shape::convex_polygon(pts, fill, stroke));
                        }
                        Interp::Smooth => {
                            p.circle(c, s - 0.5, fill, stroke);
                        }
                        Interp::Stepped => {
                            let rr = Rect::from_center_size(c, vec2(s * 1.6, s * 1.6));
                            p.rect(rr, CornerRadius::ZERO, fill, stroke, StrokeKind::Middle);
                        }
                    }
                }
            }
            p.line_segment([pos2(x0 - 6.0, r.top()), pos2(x0 - 6.0, r.bottom())], stk(1.0, pal::BORDER));
            let ex = fx(length as f32);
            p.rect_filled(Rect::from_min_max(pos2(ex, r.top()), r.max), CornerRadius::ZERO, Color32::from_black_alpha(90));
            p.line_segment([pos2(ex, r.top()), pos2(ex, r.bottom())], stk(1.0, pal::TEXT_FAINT));
            if animate {
                let cx = fx(self.frame);
                p.line_segment([pos2(cx, r.top()), pos2(cx, r.bottom())], stk(2.0, pal::ANIM));
            }
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(egui::RichText::new(&self.status).size(12.0).color(pal::TEXT_DIM));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let name = self
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map_or("без имени".to_string(), |n| n.to_string_lossy().to_string());
                if self.is_dirty() {
                    ui.label(egui::RichText::new("не сохранено").size(12.0).color(pal::ACCENT));
                }
                ui.label(egui::RichText::new(name).size(12.0).color(pal::TEXT_FAINT));
                ui.label(
                    egui::RichText::new(format!("Кости {} · Картинки {}", self.project.bones.len(), self.project.images.len()))
                        .size(12.0)
                        .color(pal::TEXT_FAINT),
                );
            });
        });
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map_or("без имени".to_string(), |n| n.to_string_lossy().to_string());
        let title = format!("{}{} — Sustav", name, if self.is_dirty() { " *" } else { "" });
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn handle_close(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.is_dirty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.request_action(ctx, ProjectAction::Close);
        }
    }
}

/// Справка: быстрый старт, приёмы и горячие клавиши.
fn help_ui(ui: &mut egui::Ui) {
    theme::section(ui, "Быстрый старт");
    let steps = [
        ("Сетап", "инструмент «Кость» (B): нажмите и протяните. Новая кость — дочерняя выбранной."),
        ("Картинки", "импорт PNG; кнопкой ➡ назначьте картинку выбранной кости."),
        ("Анимация", "Tab, выберите кадр и двигайте кости — ключи ставятся сами."),
        ("Экспорт", "Файл ➡ Экспорт анимации в PNG: кадры и спрайт-лист."),
    ];
    for (n, (title, text)) in steps.iter().enumerate() {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(format!("{}", n + 1)).font(theme::semibold(13.0)).color(pal::ACCENT));
            ui.label(egui::RichText::new(*title).font(theme::semibold(13.0)).color(pal::TEXT));
            ui.label(egui::RichText::new(*text).size(12.5).color(pal::TEXT_DIM));
        });
    }
    ui.add_space(6.0);
    theme::section(ui, "Приёмы");
    let tricks = [
        (pal::CH_IMAGE, "Моргание и эмоции", "в анимации выберите другую картинку кости на кадре; есть «Быстро: моргание»."),
        (pal::CH_DEFORM, "Деформация (D)", "тяните картинку кистью: прикрыть глаз, повернуть голову. [ и ] — размер кисти."),
        (pal::CH_DEFORM, "Меш", "в сетапе у картинки: «Меш: гнётся по костям» — плавный изгиб по цепочке костей."),
        (pal::PHYS, "Физика", "в сетапе на верхней кости цепочки: плащ, волосы, хвост качаются и колышутся."),
        (pal::IK, "IK", "в сетапе на кисти или голени: «IK на 2 кости», дальше тяните цель."),
    ];
    for (c, title, text) in tricks {
        ui.horizontal_wrapped(|ui| {
            theme::swatch(ui, c);
            ui.label(egui::RichText::new(title).font(theme::semibold(13.0)).color(pal::TEXT));
            ui.label(egui::RichText::new(text).size(12.5).color(pal::TEXT_DIM));
        });
    }
    ui.add_space(6.0);
    theme::section(ui, "Клавиши");
    let keys: [(&[&str], &str); 14] = [
        (&["Tab"], "сетап / анимация"),
        (&["R", "T", "S"], "поворот, сдвиг, масштаб"),
        (&["B", "D"], "кость, деформация"),
        (&["Shift"], "шаг 15° при повороте"),
        (&["Пробел"], "пуск / пауза"),
        (&["⬅", "➡"], "кадр назад / вперёд"),
        (&["Home", "End"], "начало / конец"),
        (&["K"], "ключ на все каналы"),
        (&["Ctrl+C", "Ctrl+V"], "копировать / вставить ключи"),
        (&["Del"], "удалить ключи (кость в сетапе)"),
        (&["Ctrl+Z", "Ctrl+Y"], "отмена / повтор"),
        (&["F"], "вписать скелет в окно"),
        (&["Колесо"], "масштаб вида; ПКМ / СКМ — сдвиг"),
        (&["Ctrl+S"], "сохранить"),
    ];
    egui::Grid::new("help_keys").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        for (ks, desc) in keys {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for k in ks {
                    theme::key(ui, k);
                }
            });
            ui.label(egui::RichText::new(desc).size(12.5).color(pal::TEXT_DIM));
            ui.end_row();
        }
    });
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_close(ctx);
        let before = self.project.clone();
        let before_images = self.images.clone();
        self.history_skip = false;

        if self.pending_action.is_none() {
            self.hotkeys(ctx);
        }
        self.advance_playback(ctx);
        self.fix_state();

        let frame = |fill: Color32, x: i8, y: i8| egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(x, y));
        egui::TopBottomPanel::top("top").frame(frame(pal::PANEL, 10, 6)).show(ctx, |ui| self.top_bar(ui, ctx));
        egui::TopBottomPanel::bottom("status").frame(frame(pal::BG, 10, 3)).show(ctx, |ui| self.status_bar(ui));
        if self.mode == Mode::Animate || self.show_setup_timeline {
            egui::TopBottomPanel::bottom("timeline")
                .resizable(true)
                .default_height(250.0)
                .min_height(130.0)
                .frame(frame(pal::PANEL, 10, 8))
                .show(ctx, |ui| self.timeline(ui));
        }
        egui::SidePanel::left("left")
            .resizable(true)
            .default_width(230.0)
            .frame(frame(pal::PANEL, 10, 8))
            .show(ctx, |ui| self.left_panel(ui, ctx));
        let pose = self.pose();
        egui::SidePanel::right("right")
            .resizable(true)
            .default_width(300.0)
            .frame(frame(pal::PANEL, 12, 8))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.right_panel(ui, &pose));
            });
        if self.show_help {
            let mut open = true;
            egui::Window::new(egui::RichText::new("Справка").font(theme::semibold(15.0)))
                .open(&mut open)
                .default_width(420.0)
                .resizable(false)
                .collapsible(false)
                .anchor(Align2::RIGHT_TOP, vec2(-16.0, 56.0))
                .show(ctx, help_ui);
            self.show_help = open;
        }
        let pose = self.pose();
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| self.viewport(ui, &pose));

        self.fix_state();

        // История изменений (снимок до изменения; непрерывное перетаскивание — один шаг).
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        if !self.history_skip && self.project != before {
            if !self.change_in_progress {
                self.undo.push((before, before_images));
                if self.undo.len() > MAX_UNDO {
                    self.undo.remove(0);
                }
                self.redo.clear();
            }
            self.change_in_progress = pointer_down;
            ctx.request_repaint();
        } else if !pointer_down {
            self.change_in_progress = false;
        }

        self.discard_dialog(ctx);
        self.update_title(ctx);
        #[cfg(debug_assertions)]
        self.debug_screenshot(ctx);
    }
}

#[cfg(debug_assertions)]
impl App {
    /// Отладка: SPINE_SCREENSHOT=out.png сохраняет снимок окна и закрывает программу.
    fn debug_screenshot(&mut self, ctx: &egui::Context) {
        let Ok(out) = std::env::var("SPINE_SCREENSHOT") else { return };
        self.dbg_frames += 1;
        if self.dbg_frames == 2 && std::env::var("SPINE_MODE").is_ok_and(|m| m == "anim") {
            let env = |k: &str, d: usize| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
            self.set_mode(Mode::Animate);
            self.selected = self.project.bones.get(env("SPINE_SEL", 3)).map(|b| b.id);
            self.anim = env("SPINE_ANIM", 0);
            self.frame = env("SPINE_FRAME", 10) as f32;
            self.onion = std::env::var("SPINE_ONION").is_ok();
            if std::env::var("SPINE_TOOL").is_ok_and(|t| t == "deform") {
                self.tool = Tool::Deform;
            }
        }
        if self.dbg_frames == 30 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            let rgba = RgbaImage::from_raw(img.size[0] as u32, img.size[1] as u32, img.as_raw().to_vec());
            if let Some(rgba) = rgba {
                let _ = rgba.save(out);
            }
            std::process::exit(0);
        }
        ctx.request_repaint();
    }
}

fn stk(width: f32, color: Color32) -> Stroke {
    Stroke::new(width, color)
}


/// Кнопка-ромбик ключа: заполненный — ключ есть, контур — нет.
fn key_toggle(ui: &mut egui::Ui, filled: bool, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
    let color = if resp.hovered() { color.gamma_multiply(1.3) } else { color };
    let c = rect.center();
    let s = 6.0;
    let pts = vec![c + vec2(0.0, -s), c + vec2(s, 0.0), c + vec2(0.0, s), c + vec2(-s, 0.0)];
    if filled {
        ui.painter().add(Shape::convex_polygon(pts, color, stk(1.0, color)));
    } else {
        ui.painter().add(Shape::closed_line(pts, stk(1.5, color)));
    }
    resp
}

/// В Windows диалоги есть всегда; в Linux/WSL rfd использует xdg-desktop-portal или zenity.
fn dialogs_available() -> bool {
    #[cfg(windows)]
    {
        true
    }
    #[cfg(not(windows))]
    {
        static OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *OK.get_or_init(|| {
            let in_path = |name: &str| {
                std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
            };
            in_path("zenity")
                || ["/usr/libexec/xdg-desktop-portal", "/usr/lib/xdg-desktop-portal"].iter().any(|p| Path::new(p).exists())
        })
    }
}

