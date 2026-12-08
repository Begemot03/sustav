// Sustav — проигрыватель скелетной анимации (формат "sustav-runtime", версия 1).
// Без зависимостей: ES-модуль для браузера и Node. Повторяет расчёт позы редактора:
// кости, ключи (линейная/плавная/ступенька), смена картинок, IK, меши со скиннингом,
// деформации меша и физика (пружинящие цепочки).
//
//   import { SkeletonData, Skeleton, drawCanvas } from './sustav.js';
//   const data = new SkeletonData(json);          // json — содержимое экспортированного .json
//   const skel = new Skeleton(data);
//   skel.setAnimation('ходьба', true);
//   // каждый кадр:
//   skel.update(dtSeconds);
//   drawCanvas(ctx, skel, atlasImage);            // или адаптер Pixi / Phaser

export const FORMAT = 'sustav-runtime';
/** Прежнее имя формата (экспорт до переименования приложения) — тоже читается. */
export function isSkeletonFormat(format) {
  return format === 'sustav-runtime' || format === 'spine-animator-runtime';
}
export const VERSION = 1;

const LINEAR = 0, SMOOTH = 1, STEPPED = 2;
const DEG = Math.PI / 180;
const TAU = Math.PI * 2;

// ---------------------------------------------------------------------------
// Математика: аффинная матрица [a, b, c, d, tx, ty]; x' = a*x + c*y + tx, y' = b*x + d*y + ty
// ---------------------------------------------------------------------------

const IDENTITY = [1, 0, 0, 1, 0, 0];

function trs(x, y, rotDeg, sx, sy) {
  const s = Math.sin(rotDeg * DEG), c = Math.cos(rotDeg * DEG);
  return [c * sx, s * sx, -s * sy, c * sy, x, y];
}

function mul(m, o) {
  return [
    m[0] * o[0] + m[2] * o[1],
    m[1] * o[0] + m[3] * o[1],
    m[0] * o[2] + m[2] * o[3],
    m[1] * o[2] + m[3] * o[3],
    m[0] * o[4] + m[2] * o[5] + m[4],
    m[1] * o[4] + m[3] * o[5] + m[5],
  ];
}

function apply(m, x, y) {
  return [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];
}

function inverse(m) {
  const det = m[0] * m[3] - m[1] * m[2];
  if (Math.abs(det) < 1e-12) return IDENTITY;
  const ia = m[3] / det, ib = -m[1] / det, ic = -m[2] / det, id = m[0] / det;
  return [ia, ib, ic, id, -(ia * m[4] + ic * m[5]), -(ib * m[4] + id * m[5])];
}

/** Угол (градусы) мирового вектора (vx, vy) в локальных координатах матрицы m. */
function angleIn(m, vx, vy) {
  const inv = inverse(m);
  return Math.atan2(inv[1] * vx + inv[3] * vy, inv[0] * vx + inv[2] * vy) / DEG;
}

function wrapDeg(d) {
  return ((((d + 180) % 360) + 360) % 360) - 180;
}

function dist(ax, ay, bx, by) {
  return Math.hypot(ax - bx, ay - by);
}

function distToSegment(px, py, ax, ay, bx, by) {
  const dx = bx - ax, dy = by - ay;
  const l2 = dx * dx + dy * dy;
  if (l2 < 1e-9) return dist(px, py, ax, ay);
  const t = Math.min(1, Math.max(0, ((px - ax) * dx + (py - ay) * dy) / l2));
  return dist(px, py, ax + dx * t, ay + dy * t);
}

function ease(u, interp) {
  return interp === SMOOTH ? u * u * (3 - 2 * u) : u;
}

/** Ищет пару ключей вокруг t. keys отсортированы по кадру (k.f). */
function span(keys, t) {
  const n = keys.length;
  if (t <= keys[0].f) return [keys[0], null, 0];
  if (t >= keys[n - 1].f) return [keys[n - 1], null, 0];
  let lo = 0, hi = n - 1;
  while (hi - lo > 1) {
    const mid = (lo + hi) >> 1;
    if (keys[mid].f <= t) lo = mid; else hi = mid;
  }
  const k0 = keys[lo], k1 = keys[lo + 1];
  return [k0, k1, (t - k0.f) / (k1.f - k0.f)];
}

function sampleVec(keys, t) {
  const [k0, k1, u0] = span(keys, t);
  if (!k1 || k0.i === STEPPED) return k0.v;
  const u = ease(u0, k0.i);
  return [k0.v[0] + (k1.v[0] - k0.v[0]) * u, k0.v[1] + (k1.v[1] - k0.v[1]) * u];
}

