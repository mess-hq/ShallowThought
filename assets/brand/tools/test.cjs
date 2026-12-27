// Exercise the validators on independent copies. A successful rebuild alone
// cannot tell us whether a wrong construction would have been rejected.
const assert = require('node:assert/strict');
const { copyFileSync } = require('node:fs');
const { join } = require('node:path');
const { portrait, poses, hands } = require('../source/character.cjs');
const { ids, validate, cells } = require('./grid.cjs');
const { checkExports } = require('./export.cjs');
const { layer, rgba } = require('./pixels.cjs');
const { checkHardware, checkPose, checkPoses } = require('./regression.cjs');
const { changes, previous } = require('./shoulders.cjs');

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
  rejects('stray brow', a => put(a.frames.investigating, 13, 3, 'yy'), /eyebrow/);
  rejects('filled lens', a => a.monoInk += 'z', /monochrome lens/);
  rejects('lost lids', a => a.monoInk += 'd', /monochrome eyes/);
  rejects('blank receipt', a => a.monoInk += 'k', /receipt contrast/);
  rejects('low contrast receipt', a => a.palette.p = '#45281a', /receipt ink contrast/);
  rejects('shifted large eye', a => put(a.frames.idle, 7, 5, 'ddd'), /level lids/);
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
  function hardware(mutate, reason) {
    const parts = portrait();
    mutate(parts);
    assert.throws(() => checkHardware(parts), reason);
  }
  hardware(p => p.case[9][8] = 'k', /case corner/);
  hardware(p => p.glass[13][43] = 'd', /glass corner/);
  hardware(p => p.drive[54][46] = 'k', /drive corner/);
  hardware(p => p.drive.forEach(row => row.reverse()), /drive slot/);
  hardware(p => p.drive[45].copyWithin(35, 34, 45), /drive stripes/);
  assert.throws(() => portrait('unknown'), /Unknown pose/);

  const scenes = Object.fromEntries(ids.map(id => [id, portrait(id)]));
  scenes.inconclusive.drive[48][22] = 'm';
  assert.throws(() => checkPoses(scenes), /changed drive before occlusion/);

  function rejects(id, mutate, reason) {
    const scene = portrait(id);
    mutate(scene);
    assert.throws(() => checkPose(id, scene), reason);
  }
  rejects('idle', p => p.leftArm.forEach(row => row[13] = '.'), /disconnected arm/);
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

function testInputs(tmp, art) {
  testGrids(art);
  testArms();
  testLandmarks();

  const scene = portrait('idle');
  const before = rgba(previous('idle', scene)), after = rgba(scene);
  assert.throws(() => changes('idle', before, before), /both shoulders/);
  after[4 * (352 * 512 + 151)] ^= 1;
  assert.equal(changes('idle', before, after).length, 2);
  after[4 * (352 * 512 + 152)] ^= 1;
  assert.throws(() => changes('idle', before, after), /outside shoulder windows/);
  scene.glass[15][30] = 'y';
  assert.throws(() => previous('idle', scene), /registered reference/);

  const mark = join(tmp, 'small-mark.svg');
  copyFileSync('source/small-mark.svg', mark);
  for (const id of ids.slice(1)) copyFileSync('exports/' + id + '.png', join(tmp, id + '.png'));
  assert.throws(() => checkExports(tmp, art), /export set/);
  copyFileSync('exports/idle.png', join(tmp, 'idle.png'));
  assert.throws(() => checkExports(tmp, art), /compact SVG differs/);
  console.log('Rejected drift beyond the shoulder windows, a missing export and a stale SVG');
}

module.exports = { testInputs };
