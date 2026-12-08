// Адаптер для PixiJS v8: каждая картинка скелета — MeshSimple, вершины обновляются каждый кадр.
//
//   import { Application, Assets } from 'pixi.js';
//   import { SustavPixi } from './sustav-pixi.js';
//
//   const hero = await SustavPixi.load('hero.json');
//   hero.position.set(400, 500);
//   hero.skeleton.setAnimation('ходьба');
//   app.stage.addChild(hero);
//   app.ticker.add((t) => hero.update(t.deltaMS / 1000));

import { Assets, Container, MeshSimple } from 'pixi.js';
import { Skeleton, SkeletonData } from './sustav.js';

export class SustavPixi extends Container {
  /**
   * @param {Skeleton} skeleton
   * @param {import('pixi.js').Texture} atlasTexture текстура атласа (целиком)
   */
  constructor(skeleton, atlasTexture) {
    super();
    this.skeleton = skeleton;
    this.atlasTexture = atlasTexture;
    this._meshes = new Map(); // слот → { mesh, count }
    this.sortableChildren = true;
    this.refresh();
  }

  /** Загрузка по адресу .json (атлас берётся из той же папки). */
  static async load(jsonUrl) {
    const json = await (await fetch(jsonUrl)).json();
    const atlasUrl = new URL(json.atlas.image, new URL(jsonUrl, location.href)).href;
    const texture = await Assets.load(atlasUrl);
    return new SustavPixi(new Skeleton(new SkeletonData(json)), texture);
  }

  /** Продвинуть анимацию на dt секунд и перерисовать. */
  update(dt) {
    this.skeleton.update(dt);
    this.refresh();
  }

  /** Перестроить сетки по текущей позе скелета. */
  refresh() {
    const items = this.skeleton.drawList();
    const seen = new Set();
    items.forEach((it, order) => {
      seen.add(it.slot);
      let entry = this._meshes.get(it.slot);
      if (entry && entry.count === it.vertices.length && entry.image !== it.image) {
        // Сменилась картинка (моргание, эмоция): та же сетка, другие UV в атласе.
        entry.mesh.geometry.uvs = it.uvs;
        entry.image = it.image;
      }
      if (!entry || entry.count !== it.vertices.length) {
        // Новая сетка (или сменилась плотность сетки).
        if (entry) entry.mesh.destroy();
        const mesh = new MeshSimple({
          texture: this.atlasTexture,
          vertices: it.vertices,
          uvs: it.uvs,
          indices: it.indices,
        });
        this.addChild(mesh);
        entry = { mesh, count: it.vertices.length, image: it.image };
        this._meshes.set(it.slot, entry);
      } else {
        entry.mesh.vertices = it.vertices;
      }
      entry.mesh.visible = true;
      entry.mesh.zIndex = order;
    });
    for (const [slot, entry] of this._meshes) {
      if (!seen.has(slot)) entry.mesh.visible = false;
    }
  }
}