function sampleDeform(keys, t) {
  const [k0, k1, u0] = span(keys, t);
  if (!k1 || k0.i === STEPPED || k0.v.length !== k1.v.length) return k0.v;
  const u = ease(u0, k0.i);
  const out = new Float64Array(k0.v.length);
  for (let i = 0; i < out.length; i++) out[i] = k0.v[i] + (k1.v[i] - k0.v[i]) * u;
  return out;
}

// ---------------------------------------------------------------------------
// Данные
// ---------------------------------------------------------------------------

export class SkeletonData {
  constructor(json) {
    if (!isSkeletonFormat(json.format)) {
      throw new Error(`Неизвестный формат: ${json.format}`);
    }
    if (json.version > VERSION) throw new Error(`Версия ${json.version} новее проигрывателя (${VERSION})`);
    this.atlas = json.atlas;
    this.images = json.images;
    this.bones = json.bones;
    this.slots = json.slots;
    this.ik = json.ik || [];
    this.physics = (json.physics || []).map((c) => ({ ...c, bones: this._subtree(c.bone) }));
    this.animations = new Map();
    for (const a of json.animations) {
      const tracks = a.tracks.map((t) => ({
        bone: t.bone,
        rotate: t.rotate && t.rotate.map(([f, v, i]) => ({ f, v: [v, 0], i })),
        translate: t.translate && t.translate.map(([f, x, y, i]) => ({ f, v: [x, y], i })),
        scale: t.scale && t.scale.map(([f, x, y, i]) => ({ f, v: [x, y], i })),
        image: t.image && t.image.map(([f, img]) => ({ f, v: [img, 0], i: STEPPED })),
        deform: t.deform && t.deform.map(([f, i, v]) => ({ f, v, i })),
      }));
      this.animations.set(a.name, { name: a.name, fps: a.fps, length: a.length, tracks });
    }
  }

  /** Кость и все её потомки (кости идут в порядке иерархии). */
  _subtree(root) {
    const inside = new Set([root]);
    const out = [root];
    for (let i = root + 1; i < this.bones.length; i++) {
      if (inside.has(this.bones[i].parent)) {
        inside.add(i);
        out.push(i);
      }
    }
    return out;
  }

  get animationNames() {
    return [...this.animations.keys()];
  }
}

// ---------------------------------------------------------------------------
// Поза
// ---------------------------------------------------------------------------

class Pose {
  constructor(n) {
    this.local = new Array(n);
    this.world = new Array(n);
    this.image = new Map(); // кость → индекс картинки (-1 — скрыта)
    this.deform = new Map(); // кость → смещения вершин (плоский массив)
  }
}

export class Skeleton {
  constructor(data) {
    this.data = data;
    this.animation = null;
    this.loop = true;
    this.timeScale = 1;
    this.time = 0; // секунды
    this.frame = 0;
    this.finished = false;
    this.x = 0;
    this.y = 0;
    this._phys = new Map(); // кость → {px, py, qx, qy} (конец кости и прошлое положение)
    this._physAcc = 0;
    this._physTime = 0;
    this._weights = new Map();
    this.setup = this.computeStatic(null, 0);
    this.pose = this.setup;
  }

  /** Запускает анимацию по имени. Физика не сбрасывается — переход остаётся плавным. */
  setAnimation(name, loop = true) {
    const a = this.data.animations.get(name);
    if (!a) throw new Error(`Нет анимации «${name}»`);
    this.animation = a;
    this.loop = loop;
    this.time = 0;
    this.frame = 0;
    this.finished = false;
    this.pose = this._withPhysics(this.computeStatic(a, 0), false);
  }

  /** Продвигает время на dt секунд и пересчитывает позу. */
  update(dt) {
    const a = this.animation;
    if (!a) return;
    dt *= this.timeScale;
    this.time += dt;
    let f = this.time * a.fps;
    if (this.loop) {
      f %= a.length;
    } else if (f >= a.length) {
      f = a.length;
      this.finished = true;
    }
    this.frame = f;
    // Физика: фиксированный шаг 1/fps, как в редакторе.
    if (this.data.physics.length) {
      this._physAcc += dt;
      const step = 1 / a.fps;
      let n = 0;
      while (this._physAcc >= step && n < 8) {
        this._physAcc -= step;
        this._physTime += 1;
        this._stepPhysics(this.computeStatic(a, f), true);
        n++;
      }
      if (this._physAcc >= step) this._physAcc = 0; // сильное отставание — не догоняем
    }
    this.pose = this._withPhysics(this.computeStatic(a, f), false);
  }

