// Check independent landmarks before occlusion, then check which pixels survive.
// Changing the manifest alone must never bless a shifted chassis or lost grip.
const assert = require('node:assert/strict');
const { model, hands, portrait, poses } = require('../source/character.cjs');
const { ids } = require('./grid.cjs');

const patch = (grid, x, y, w, h) => grid.slice(y, y + h).map(row => row.slice(x, x + w).join(''));
const filled = grid => grid.flat().filter(key => key !== '.').length;

function housing(grid, part, x, y, w, h, cuts) {
  for (let j = 0; j < 64; j++) {
    const inset = cuts[Math.min(j - y, y + h - j - 1)] || 0;
    for (let i = 0; i < 64; i++) {
      const inside = j >= y && j < y + h && i >= x + inset && i < x + w - inset;
      assert.equal(grid[j][i] !== '.', inside, part + ' corner or bounds at ' + [i, j]);
      if (!inside || part === 'glass') continue;
      if ([grid[j][i - 1], grid[j][i + 1], grid[j - 1][i], grid[j + 1][i]].includes('.')) {
        assert.equal(grid[j][i], 'k', part + ' keyline');
      }
    }
  }
}

function checkHardware(layers) {
  housing(layers.case, 'case', 8, 9, 48, 29, [5, 3, 2, 1, 1]);
  housing(layers.glass, 'glass', 12, 13, 34, 21, [3, 1, 1]);
  housing(layers.drive, 'drive', 16, 41, 32, 14, [2, 1]);
  assert.deepEqual(patch(layers.drive, 20, 47, 11, 2), ['kkkkkkkkkkk', 'kkkkkkkkkkk'], 'drive slot');
  assert.deepEqual(patch(layers.drive, 34, 45, 11, 7), Array(7).fill('vvmoomaamgg'), 'drive stripes');
  for (const y of [20, 23, 26]) assert.equal(layers.case[y].slice(53, 55).join(''), 'kk', 'right vents');
  assert.equal(layers.case[11][12], 'i', 'top-left light');
  assert.equal(layers.dial[31][48], 'i', 'dial center');
  assert.equal(patch(layers.neck, 27, 39, 10, 1)[0], 'krrrrrrrrk', 'centered neck');
}

function checkReceipt({ receipt, type }) {
  assert.equal(patch(receipt, 20, 48, 11, 1)[0], 'khhhhhhhhhk', 'paper at feed slot');
  assert.equal(patch(receipt, 15, 60, 21, 1)[0], 'ki'.repeat(10) + 'k', 'clipped receipt');
  // Read the actual printed pixels, independently of the letter definitions.
  assert.deepEqual(patch(type, 47, 102, 8, 5),
    ['kkk..kkk', '.k....k.', '.k....k.', '.k....k.', 'kkk...k.'], 'IT');
  assert.deepEqual(patch(type, 34, 111, 34, 5), [
    'kkk..kkkk.kkk..kkkk.k...k.kkk..kkk',
    'k..k.k....k..k.k....kk..k.k..k.k..',
    'k..k.kkk..kkk..kkk..k.k.k.k..k.kkk',
    'k..k.k....k....k....k..kk.k..k...k',
    'kkk..kkkk.k....kkkk.k...k.kkk..kkk',
  ], 'DEPENDS');
  assert.deepEqual(patch(receipt, 16, 54, 19, 5), Array(5).fill('p'.repeat(19)), 'receipt margins');
}

// Check the whole linkage before the drive and glove obscure its ends.
function connected(link, x, y) {
  const seen = new Set();
  const stack = [[x, y]];
  while (stack.length) {
    const [i, j] = stack.pop();
    const index = j * 64 + i;
    if (!link[j]?.[i] || link[j][i] === '.' || seen.has(index)) continue;
    seen.add(index);
    stack.push([i - 1, j], [i + 1, j], [i, j - 1], [i, j + 1]);
  }
  return seen.size === filled(link);
}

