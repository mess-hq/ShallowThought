// Offline only. The seal comes from its own pinned Ministry source.
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const { hash } = require('node:crypto');
const { mkdirSync, readdirSync, readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const { portrait } = require('../source/character.cjs');
const { ids } = require('./grid.cjs');
const { width, rgba } = require('./pixels.cjs');
const { compare } = require('./heads.cjs');
const baseline = require('./baselines.json');
const { checkPoses } = require('./regression.cjs');

function png(layers) {
  // Match the supplied lossless PNG encoding, including its background
  // hint. The background is never composited into the RGBA pixels.
  return execFileSync('magick', ['-size', width + 'x' + width, '-depth', '8', 'rgba:-',
    '-background', 'white', '-quality', '65', '-strip', '-define', 'png:exclude-chunks=all',
    '-define', 'png:include-chunk=bKGD', 'PNG32:-'], { input: rgba(layers) });
}

function sealSource() {
  const source = readFileSync('source/MESS-sunburst.svg');
  assert.equal(hash('sha256', source), baseline.seal.source, 'Ministry seal source');
  return source;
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
  const seal = execFileSync('rsvg-convert', ['-w', '192', '-h', '192'], { input: sealSource() });
  mkdirSync(dir, { recursive: true });
  for (const id of ids) writeFileSync(join(dir, id + '.png'), png(portrait(id)));
  writeFileSync(join(dir, 'MESS-sunburst.png'), seal);
  writeFileSync(join(dir, 'small-mark.svg'), compactSvg(art));
}

function decode(path, size) {
  const input = readFileSync(path);
  assert.equal(input.subarray(0, 8).toString('hex'), '89504e470d0a1a0a', 'expected PNG in ' + path);
  assert.equal(input.readUInt32BE(16), size, 'width of ' + path);
  assert.equal(input.readUInt32BE(20), size, 'height of ' + path);
  assert.equal(input[24], 8, 'expected 8-bit samples in ' + path);
  assert.equal(input[25], 6, 'expected RGBA in ' + path);
  const pixels = execFileSync('magick', ['png:-', '-depth', '8', 'rgba:-'], { input, maxBuffer: 2 ** 21 });
  assert.equal(pixels.length, size * size * 4, path);
  return pixels;
}

function checkExports(dir, art) {
  const files = [...ids.map(id => id + '.png'), 'MESS-sunburst.png', 'small-mark.svg'];
  assert.deepEqual(readdirSync(dir).sort(), files.sort(), 'export set');
  const mark = readFileSync(join(dir, 'small-mark.svg'), 'utf8');
  assert.equal(mark, compactSvg(art), 'compact SVG differs from poses.json');
  assert.equal(hash('sha256', mark), baseline.compactSvg, 'approved upright mark');
  sealSource();
  const seal = decode(join(dir, 'MESS-sunburst.png'), 192);
  assert.equal(seal[3], 0, 'transparent seal corner');
  assert.equal(seal[4 * (96 * 192 + 96) + 3], 255, 'opaque seal center');
  assert(seal.some((v, i) => i % 4 === 3 && v > 0 && v < 255), 'antialiased seal');
  assert.equal(hash('sha256', seal), baseline.seal.rgba, 'approved seal pixels');
  const images = new Set();
  const poses = Object.fromEntries(ids.map(id => [id, portrait(id)]));
  checkPoses(poses);
  let shoulders = 0;
  for (const id of ids) {
    const path = join(dir, id + '.png');
    const pixels = decode(path, 512);
    images.add(hash('sha256', pixels));
    const original = rgba(poses[id]);
    let visible = 0;
    for (let i = 0; i < pixels.length; i += 4) {
      const x = i / 4 % 512, y = Math.floor(i / 2048);
      if (pixels.readUInt32BE(i) !== original.readUInt32BE(i)) {
        assert.fail(path + ' differs from the master at ' + [x, y]);
      }
      if (!pixels[i + 3]) continue;
      assert(x >= 24 && x < 488 && y >= 24 && y < 488, 'padding in ' + path);
      assert.equal(pixels[i + 3], 255, 'partial portrait alpha in ' + path);
      visible++;
    }
    assert(visible > 80000 && visible < 200000, 'unexpected opaque area in ' + path);
    shoulders += compare(id, poses[id], pixels);
  }
  assert.equal(shoulders, 10880, 'historical shoulder pixels');
  assert.equal(images.size, 5, 'duplicate illustration');
}

module.exports = { png, exportPoses, checkExports };