  /** Поза по ключам + IK (без физики) в кадре `frame`. */
  computeStatic(anim, frame) {
    const bones = this.data.bones;
    const pose = new Pose(bones.length);
    for (let i = 0; i < bones.length; i++) {
      const b = bones[i];
      pose.local[i] = { x: b.x, y: b.y, rotation: b.rotation, scaleX: b.scaleX, scaleY: b.scaleY };
    }
    if (anim) {
      for (const t of anim.tracks) {
        const l = pose.local[t.bone];
        if (t.rotate) l.rotation = sampleVec(t.rotate, frame)[0];
        if (t.translate) [l.x, l.y] = sampleVec(t.translate, frame);
        if (t.scale) [l.scaleX, l.scaleY] = sampleVec(t.scale, frame);
        if (t.image) pose.image.set(t.bone, sampleVec(t.image, frame)[0]);
        if (t.deform) pose.deform.set(t.bone, sampleDeform(t.deform, frame));
      }
    }
    this._computeWorld(pose);
    this._applyIk(pose);
    return pose;
  }

  _computeWorld(pose) {
    const bones = this.data.bones;
    for (let i = 0; i < bones.length; i++) {
      const l = pose.local[i];
      const m = trs(l.x, l.y, l.rotation, l.scaleX, l.scaleY);
      const p = bones[i].parent;
      pose.world[i] = p >= 0 ? mul(pose.world[p], m) : m;
    }
  }

  _parentWorld(pose, i) {
    const p = this.data.bones[i].parent;
    return p >= 0 ? pose.world[p] : IDENTITY;
  }

  _aim(pose, i, angleInParent, mix) {
    const l = pose.local[i];
    l.rotation += wrapDeg(angleInParent - l.rotation) * mix;
    this._computeWorld(pose);
  }

  _applyIk(pose) {
    for (const c of this.data.ik) {
      const mix = Math.min(1, Math.max(0, c.mix));
      if (mix <= 0) continue;
      const [tx, ty] = apply(pose.world[c.target], 0, 0);
      if (c.bones.length === 1) this._solveOne(pose, c.bones[0], tx, ty, mix);
      else if (c.bones.length === 2 && this.data.bones[c.bones[1]].parent === c.bones[0]) {
        this._solveTwo(pose, c.bones[0], c.bones[1], tx, ty, mix, c.bendPositive);
      }
    }
  }

  _solveOne(pose, a, tx, ty, mix) {
    const l = pose.local[a];
    const [px, py] = apply(inverse(this._parentWorld(pose, a)), tx, ty);
    if (Math.abs(px - l.x) + Math.abs(py - l.y) < 1e-4) return;
    this._aim(pose, a, Math.atan2(py - l.y, px - l.x) / DEG, mix);
  }

  _solveTwo(pose, a, b, tx, ty, mix, bend) {
    const la = pose.local[a], lb = pose.local[b];
    const lenB = this.data.bones[b].length;
    const [ax, ay] = apply(pose.world[a], 0, 0);
    const [bx, by] = apply(pose.world[b], 0, 0);
    const [cx, cy] = apply(pose.world[b], lenB, 0);
    const l1 = dist(ax, ay, bx, by), l2 = dist(bx, by, cx, cy);
    if (l1 < 1e-3 || l2 < 1e-3) {
      this._solveOne(pose, a, tx, ty, mix);
      return;
    }
    const d = Math.max(dist(ax, ay, tx, ty), 1e-4);
    const cos = Math.min(1, Math.max(-1, (l1 * l1 + d * d - l2 * l2) / (2 * l1 * d)));
    const theta = Math.atan2(ty - ay, tx - ax) + (bend ? Math.acos(cos) : -Math.acos(cos));
    const offset = Math.atan2(lb.y * la.scaleY, lb.x * la.scaleX) / DEG;
    const angA = angleIn(this._parentWorld(pose, a), Math.cos(theta), Math.sin(theta)) - offset;
    this._aim(pose, a, angA, mix);
    const [nbx, nby] = apply(pose.world[b], 0, 0);
    this._aim(pose, b, angleIn(pose.world[a], tx - nbx, ty - nby), mix);
  }

