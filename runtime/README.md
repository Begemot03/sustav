# Проигрыватель Sustav для веба

Экспорт из редактора («Файл → Экспорт для игры (JSON + атлас)…») создаёт в выбранной папке:

| Файл | Что это |
|---|---|
| `<имя>.json` | Скелет: кости, картинки, ключи, IK, меши, деформации, физика (обычно десятки КБ) |
| `<имя>.png` | Атлас: все картинки персонажа в одной текстуре |
| `sustav.js` | Проигрыватель без зависимостей (ES-модуль) + отрисовка в Canvas 2D |
| `sustav-pixi.js` | Адаптер для PixiJS v8 |
| `sustav-phaser.js` | Адаптер для Phaser 3 |
| `preview.html`, `example-pixi.html`, `example-phaser.html` | Готовые примеры |

Вместо десятков PNG-кадров получается один JSON и один атлас. Анимация плавная при любом FPS,
а физика (плащ, волосы) реагирует в реальном времени.

## Быстрая проверка

Браузер не загружает файлы по `file://`, поэтому нужен любой локальный сервер:

```bash
cd папка_экспорта
python3 -m http.server 8000
```

Затем откройте `http://localhost:8000/preview.html` (или `example-pixi.html`, `example-phaser.html`).

## PixiJS v8

```js
import { Application } from 'pixi.js';
import { SustavPixi } from './sustav-pixi.js';

const app = new Application();
await app.init({ resizeTo: window });
document.body.appendChild(app.canvas);

const hero = await SustavPixi.load('hero.json'); // атлас подтянется сам
hero.position.set(400, 500);       // точка (0, 0) скелета
hero.scale.set(0.5);               // это обычный Container: масштаб, поворот, alpha…
hero.skeleton.setAnimation('ходьба', true);
app.stage.addChild(hero);
app.ticker.add((t) => hero.update(t.deltaMS / 1000));
```

Каждая картинка скелета — `MeshSimple` на общей текстуре атласа: всё рисуется на GPU,
меши и деформации работают «как есть».

## Phaser 3

```js
import { SustavPhaser } from './sustav-phaser.js';

class Game extends Phaser.Scene {
  preload() {
    this.load.json('hero', 'hero.json');
    this.load.image('hero-atlas', 'hero.png');
  }
  create() {
    this.hero = new SustavPhaser(this, 400, 500, 'hero', 'hero-atlas');
    this.hero.skeleton.setAnimation('ходьба');
    // this.hero.image — обычный Phaser Image (глубина, масштаб, физика Arcade…)
  }
  update(time, delta) {
    this.hero.update(delta / 1000);
  }
}
```

Скелет рисуется в `CanvasTexture`, которая показывается как обычная `Image`. Работает
с WebGL- и Canvas-рендерером. Для десятков персонажей на экране удобнее Pixi
(там отрисовка идёт сразу на GPU).

## Без движка (Canvas 2D)

```js
import { Skeleton, drawCanvas, loadSkeleton } from './sustav.js';

const { data, atlas } = await loadSkeleton('hero.json');
const hero = new Skeleton(data);
hero.setAnimation('привет');

function frame(dt) {
  hero.update(dt);
  ctx.setTransform(1, 0, 0, 1, 400, 500); // где стоит персонаж
  drawCanvas(ctx, hero, atlas);
}
```

## API `Skeleton`

| | |
|---|---|
| `setAnimation(name, loop = true)` | запустить анимацию (физика продолжается плавно) |
| `update(dt)` | продвинуть время на `dt` секунд |
| `timeScale` | скорость (1 — обычная) |
| `finished` | `true`, когда анимация без цикла дошла до конца |
| `frame`, `time` | текущий кадр и время |
| `x`, `y` | смещение всех вершин (для Canvas 2D) |
| `drawList()` | треугольные сетки текущей позы: `vertices`, `uvs`, `indices`, `region`… |
| `bounds()` | габариты текущей позы `[minX, minY, maxX, maxY]` |
| `poseAt(name, frame)` | поза кадра ровно как в редакторе (физика с «разгоном»); `drawList(pose)` |
| `data.animationNames` | список анимаций |

## Формат `<имя>.json` (версия 1)

Ось Y направлена вниз, углы в градусах (положительные — по часовой стрелке), единицы — пиксели.
Все ссылки — индексы в массивах. Кости идут в порядке иерархии: родитель всегда раньше потомка.

```jsonc
{
  "format": "sustav-runtime", "version": 1,   // старое "spine-animator-runtime" тоже читается
  "atlas":  { "image": "hero.png", "width": 256, "height": 185 },
  "images": [ { "name": "head", "x": 2, "y": 2, "w": 60, "h": 60 } ],   // регионы атласа
  "bones":  [ { "name": "root", "parent": -1, "length": 0,
                "x": 0, "y": 0, "rotation": 0, "scaleX": 1, "scaleY": 1 } ],
  // Картинки костей в порядке отрисовки (снизу вверх)
  "slots":  [ { "name": "голова", "bone": 2, "image": 0, "z": 2,
                "offset": { "x": 25, "y": 0, "rotation": 90, "scaleX": 1, "scaleY": 1 },
                "mesh": { "cols": 12, "rows": 12, "bones": [2] } } ],         // или null
  "ik":      [ { "bones": [7, 8], "target": 14, "mix": 1, "bendPositive": true } ],
  "physics": [ { "bone": 11, "stiffness": 0.08, "damping": 0.08, "gravity": 500,
                 "wind": -400, "gust": 0.8, "mix": 1 } ],
  "animations": [ {
    "name": "ходьба", "fps": 30, "length": 30,
    "tracks": [ {
      "bone": 2,
      "rotate":    [ [кадр, угол, интерп] ],
      "translate": [ [кадр, x, y, интерп] ],
      "scale":     [ [кадр, x, y, интерп] ],
      "image":     [ [кадр, индекс_картинки | -1] ],          // смена картинки (всегда ступенькой)
      "deform":    [ [кадр, интерп, [dx0, dy0, dx1, dy1, …]] ] // смещения вершин меша
    } ]
  } ]
}
```

Интерполяция: `0` — линейная, `1` — плавная (smoothstep), `2` — ступенька. До первого ключа
действует первый ключ, после последнего — последний. Если у канала нет ключей, берётся поза сетапа.

**Поза:** локальная трансформация кости — `T(x, y) · R(rotation) · S(scaleX, scaleY)`, мировая —
`мир(родителя) · локальная`. Затем применяются IK (по порядку), затем физика.

**Картинка/меш:** сетка `(cols+1)×(rows+1)` вершин по прямоугольнику картинки (центр в нуле),
плюс смещения деформации. Без `mesh.bones` сетка жёстко следует за костью: `мир(кости) · offset`.
С `mesh.bones` каждая вершина смешивается по костям с весами `1 / (d + 1)²`, где `d` — расстояние
до отрезка кости в позе сетапа (линейный скиннинг). Точный алгоритм — в `sustav.js`.

## Проверка проигрывателя

Проигрыватель сверяется с редактором вершина в вершину:

```bash
RUNTIME_OUT=/tmp/rt cargo test --release -- --ignored runtime_fixture
node runtime/tests/verify.mjs /tmp/rt
node runtime/tests/verify.mjs /tmp/rt demo_ik expected_ik.json
```
