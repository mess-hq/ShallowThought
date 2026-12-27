// Exercise the validators on independent copies. A successful rebuild alone
// cannot tell us whether a wrong construction would have been rejected.
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const { copyFileSync, readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const { model, portrait, poses, hands } = require('../source/character.cjs');
const paper = require('../source/on-paper.json');
const { ids, validate, cells } = require('./grid.cjs');
const { checkExports } = require('./export.cjs');
const { layer, rgba } = require('./pixels.cjs');
const { checkHardware, checkPose, checkPoses } = require('./regression.cjs');
const { changes, previous } = require('./shoulders.cjs');
const { registered, compare } = require('./heads.cjs');

function testGrids(art) {
  for (const [id, rows] of Object.entries({ ...art.frames, compact: art.compact })) {
    for (const mono of [false, true]) {
      const lines = cells(rows, mono && art.monoInk);
      assert.equal(lines.length, id === 'compact' ? 6 : 8);
      for (const line of lines) assert.equal(line.length, id === 'compact' ? 15 : 22);
      if (id === 'inconclusive') {
        for (const [x, y, word] of [[8, 6, 'IT'], [6, 7, 'DEPENDS']]) {
          const run = lines[y].slice(x, x + word.length);
          assert.deepEqual(run, [...word].map(c => mono ? [c, '.', '+'] : [c, 'k', 'p']));
        }
      }
    }
  }

  function rejects(name, mutate, reason) {
    const copy = structuredClone(art);
    mutate(copy);
    assert.throws(() => validate(copy), reason, name);
  }
  function put(rows, x, y, value) {
    rows[y] = rows[y].slice(0, x) + value + rows[y].slice(x + value.length);
  }
  rejects('short row', a => a.frames.idle[0] = '.'.repeat(21), /width/);
  rejects('unknown color', a => delete a.palette.d, /palette/);
  rejects('wrong letter', a => put(a.frames.inconclusive, 9, 12, 'S'), /receipt/);
  rejects('missing paper', a => a.frames.inconclusive[15] = '.'.repeat(22), /receipt/);
  rejects('escape byte', a => put(a.compact, 0, 0, '\x1b'), /printable ASCII/);
  rejects('moved grid shoulder', a => put(a.frames.idle, 4, 12, '.'), /grid shoulders/);
  rejects('stray brow', a => put(a.frames.idle, 13, 3, 'yy'), /eyebrow/);
  rejects('missing brow', a => put(a.frames.investigating, 14, 3, 'dd'), /eyebrow/);
  rejects('closed near eye', a => put(a.frames.reviewing, 13, 6, 'dy'), /open eye/);
  rejects('shifted dial', a => put(a.frames.concluded, 14, 9, 'bby'), /dial/);
  rejects('flattened case', a => a.frames.idle[1] = a.frames.inconclusive[1], /idle approved grid/);
  rejects('swapped frames', a => {
    [a.frames.concluded, a.frames.idle] = [a.frames.idle, a.frames.concluded];
  }, /idle lid/);
  rejects('changed orange', a => a.palette.o = '#f96c14', /fixed compact grid/);
  rejects('changed mono mapping', a => a.monoInk += 'n', /fixed compact grid/);
  rejects('filled lens', a => a.monoInk += 'z', /monochrome lens/);
  rejects('lost lids', a => a.monoInk += 'd', /monochrome eyes/);
  rejects('blank receipt', a => a.monoInk += 'k', /receipt contrast/);
  rejects('low contrast receipt', a => a.palette.p = '#45281a', /receipt ink contrast/);
  rejects('shifted large eye', a => put(a.frames.idle, 7, 6, 'ddd'), /idle lid/);
  rejects('unregistered stripes', a => {
    for (const rows of Object.values(a.frames)) put(rows, 12, 12, 'mroag');
  }, /drive and stripes/);
  rejects('shift beside receipt', a => put(a.frames.inconclusive, 14, 13, 'o'), /drive and stripes/);

  rejects('old bar mark', a => a.compact = [
    '..ceeeccccccc..', '.fjjjjjjjjjjff.', 'fjnnnnnnnnnjfff', 'fjnnqnnnqnnjfff',
    'fjnnqnnnqnnjfqf', 'fjnnqnnnqnnjfff', 'fjnnnnnnnnnjfff', '.fffffffffffff.',
    '....sssssss....', '.eeeeeeeeeeeee.', '.ejfyueewwwwwe.', '..xxxxxxxxxxx..',
  ], /compact level top/);
  rejects('previous tilt', a => {
    for (let y = 8; y >= 0; y--) put(a.compact, 0, y, y ? a.compact[y - 1].slice(0, 7) : '.......');
  }, /compact level top/);
  rejects('sloping bezel', a => put(a.compact, 11, 7, '...'), /compact level bottom/);
  rejects('unequal case corners', a => put(a.compact, 1, 0, '.'), /compact level top/);
  rejects('missing glint', a => put(a.compact, 2, 0, 'o'), /glint/);
  rejects('unequal eye heights', a => {
    put(a.compact, 3, 3, 'ddd');
    put(a.compact, 3, 4, 'yyy');
    put(a.compact, 3, 5, 'dyd');
  }, /compact idle eyes/);
  rejects('vertical bars', a => {
    for (const x of [3, 8]) for (const y of [2, 3, 4, 5]) put(a.compact, x, y, 'dyd');
  }, /compact idle eyes/);
  rejects('shifted stand', a => put(a.compact, 5, 8, '.rrrrr'), /centered stand/);
  rejects('lost dial', a => put(a.compact, 12, 6, 'd'), /dial/);
  rejects('unequal drive corners', a => put(a.compact, 2, 9, 'i'), /drive corners/);
  rejects('reversed drive', a => {
    for (const y of [9, 10, 11]) a.compact[y] = [...a.compact[y]].reverse().join('');
  }, /slot and stripes/);
  console.log('Checked paired rows, receipt contrast, registered grids and both retired marks');
}

function testArms() {
  for (const id of ids) {
    for (const [side, x, out] of [['left', 16, -1], ['right', 47, 1]]) {
      const arm = side + 'Arm';
      function rejects(mutate, reason) {
        const scene = portrait(id);
        mutate(scene[arm], scene);
        assert.throws(() => checkPose(id, scene), reason, id + ' ' + side);
      }
      for (const [dx, dy] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
        rejects(link => {
          const original = structuredClone(link);
          for (let j = 44; j <= 48; j++) {
            for (let i = x - 2; i <= x + 2; i++) link[j][i] = original[j - dy][i - dx];
          }
        }, /shoulder (origin|end)/);
      }
      rejects((_, scene) => {
        const link = scene[arm];
        delete scene[arm];
        scene[arm] = link;
      }, /arm behind drive/);
      rejects((_, scene) => {
        layer(scene, 'restoredCap').sprite(x - 2, 44, ['.kkk.', 'kiaak', 'karak', 'kaaak', '.kkk.']);
      }, /hidden root|visible brass cap|arm meets edge/);
      rejects((_, scene) => {
        layer(scene, 'brass').pixel('a', x + 2 * out, 44);
      }, /visible brass cap/);
      rejects(link => link[46][x - 2 * out] = 'a', /extra brass cap/);
      rejects((_, scene) => scene.drive[47][x] = '.', /continuous drive edge/);
      rejects(link => {
        const [i, j] = hands[poses[id][side]].elbow;
        link[j][i] = '.';
      }, /elbow pivot/);
      rejects(link => {
        for (const row of link) row[x + out] = '.';
      }, /arm meets edge/);
      rejects((_, scene) => {
        for (const row of scene[side + 'Hand']) row.fill('.');
      }, /wrist contact/);
    }
  }
  console.log('Checked both arm roots, layer order, caps, edges, pivots, wrists and contacts in five poses');
}

function testLandmarks() {
  const diagram = structuredClone(model);
  diagram.glass[2] = 35;
  assert.throws(() => checkHardware(portrait(), diagram), /glass dimensions/);

  function hardware(mutate, reason) {
    const parts = portrait();
    mutate(parts);
    assert.throws(() => checkHardware(parts), reason);
  }
  hardware(p => p.case[9][8] = 'k', /case corner/);
  hardware(p => p.glass[13][43] = 'd', /glass corner/);
  hardware(p => p.drive[54][46] = 'k', /drive corner/);
  hardware(p => p.drive.unshift(p.drive.pop()), /drive corner or bounds/);
  hardware(p => p.drive.forEach(row => row.reverse()), /drive slot/);
  hardware(p => p.drive[45].copyWithin(35, 34, 45), /drive stripes/);
  assert.throws(() => portrait('unknown'), /Unknown pose/);
  assert.throws(() => layer({}, 'margin').pixel('o', 61, 22), /outside clear space/);

  const scenes = Object.fromEntries(ids.map(id => [id, portrait(id)]));
  scenes.inconclusive.drive[48][22] = 'm';
  assert.throws(() => checkPoses(scenes), /changed drive before occlusion/);

  function rejects(id, mutate, reason) {
    const scene = portrait(id);
    mutate(scene);
    assert.throws(() => checkPose(id, scene), reason);
  }
  rejects('idle', p => p.leftArm.forEach(row => row[13] = '.'), /disconnected arm/);
  rejects('idle', p => p.dial[29][49] = '.', /dial center/);
  rejects('investigating', p => p.lens[24][16] = 'z', /magnified eye/);
  rejects('investigating', p => p.case[23][8] = 'r', /exposed vents/);
  rejects('reviewing', p => p.eyes[22][37] = '.', /open eye/);
  rejects('concluded', p => p.eyes[25].copyWithin(15, 16, 25), /gaze/);
  rejects('inconclusive', p => p.eyes[17].fill('.'), /eyebrow/);
  rejects('concluded', p => {
    p.leftArm.forEach((row, y) => row.forEach((key, x) => {
      if (x < 15 && 'ot'.includes(key)) p.stamp[y][x] = 'v';
    }));
  }, /visible leftArm/);
  rejects('reviewing', p => p.slip.forEach(row => row.fill('.')), /rightHand \/ slip/);
  rejects('reviewing', p => p.slip[30][55] = 'p', /question mark dot/);
  rejects('concluded', p => p.paper[52].fill('.'), /stamp \/ paper/);
  rejects('inconclusive', p => p.receipt[48].fill('.'), /paper at feed slot/);
  rejects('inconclusive', p => p.receipt[60].fill('.'), /clipped receipt/);
  rejects('inconclusive', p => p.type[111][35] = '.', /DEPENDS/);
  console.log('Rejected altered chassis, obscured linkage, lost grips, clipped paper and broken lettering');
}

function testComparisons() {
  for (const [index, id] of ids.entries()) {
    const scene = portrait(id);
    const flat = registered(id, scene);
    assert.throws(() => compare(id, flat, rgba(flat)), /approved portrait/, id + ' flattened head');
    const other = portrait(ids[(index + 1) % ids.length]);
    for (const name of ['case', 'glass', 'eyes', 'dial']) scene[name] = other[name];
    assert.throws(() => compare(id, scene, rgba(scene)), /approved portrait/, id + ' swapped head');
  }

  // Both changes leave the final image intact. Only the ordered layer
  // comparison can distinguish these drawings from the approved model.
  const covered = portrait('inconclusive');
  const original = rgba(covered);
  covered.drive[48][23] = 'p';
  assert(original.equals(rgba(covered)));
  assert.throws(() => registered('inconclusive', covered), /non-head layers/);
  const { leftHand, ...rest } = portrait('idle');
  const reordered = { ...rest, leftHand };
  assert(rgba(portrait('idle')).equals(rgba(reordered)));
  assert.throws(() => registered('idle', reordered), /non-head layers/);
  const { dial, ...body } = portrait('investigating');
  assert.throws(() => registered('investigating', { ...body, dial }), /head layer order/);

  const scene = registered('idle', portrait('idle'));
  const before = rgba(previous('idle', scene)), after = rgba(scene);
  assert.throws(() => changes('idle', before, before), /both shoulders/);
  after[4 * (352 * 512 + 151)] ^= 1;
  assert.equal(changes('idle', before, after).length, 2);
  after[4 * (352 * 512 + 152)] ^= 1;
  assert.throws(() => changes('idle', before, after), /outside shoulder windows/);
  scene.glass[15][30] = 'y';
  assert.throws(() => previous('idle', scene), /registered reference/);
  console.log('Checked 10,880 historical shoulder pixels, swapped heads, hidden changes and paint order');
}

function testExports(tmp, art) {
  const mark = join(tmp, 'small-mark.svg');
  const seal = join(tmp, 'MESS-sunburst.png');
  copyFileSync('source/small-mark.svg', mark);
  for (const id of ids) copyFileSync('exports/' + id + '.png', join(tmp, id + '.png'));
  assert.throws(() => checkExports(tmp, art), /export set/);
  copyFileSync('exports/idle.png', seal);
  assert.throws(() => checkExports(tmp, art), /compact SVG differs/);
  copyFileSync('exports/small-mark.svg', mark);
  assert.throws(() => checkExports(tmp, art), /width of .*MESS-sunburst/);
  const bytes = readFileSync('exports/MESS-sunburst.png');
  bytes[25] = 2;
  writeFileSync(seal, bytes);
  assert.throws(() => checkExports(tmp, art), /expected RGBA/);
  copyFileSync('exports/MESS-sunburst.png', seal);
  copyFileSync('exports/concluded.png', join(tmp, 'idle.png'));
  assert.throws(() => checkExports(tmp, art), /idle.png differs from the master/);
  console.log('Rejected missing, mis-sized, non-RGBA and stale exports');
}

// Sampling at the center of each half-unit also covers the receipt type
// without relying on how a rasterizer rounds a boundary between samples.
function checkArtwork(id, rows, palette, background, pixel) {
  const native = rgba(portrait(id));
  const scaled = n => Math.floor(n * 192 / 512);
  for (let y = 2; y < 512; y += 4) {
    for (let x = 2; x < 512; x += 4) {
      const offset = (y * 512 + x) * 4;
      const color = native[offset + 3] ? native.readUIntBE(offset, 3) : background;
      assert.equal(pixel(80 + scaled(x), scaled(y)), color, id + ' native portrait');
    }
  }
  assert.equal(pixel(560, 0), background, 'transparent seal corner');
  assert.equal(pixel(584, 24), 0xffc16c, 'seal center');

  // Each block half occupies 12 × 12 pixels. Check letter cells in the
  // emulator buffer instead, since the glyph can cross either half.
  for (const [y, row] of rows.entries()) {
    for (const [x, key] of [...row].entries()) {
      if (/[A-Z]/.test(rows[y - y % 2][x])) continue;
      const color = key === '.' ? background : parseInt(palette[key].slice(1), 16);
      assert.equal(pixel(692 + x * 12 + 6, y * 12 + 6), color, id + ' Unicode portrait');
    }
  }
}

// Both 28 × 8 text areas must match apart from the 4 × 2 seal.
function testLayouts(art) {
  for (const mode of ['light', 'dark']) {
    const palette = mode === 'light' ? { ...art.palette, ...paper } : art.palette;
    const background = mode === 'light' ? 0xf6ebcf : 0x1b2323;
    const path = 'proofs/terminal-' + mode + '.png';
    const pixels = execFileSync('magick', [path, '-depth', '8', 'rgb:-'], { maxBuffer: 6_000_000 });
    assert.equal(pixels.length, 1360 * 1326 * 3, path);
    for (const [i, id] of ids.entries()) {
      const top = 176 + i * 9 * 24;
      const pixel = (x, y) => pixels.readUIntBE(((top + y) * 1360 + x) * 3, 3);
      checkArtwork(id, art.frames[id], palette, background, pixel);
      for (let y = 0; y < 8 * 24; y++) {
        const row = top + y;
        const strip = (x, w) => pixels.subarray((row * 1360 + x) * 3, (row * 1360 + x + w) * 3);
        const runs = y < 48 ? [[0, 19], [23, 5]] : [[0, 28]];
        for (const [start, width] of runs) {
          const a = strip(332 + start * 12, width * 12);
          const b = strip(980 + start * 12, width * 12);
          assert(a.equals(b), id + ' moved text on ' + mode + ' row ' + row);
        }
      }
    }
  }
  console.log('Matched portraits, seals, titles, states and prompts across all ten terminal pairs');
}

function testInputs(tmp, art) {
  testGrids(art);
  testArms();
  testLandmarks();
  testComparisons();
  testExports(tmp, art);
  testLayouts(art);
}

module.exports = { testInputs };