function checkPose(id, layers) {
  const order = Object.keys(layers).reverse();
  const owner = (x, y) => order.find(key => {
    const step = layers[key].length / 64;
    return layers[key][y * step][x * step] !== '.';
  });
  function overlap(a, b, minimum) {
    let count = 0;
    layers[a].forEach((row, y) => row.forEach((pixel, x) => {
      if (pixel !== '.' && layers[b][y][x] !== '.') count++;
    }));
    assert(count >= minimum, id + ' contact ' + a + ' / ' + b);
  }
  function visible(name, colors) {
    let count = 0;
    layers[name].forEach((row, y) => row.forEach((key, x) => {
      if (colors.includes(key) && owner(x, y) === name) count++;
    }));
    return count;
  }

  for (const [side, x] of [['left', 16], ['right', 47]]) {
    const arm = side + 'Arm', hand = side + 'Hand';
    const outward = side === 'left' ? -1 : 1;
    const grip = poses[id][side];
    const { elbow: [ex, ey], wrist: [wx, wy] } = hands[grip];
    const link = layers[arm];
    const label = id + ' ' + side;
    assert(order.indexOf(arm) > order.indexOf('drive'), label + ' arm behind drive');
    // A single point can still look attached after a one-unit shift.
    assert.equal(link.slice(44, 48).map(row => row[x]).join(''), 'kotk', label + ' shoulder origin');
    assert.equal(link.slice(44, 48).map(row => row[x - outward]).join(''), '.kk.', label + ' shoulder end');
    assert.deepEqual(patch(link, ex - 1, ey - 1, 3, 3), ['iaa', 'ara', 'aaa'], label + ' elbow pivot');
    assert.equal(visible(arm, 'a'), 7, label + ' visible elbow');
    assert.equal(link.flat().filter(c => c === 'a').length, 7, label + ' extra brass cap');
    assert([45, 46, 47].some(y => 'ot'.includes(link[y][x + outward]) &&
      owner(x + outward, y) === arm), label + ' arm meets edge');
    assert(connected(link, x, 46), label + ' disconnected arm');
    for (let y = 44; y <= 48; y++) {
      assert.equal(layers.drive[y][x], 'k', label + ' continuous drive edge');
      for (let dx = -2; dx <= 2; dx++) {
        const i = x + dx * outward;
        const top = owner(i, y);
        if (dx <= 0) assert.equal(top, 'drive', label + ' hidden root');
        if (top) assert.notEqual(layers[top][y][i], 'a', label + ' visible brass cap');
      }
    }
    assert(layers[arm][wy][wx] !== '.' && layers[hand][wy][wx] !== '.', id + ' wrist contact');
    overlap(hand, arm, 5);
    assert(visible(arm, 'ot') >= 6, id + ' visible ' + arm);
    assert(visible(hand, 'ip') >= 12, id + ' visible ' + hand);
    if (grip.startsWith('cradle')) overlap(hand, 'case', 10);
    if (grip === 'rest') assert.equal(layers[hand][58][54], 'k', id + ' resting glove');
  }

  for (const x of [18, 32]) {
    assert.deepEqual(patch(layers.eyes, x, 24, 8, 3),
      ['yyyyyyyy', 'yyyyyyyy', '..yyyy..'], id + ' level lids');
  }
  assert.equal(filled(layers.eyes), id === 'reviewing' ? 53 : 40, id + ' eyebrow');
  assert.equal(visible('dial', 'iy'), 5, id + ' visible dial');
  if (id === 'investigating') {
    overlap('leftHand', 'lens', 20);
    overlap('lens', 'eyes', 20);
    assert.equal(owner(10, 51), 'lens', 'visible handle');
  }
  if (id === 'reviewing') {
    overlap('rightHand', 'slip', 20);
    assert.deepEqual(patch(layers.slip, 55, 28, 2, 4), ['pp', 'kk', 'kk', 'pp'], 'question mark dot');
    assert.equal(owner(55, 30), 'slip', 'uncovered question mark');
  }
  if (id === 'concluded') {
    overlap('leftHand', 'stamp', 15);
    overlap('stamp', 'paper', 10);
    assert.equal(visible('paper', 'v'), 16, 'stamp impression');
  }
  if (id === 'inconclusive') {
    overlap('receipt', 'drive', 90);
    checkReceipt(layers);
  }
}

function checkPoses(scenes) {
  assert.deepEqual(Object.keys(poses), ids);
  assert.deepEqual(model.shoulders, { left: [16, 46], right: [47, 46] }, 'fixed mounts');
  for (const [grip, wrist] of Object.entries({
    cradleL: [11, 42], cradleR: [52, 42], rest: [54, 52],
    lens: [13, 42], slip: [54, 39], press: [8, 46],
  })) assert.deepEqual(hands[grip].wrist, wrist, grip + ' wrist');
  const bare = portrait();
  checkHardware(bare);
  for (const id of ids) {
    const scene = scenes[id];
    checkPose(id, scene);
    for (const part of ['drive', 'neck', 'case', 'glass', 'dial']) {
      assert.deepEqual(scene[part], bare[part], id + ' changed ' + part + ' before occlusion');
    }
  }
  for (const [id, reference, side] of [
    ['reviewing', 'idle', 'left'], ['investigating', 'idle', 'right'],
    ['inconclusive', 'idle', 'left'], ['inconclusive', 'concluded', 'right'],
  ]) {
    for (const part of [side + 'Arm', side + 'Hand']) {
      assert.deepEqual(scenes[id][part], scenes[reference][part], id + ' changed ' + part);
    }
  }
}

module.exports = { checkHardware, checkPose, checkPoses };
