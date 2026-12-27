// Offline only. All product files are derived from the model or the grid.
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const { createHash } = require('node:crypto');
const { mkdirSync, readdirSync, readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const { portrait } = require('../source/character.cjs');
const { ids } = require('./grid.cjs');
const { width, rgba } = require('./pixels.cjs');
const { previous, changes } = require('./shoulders.cjs');
const { checkPoses } = require('./regression.cjs');

function png(layers) {
  return execFileSync('magick', ['-size', width + 'x' + width, '-depth', '8', 'rgba:-',
    '-strip', '-define', 'png:exclude-chunks=all', 'PNG32:-'], { input: rgba(layers) });
}

function compactSvg({ compact, palette }) {
  const lines = [
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 15 12" width="480" height="384" shape-rendering="crispEdges" role="img">',
    '<title>Shallow Thought · compact mark</title>',
  ];
  compact.forEach((row, y) => {
    for (const run of row.matchAll(/([a-z])\1*/g)) {
      lines.push(`  <rect x="${run.index}" y="${y}" width="${run[0].length}" height="1" fill="${palette[run[1]]}"/>`);
    }
  });
  return lines.join('\n') + '\n</svg>\n';
}

function exportPoses(dir, art) {
  mkdirSync(dir, { recursive: true });
  for (const id of ids) writeFileSync(join(dir, id + '.png'), png(portrait(id)));
  writeFileSync(join(dir, 'small-mark.svg'), compactSvg(art));
}

function checkExports(dir, art) {
  const files = [...ids.map(id => id + '.png'), 'small-mark.svg'];
  assert.deepEqual(readdirSync(dir).sort(), files.sort(), 'export set');
  const mark = readFileSync(join(dir, 'small-mark.svg'), 'utf8');
  assert.equal(mark, compactSvg(art), 'compact SVG differs from poses.json');
  const images = new Set();
  const poses = Object.fromEntries(ids.map(id => [id, portrait(id)]));
  checkPoses(poses);
  for (const id of ids) {
    const path = join(dir, id + '.png');
    const png = readFileSync(path);
    assert.equal(png.readUInt32BE(16), 512, path);
    assert.equal(png.readUInt32BE(20), 512, path);
    assert.equal(png[25], 6, 'expected RGBA in ' + path);
    const pixels = execFileSync('magick', [path, '-depth', '8', 'rgba:-'], { maxBuffer: 2 ** 21 });
    assert.equal(pixels.length, 512 * 512 * 4);
    images.add(createHash('sha256').update(pixels).digest('hex'));
    changes(id, rgba(previous(id, poses[id])), pixels);
    const original = rgba(poses[id]);
    let visible = 0;
    for (let i = 0; i < pixels.length; i += 4) {
      const x = i / 4 % 512, y = Math.floor(i / 2048);
      if (pixels.readUInt32BE(i) !== original.readUInt32BE(i)) {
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

module.exports = { png, exportPoses, checkExports };
