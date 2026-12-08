// Адаптер для Phaser 3: скелет рисуется в CanvasTexture, которая показывается обычной Image.
// Работает и с WebGL-, и с Canvas-рендерером Phaser.
//
//   preload() {
//     this.load.json('hero', 'hero.json');
//     this.load.image('hero-atlas', 'hero.png');
//   }
//   create() {
//     this.hero = new SustavPhaser(this, 400, 500, 'hero', 'hero-atlas');
//     this.hero.skeleton.setAnimation('ходьба');
//   }
//   update(time, delta) {
//     this.hero.update(delta / 1000);
//   }

import { Skeleton, SkeletonData, drawCanvas } from './sustav.js';

let counter = 0;

export class SustavPhaser {
  /**
   * @param {Phaser.Scene} scene
   * @param {number} x, y   где на сцене будет точка (0, 0) скелета
   * @param {string} jsonKey   ключ JSON в кэше (this.load.json)
   * @param {string} atlasKey  ключ картинки атласа (this.load.image)
   * @param {{ width?: number, height?: number, originX?: number, originY?: number }} [opts]
   *   размер холста и где в нём находится точка (0, 0) скелета (доли 0..1).
   *   По умолчанию холст подбирается по позе сетапа с запасом.
   */
  constructor(scene, x, y, jsonKey, atlasKey, opts = {}) {
    this.scene = scene;
    this.skeleton = new Skeleton(new SkeletonData(scene.cache.json.get(jsonKey)));
    this.atlas = scene.textures.get(atlasKey).getSourceImage();

    const b = this.skeleton.bounds(this.skeleton.setup);
    const margin = Math.max(b[2] - b[0], b[3] - b[1]) * 0.5 + 16;
    const minX = Math.floor(b[0] - margin), minY = Math.floor(b[1] - margin);
    const width = opts.width ?? Math.ceil(b[2] - b[0] + margin * 2);
    const height = opts.height ?? Math.ceil(b[3] - b[1] + margin * 2);
    this.originX = opts.originX ?? -minX / width;
    this.originY = opts.originY ?? -minY / height;

    this.textureKey = `sustav-${counter++}`;
    this.texture = scene.textures.createCanvas(this.textureKey, width, height);
    this.image = scene.add.image(x, y, this.textureKey).setOrigin(this.originX, this.originY);
    this.refresh();
  }

  /** Продвинуть анимацию на dt секунд и перерисовать. */
  update(dt) {
    this.skeleton.update(dt);
    this.refresh();
  }

  refresh() {
    const ctx = this.texture.getContext();
    const { width, height } = this.texture;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, width, height);
    ctx.translate(width * this.originX, height * this.originY);
    drawCanvas(ctx, this.skeleton, this.atlas);
    this.texture.refresh();
  }

  setPosition(x, y) {
    this.image.setPosition(x, y);
    return this;
  }

  destroy() {
    this.image.destroy();
    this.scene.textures.remove(this.textureKey);
  }
}