  // --- Физика ---

  /** Один шаг физики (advance=true) или только применение текущего состояния к позе. */
  _stepPhysics(pose, advance, time = this._physTime) {
    const anim = this.animation;
    const len = anim ? anim.length : 1;
    const fps = anim ? anim.fps : 30;
    const dt = 1 / fps;
    const seconds = len * dt;
    const k1 = Math.max(1, Math.round(seconds * 0.37));
    const k2 = Math.max(k1 + 1, Math.round(seconds * 0.9));
    const phase = (TAU * time) / len;
    for (const c of this.data.physics) {
      if (c.mix <= 0) continue;
      const wave = 0.6 * Math.sin(phase * k1) + 0.4 * Math.sin(phase * k2 + 1.3);
      const gust = 1 + Math.min(1, Math.max(0, c.gust)) * wave;
      const fx = c.wind * gust * dt * dt, fy = c.gravity * dt * dt;
      const stiff = Math.min(1, Math.max(0, c.stiffness)), damp = Math.min(1, Math.max(0, c.damping));
      const mix = Math.min(1, Math.max(0, c.mix));
      for (const b of c.bones) {
        const lenB = this.data.bones[b].length;
        if (lenB < 1e-3) continue;
        const w = pose.world[b];
        const [ox, oy] = apply(w, 0, 0);
        const [tx, ty] = apply(w, lenB, 0);
        const realLen = dist(ox, oy, tx, ty);
        let s = this._phys.get(b);
        if (!s) {
          s = { px: tx, py: ty, qx: tx, qy: ty };
          this._phys.set(b, s);
        }
        let nx, ny;
        if (advance) {
          nx = s.px + (s.px - s.qx) * (1 - damp) + fx;
          ny = s.py + (s.py - s.qy) * (1 - damp) + fy;
          nx += (tx - nx) * stiff;
          ny += (ty - ny) * stiff;
        } else {
          nx = s.px;
          ny = s.py;
        }
        const dx = nx - ox, dy = ny - oy;
        const l = Math.hypot(dx, dy);
        if (advance) {
          const fxp = l > 1e-4 ? ox + (dx / l) * realLen : tx;
          const fyp = l > 1e-4 ? oy + (dy / l) * realLen : ty;
          s.qx = s.px;
          s.qy = s.py;
          s.px = fxp;
          s.py = fyp;
        }
        if (l > 1e-4) this._aim(pose, b, angleIn(this._parentWorld(pose, b), dx, dy), mix);
      }
    }
    return pose;
  }

  _withPhysics(pose, advance) {
    return this.data.physics.length ? this._stepPhysics(pose, advance) : pose;
  }

  /**
   * Детерминированная поза кадра — ровно как в редакторе и при экспорте PNG
   * (физика считается с «разгона»). Удобно для превью конкретного кадра и тестов.
   */
  poseAt(name, frame) {
    const a = this.data.animations.get(name);
    if (!a) throw new Error(`Нет анимации «${name}»`);
    if (!this.data.physics.length) return this.computeStatic(a, frame);
    const saved = [this.animation, this._phys];
    this.animation = a;
    this._phys = new Map();
    const warmup = Math.max(2 * a.length, 4 * a.fps);
    const steps = Math.max(0, Math.floor(frame)) + warmup;
    const t0 = frame - steps;
    let pose = null;
    for (let k = 0; k <= steps; k++) {
      const t = t0 + k;
      const ta = t < 0 ? ((t % a.length) + a.length) % a.length : t;
      pose = this._stepPhysics(this.computeStatic(a, ta), true, t);
    }
    [this.animation, this._phys] = saved;
    return pose;
  }

  // --- Геометрия для отрисовки ---

