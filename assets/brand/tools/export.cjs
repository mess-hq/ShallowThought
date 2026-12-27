const { createHash } = require('node:crypto');
// Offline only. Run from assets/brand. All paths into the masters are fixed.
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const { mkdirSync, readdirSync, readFileSync } = require('node:fs');
const { join } = require('node:path');

const ids = ['idle', 'investigating', 'reviewing', 'concluded', 'inconclusive'];
const layout = require('../source/pose-layout.json');

function magick(...args) {
  return execFileSync('magick', args, { maxBuffer: 2 ** 21 });
}

function exportPoses(dir) {
  mkdirSync(dir, { recursive: true });
  assert.deepEqual(Object.keys(layout), ids);
  for (const id of ids) {
    const { file, translateX, viewBox, outline, holes = [] } = layout[id];
    assert(['poses.png', 'it-depends.png', 'investigating.png'].includes(file));
    const [x, y, w, h] = viewBox;
    const args = ['source/' + file];
    if (file === 'poses.png') {
      // Draw in each sheet cell's local coordinates. Keying out charcoal
      // would punch through the screen and the dark outline of the gloves.
      args.push('-crop', '724x724+' + -translateX + '+0', '+repage',
        '(', '-size', '724x724', 'xc:black');
      for (const [fill, paths] of [['white', outline], ['black', holes]]) {
        for (const path of paths) {
          assert(/^[MLHVZ 0-9]+$/.test(path));
          args.push('-fill', fill, '-draw', "path '" + path + "'");
        }
      }
      args.push('-alpha', 'off', ')', '-compose', 'CopyOpacity', '-composite', '-compose', 'Over');
    } else {
      // The transparent originals have low-alpha noise beyond the outlines.
      args.push('-channel', 'A', '-level', '10%,97%', '+channel');
    }
    magick(...args, '-crop', `${w}x${h}+${x}+${y}`, '+repage',
      '-background', 'none', '-alpha', 'background', '-trim', '+repage',
      '-filter', 'Triangle', '-resize', '464x464', '-gravity', 'center',
      '-extent', '512x512', '-strip', '-define', 'png:exclude-chunks=all',
      'PNG32:' + join(dir, id + '.png'));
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
    let visible = 0;
    for (let i = 0; i < pixels.length; i += 4) {
      if (!pixels[i + 3]) continue;
      const x = i / 4 % 512, y = Math.floor(i / 2048);
      assert(x >= 24 && x < 488 && y >= 24 && y < 488, 'padding in ' + path);
      if (pixels[i + 3] === 255) visible++;
    }
    assert(visible > 80000 && visible < 200000, 'unexpected opaque area in ' + path);
  }
  assert.equal(images.size, 5, 'duplicate illustration');
}

module.exports = { ids, exportPoses, checkExports };
