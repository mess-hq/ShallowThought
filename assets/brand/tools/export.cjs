const { createHash } = require('node:crypto');
// Offline only. Run from assets/brand.
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const { mkdirSync, readdirSync, readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');

const ids = ['idle', 'investigating', 'reviewing', 'concluded', 'inconclusive'];
const { corners, checkPose } = require('./regression.cjs');
const { portrait, poses } = require('../source/character.cjs');
const { size } = require('./pixels.cjs');

function magick(...args) {
  return execFileSync('magick', args, { maxBuffer: 2 ** 21 });
}

function png(scene) {
  return execFileSync('magick', ['-size', size + 'x' + size, '-depth', '8', 'rgba:-',
    '-scale', '512x512', '-strip', '-define', 'png:exclude-chunks=all', 'PNG32:-'],
    { input: scene.rgba() });
}

function exportPoses(dir) {
  mkdirSync(dir, { recursive: true });
  assert.deepEqual(Object.keys(poses), ids);
  for (const id of ids) {
    writeFileSync(join(dir, id + '.png'), png(portrait(id)));
  }
}

function checkExports(dir) {
  assert.deepEqual(readdirSync(dir).sort(), ids.map(id => id + '.png').sort(), 'export set');
  const images = new Set();
  for (const id of ids) {
    const path = join(dir, id + '.png');
    const png = readFileSync(path);
    assert.equal(png.readUInt32BE(16), 512, path);
    assert.equal(png.readUInt32BE(20), 512, path);
    assert.equal(png[25], 6, 'expected RGBA in ' + path);
    const pixels = magick(path, '-depth', '8', 'rgba:-');
    assert.equal(pixels.length, 512 * 512 * 4);
    images.add(createHash('sha256').update(pixels).digest('hex'));
    const scene = portrait(id);
    if (['investigating', 'reviewing'].includes(id)) corners(scene);
    checkPose(id, scene);
    const original = scene.rgba();
    let visible = 0;
    for (let i = 0; i < pixels.length; i += 4) {
      const x = i / 4 % 512, y = Math.floor(i / 2048);
      const source = ((y >> 2) * size + (x >> 2)) * 4;
      if (pixels.readUInt32BE(i) !== original.readUInt32BE(source)) {
        assert.fail(path + ' differs from the master at ' + [x, y]);
      }
      if (!pixels[i + 3]) continue;
      assert(x >= 24 && x < 488 && y >= 24 && y < 488, 'padding in ' + path);
      if (pixels[i + 3] === 255) visible++;
    }
    assert(visible > 80000 && visible < 200000, 'unexpected opaque area in ' + path);
  }
  assert.equal(images.size, 5, 'duplicate illustration');
}

module.exports = { ids, png, exportPoses, checkExports };