  _meshWeights(slotIndex, slot, imageIndex, w, h, cols, rows) {
    const key = `${slotIndex}:${imageIndex}`;
    let cached = this._weights.get(key);
    if (cached) return cached;
    const setup = this.setup;
    const o = slot.offset;
    const spriteSetup = mul(setup.world[slot.bone], trs(o.x, o.y, o.rotation, o.scaleX, o.scaleY));
    const bones = slot.mesh.bones;
    const segs = bones.map((b) => {
      const sw = setup.world[b];
      return [...apply(sw, 0, 0), ...apply(sw, this.data.bones[b].length, 0)];
    });
    const n = (cols + 1) * (rows + 1);
    const weights = new Float64Array(n * bones.length);
    let v = 0;
    for (let r = 0; r <= rows; r++) {
      for (let c = 0; c <= cols; c++, v++) {
        const [bx, by] = apply(spriteSetup, (c / cols - 0.5) * w, (r / rows - 0.5) * h);
        let total = 0;
        for (let j = 0; j < bones.length; j++) {
          const s = segs[j];
          const wt = 1 / Math.pow(distToSegment(bx, by, s[0], s[1], s[2], s[3]) + 1, 2);
          weights[v * bones.length + j] = wt;
          total += wt;
        }
        for (let j = 0; j < bones.length; j++) weights[v * bones.length + j] /= total;
      }
    }
    cached = { spriteSetup, weights, invSetup: bones.map((b) => inverse(setup.world[b])) };
    this._weights.set(key, cached);
    return cached;
  }

  /**
   * Список треугольных сеток для отрисовки (в порядке отрисовки, снизу вверх).
   * vertices — мировые координаты (+ this.x/this.y), uvs — координаты в атласе 0..1.
   */
  drawList(pose = this.pose) {
    const { slots, images, atlas } = this.data;
    const out = [];
    for (let si = 0; si < slots.length; si++) {
      const slot = slots[si];
      const img = pose.image.has(slot.bone) ? pose.image.get(slot.bone) : slot.image;
      const region = img >= 0 ? images[img] : null;
      if (!region) continue;
      const mesh = slot.mesh;
      const cols = mesh ? Math.min(64, Math.max(1, mesh.cols)) : 1;
      const rows = mesh ? Math.min(64, Math.max(1, mesh.rows)) : 1;
      const n = (cols + 1) * (rows + 1);
      const { w, h } = region;
      const deform = pose.deform.get(slot.bone);
      const def = deform && deform.length === n * 2 ? deform : null;

      const vertices = new Float32Array(n * 2);
      const uvs = new Float32Array(n * 2);
      const skinned = mesh && mesh.bones.length > 0;
      const skin = skinned && this._meshWeights(si, slot, img, w, h, cols, rows);
      const mats = skinned && mesh.bones.map((b, j) => mul(pose.world[b], skin.invSetup[j]));
      const o = slot.offset;
      const rigid = !skinned && mul(pose.world[slot.bone], trs(o.x, o.y, o.rotation, o.scaleX, o.scaleY));

      let v = 0;
      for (let r = 0; r <= rows; r++) {
        for (let c = 0; c <= cols; c++, v++) {
          const u = c / cols, t = r / rows;
          uvs[v * 2] = (region.x + u * w) / atlas.width;
          uvs[v * 2 + 1] = (region.y + t * h) / atlas.height;
          let lx = (u - 0.5) * w, ly = (t - 0.5) * h;
          if (def) {
            lx += def[v * 2];
            ly += def[v * 2 + 1];
          }
          let x = 0, y = 0;
          if (skinned) {
            const [sx, sy] = apply(skin.spriteSetup, lx, ly);
            for (let j = 0; j < mats.length; j++) {
              const wt = skin.weights[v * mats.length + j];
              const [px, py] = apply(mats[j], sx, sy);
              x += px * wt;
              y += py * wt;
            }
          } else {
            [x, y] = apply(rigid, lx, ly);
          }
          vertices[v * 2] = x + this.x;
          vertices[v * 2 + 1] = y + this.y;
        }
      }
      const indices = new Uint32Array(cols * rows * 6);
      let k = 0;
      for (let r = 0; r < rows; r++) {
        for (let c = 0; c < cols; c++) {
          const i0 = r * (cols + 1) + c, i1 = i0 + 1, i2 = i0 + cols + 1, i3 = i2 + 1;
          indices.set([i0, i1, i3, i0, i3, i2], k);
          k += 6;
        }
      }
      out.push({ slot: si, name: slot.name, image: img, region, cols, rows, vertices, uvs, indices });
    }
    return out;
  }

  /** Габариты текущей позы: [minX, minY, maxX, maxY]. */
  bounds(pose = this.pose) {
    const b = [Infinity, Infinity, -Infinity, -Infinity];
    for (const it of this.drawList(pose)) {
      for (let i = 0; i < it.vertices.length; i += 2) {
        b[0] = Math.min(b[0], it.vertices[i]);
        b[1] = Math.min(b[1], it.vertices[i + 1]);
        b[2] = Math.max(b[2], it.vertices[i]);
        b[3] = Math.max(b[3], it.vertices[i + 1]);
      }
    }
    return b;
  }
}

