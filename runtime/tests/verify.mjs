// Сверка JS-проигрывателя с редактором:
//   node runtime/tests/verify.mjs <папка> [имя=demo] [эталон=expected.json]
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { Skeleton, SkeletonData } from '../sustav.js';

const [dir, name = 'demo', exp = 'expected.json'] = process.argv.slice(2);
const json = JSON.parse(readFileSync(join(dir, `${name}.json`), 'utf8'));
const expected = JSON.parse(readFileSync(join(dir, exp), 'utf8'));
const skel = new Skeleton(new SkeletonData(json));

let worst = 0, worstAt = '', fails = 0;
for (const c of expected) {
  const items = skel.drawList(skel.poseAt(c.anim, c.frame));
  if (items.length !== c.items.length) {
    console.log(`✗ ${c.anim} @${c.frame}: картинок ${items.length}, ожидалось ${c.items.length}`);
    fails++;
    continue;
  }
  c.items.forEach((e, i) => {
    const got = items[i];
    if (got.name !== e.bone || got.vertices.length !== e.verts.length) {
      console.log(`✗ ${c.anim} @${c.frame}: слот ${i} ${got.name} vs ${e.bone}`);
      fails++;
      return;
    }
    for (let k = 0; k < e.verts.length; k++) {
      const d = Math.abs(got.vertices[k] - e.verts[k]);
      if (d > worst) {
        worst = d;
        worstAt = `${c.anim} @${c.frame} ${e.bone} v${k >> 1}`;
      }
    }
  });
}
console.log(`Случаев: ${expected.length}, макс. расхождение: ${worst.toFixed(4)} px (${worstAt})`);
// Реальное время: 10 секунд по 1/60 для каждой анимации — без NaN и с разумными габаритами.
for (const anim of skel.data.animationNames) {
  skel.setAnimation(anim, true);
  const t0 = performance.now();
  for (let i = 0; i < 600; i++) skel.update(1 / 60);
  const ms = (performance.now() - t0) / 600;
  const b = skel.bounds();
  const ok = b.every(Number.isFinite) && b[2] - b[0] < 5000;
  console.log(`${ok ? '✓' : '✗'} update() «${anim}»: ${ms.toFixed(3)} мс/кадр, габариты ${b.map((v) => v.toFixed(0)).join(' ')}`);
  if (!ok) fails++;
}

if (fails || worst > 0.5) {
  console.log('ПРОВАЛ');
  process.exit(1);
}
console.log('OK');