// ---------------------------------------------------------------------------
// Отрисовка в Canvas 2D (без движка; используется и адаптером Phaser)
// ---------------------------------------------------------------------------

/**
 * Рисует скелет в 2D-контекст. Координаты скелета — в текущей трансформации ctx.
 * atlasImage — загруженная картинка атласа (HTMLImageElement / ImageBitmap / canvas).
 */
export function drawCanvas(ctx, skeleton, atlasImage, items = skeleton.drawList()) {
  const W = skeleton.data.atlas.width, H = skeleton.data.atlas.height;
  for (const it of items) {
    const { vertices: v, uvs: uv, region: r } = it;
    if (it.cols === 1 && it.rows === 1) {
      // Прямоугольник без деформации переносится одной аффинной матрицей.
      const a = (v[2] - v[0]) / r.w, b = (v[3] - v[1]) / r.w;
      const c = (v[4] - v[0]) / r.h, d = (v[5] - v[1]) / r.h;
      const def = v[6] - v[2] - v[4] + v[0], dfy = v[7] - v[3] - v[5] + v[1];
      if (Math.abs(def) + Math.abs(dfy) < 0.01) {
        ctx.save();
        ctx.transform(a, b, c, d, v[0], v[1]);
        ctx.drawImage(atlasImage, r.x, r.y, r.w, r.h, 0, 0, r.w, r.h);
        ctx.restore();
        continue;
      }
    }
    const idx = it.indices;
    for (let k = 0; k < idx.length; k += 3) {
      drawTriangle(ctx, atlasImage, W, H, v, uv, idx[k], idx[k + 1], idx[k + 2]);
    }
  }
}

function drawTriangle(ctx, img, W, H, v, uv, i0, i1, i2) {
  const x0 = v[i0 * 2], y0 = v[i0 * 2 + 1], x1 = v[i1 * 2], y1 = v[i1 * 2 + 1], x2 = v[i2 * 2], y2 = v[i2 * 2 + 1];
  const u0 = uv[i0 * 2] * W, w0 = uv[i0 * 2 + 1] * H;
  const u1 = uv[i1 * 2] * W, w1 = uv[i1 * 2 + 1] * H;
  const u2 = uv[i2 * 2] * W, w2 = uv[i2 * 2 + 1] * H;
  const det = (u1 - u0) * (w2 - w0) - (u2 - u0) * (w1 - w0);
  if (Math.abs(det) < 1e-9) return;
  // Матрица, переводящая координаты атласа в экранные для этого треугольника.
  const a = ((x1 - x0) * (w2 - w0) - (x2 - x0) * (w1 - w0)) / det;
  const b = ((y1 - y0) * (w2 - w0) - (y2 - y0) * (w1 - w0)) / det;
  const c = ((x2 - x0) * (u1 - u0) - (x1 - x0) * (u2 - u0)) / det;
  const d = ((y2 - y0) * (u1 - u0) - (y1 - y0) * (u2 - u0)) / det;
  const e = x0 - a * u0 - c * w0;
  const f = y0 - b * u0 - d * w0;
  // Клип чуть расширен от центра, чтобы между треугольниками не было щелей.
  const cx = (x0 + x1 + x2) / 3, cy = (y0 + y1 + y2) / 3;
  const grow = (x, y) => {
    const dx = x - cx, dy = y - cy, l = Math.hypot(dx, dy) || 1;
    return [x + (dx / l) * 0.6, y + (dy / l) * 0.6];
  };
  const [p0x, p0y] = grow(x0, y0), [p1x, p1y] = grow(x1, y1), [p2x, p2y] = grow(x2, y2);
  ctx.save();
  ctx.beginPath();
  ctx.moveTo(p0x, p0y);
  ctx.lineTo(p1x, p1y);
  ctx.lineTo(p2x, p2y);
  ctx.closePath();
  ctx.clip();
  ctx.transform(a, b, c, d, e, f);
  ctx.drawImage(img, 0, 0);
  ctx.restore();
}

/** Загрузка в браузере: JSON + атлас. Возвращает { data, atlas (HTMLImageElement) }. */
export async function loadSkeleton(jsonUrl) {
  const json = await (await fetch(jsonUrl)).json();
  const data = new SkeletonData(json);
  const atlas = new Image();
  atlas.src = new URL(json.atlas.image, new URL(jsonUrl, location.href)).href;
  await atlas.decode();
  return { data, atlas };
}
