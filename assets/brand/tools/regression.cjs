// Check independent landmarks before occlusion, then check which pixels survive.
// Changing the manifest alone must never bless a shifted chassis or lost grip.
const assert = require('node:assert/strict');
const { model, hands, portrait, poses, attitude, housing } = require('../source/character.cjs');
const { ids } = require('./grid.cjs');

const patch = (grid, x, y, w, h) => grid.slice(y, y + h).map(row => row.slice(x, x + w).join(''));
const filled = grid => grid.flat().filter(key => key !== '.').length;

function outline(grid, part, x, y, w, h, cuts, leftPanel = false) {
  for (let j = 0; j < 64; j++) {
    const inset = cuts[Math.min(j - y, y + h - j - 1)] || 0;
    for (let i = 0; i < 64; i++) {
      const inside = j >= y && j < y + h && i >= x + inset && i < x + w - inset;
      assert.equal(grid[j][i] !== '.', inside, part + ' corner or bounds at ' + [i, j]);
      if (!inside || part === 'glass') continue;
      // When the left panel shows, the top bevel catches the last pixel
      // below the upper-right cut. Its silhouette still has the same steps.
      if (leftPanel && j === y + 1 && i === x + w - 5) {
        assert.equal(grid[j][i], 'f', 'bevel tip');
        continue;
      }
      if ([grid[j][i - 1], grid[j][i + 1], grid[j - 1][i], grid[j + 1][i]].includes('.')) {
        assert.equal(grid[j][i], 'k', part + ' keyline');
      }
    }
  }
}

function checkHardware(layers, diagram = model) {
  // The housing derives the glass width from the front panel. Check the
  // diagram labels and the neutral outlines against the same measurements.
  for (const [part, bounds, cuts] of [
    ['case', [8, 9, 48, 29], [5, 3, 2, 1, 1]],
    ['glass', [12, 13, 34, 21], [3, 1, 1]],
    ['drive', [16, 41, 32, 14], [2, 1]],
  ]) {
    assert.deepEqual(diagram[part], bounds, part + ' dimensions');
    assert.deepEqual(diagram[part + 'Cuts'], cuts, part + ' corner steps');
    outline(layers[part], part, ...bounds, cuts);
  }
  assert.deepEqual(patch(layers.drive, 20, 47, 11, 2), ['kkkkkkkkkkk', 'kkkkkkkkkkk'], 'drive slot');
  assert.deepEqual(patch(layers.drive, 34, 45, 11, 7), Array(7).fill('vvmoomaamgg'), 'drive stripes');
  for (const y of [20, 23, 26]) assert.equal(layers.case[y].slice(53, 55).join(''), 'kk', 'right vents');
  assert.equal(layers.case[11][12], 'i', 'top-left light');
  assert.equal(layers.dial[31][48], 'i', 'dial center');
  assert.equal(patch(layers.neck, 27, 39, 10, 1)[0], 'krrrrrrrrk', 'centered neck');
}

// Read landmarks from the approved projection, independently of the shear.
// Vents give the first sample of each column, including review's step.
const faces = {
  idle:          { lids: [[18, 25], [32, 24]], dial: [49, 29], light: [11, 13], vents: [53, 18, 18] },
  investigating: { lids: [[18, 24], [35, 24]], dial: [50, 30], light: [16, 11], vents: [8, 20, 20], brow: [35, 18] },
  reviewing:     { lids: [[21, 24]], dial: [45, 29], light: [13, 12], vents: [5, 22, 21], brow: [35, 17] },
  concluded:     { lids: [[16, 25], [30, 26]], dial: [46, 32], light: [14, 9], vents: [54, 22, 22] },
  inconclusive:  { lids: [[18, 24], [32, 24]], dial: [48, 31], light: [12, 11], vents: [53, 20, 20], brow: [32, 17] },
};

function checkHead(id, layers, owner) {
  const { x, w, left, right } = attitude[id];
  const local = housing(attitude[id]);
  outline(local.case, 'case', x, 9, w, 29, [5, 3, 2, 1, 1], left > 0);
  outline(local.glass, 'glass', x + left + 4, 13, w - left - right - 9, 21, [3, 1, 1]);
  for (const part of ['case', 'glass']) {
    assert.equal(filled(layers[part]), filled(local[part]), id + ' projected ' + part);
  }

  const { lids, brow, dial: [dx, dy], light: [lx, ly], vents } = faces[id];
  assert.equal(layers.case[ly][lx], 'i', id + ' upper-left glint');
  for (const col of [0, 1]) {
    for (const offset of [0, 3, 6]) {
      const u = vents[0] + col, v = vents[1 + col] + offset;
      assert(layers.case[v][u] === 'k' && owner(u, v) === 'case', id + ' exposed vents');
    }
  }
  assert.equal(layers.dial[dy][dx], 'i', id + ' dial center');
  for (const [u, v] of lids) {
    assert.deepEqual(patch(layers.eyes, u, v, 8, 3), ['yyyyyyyy', 'yyyyyyyy', '..yyyy..'], id + ' gaze');
  }
  if (brow) {
    assert.deepEqual(patch(layers.eyes, ...brow, 8, 3), ['...yyy..', '.yyyyyy.', 'yy....yy'], id + ' eyebrow');
  }
  if (id === 'reviewing') {
    assert.deepEqual(patch(layers.eyes, 37, 22, 5, 3), Array(3).fill('yyyyy'), 'open eye toward slip');
  }
  const count = lids.length * 20 + (brow ? 13 : 0) + (id === 'reviewing' ? 15 : 0);
  assert.equal(filled(layers.eyes), count, id + ' eye and brow area');
  layers.eyes.forEach((row, y) => row.forEach((pixel, x) => {
    if (pixel === 'y') assert.notEqual(layers.glass[y][x], '.', id + ' gaze on glass');
  }));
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

  checkHead(id, layers, owner);
  assert.equal(visible('dial', 'iy'), 5, id + ' visible dial');
  const hidden = id === 'investigating' ? 20 : 0;
  assert.equal(visible('eyes', 'y'), filled(layers.eyes) - hidden, id + ' visible gaze');
  if (id === 'investigating') {
    overlap('leftHand', 'lens', 20);
    overlap('lens', 'eyes', 20);
    assert.deepEqual(patch(layers.lens, 16, 24, 11, 4),
      ['yyyyyyyyyyy', 'yyyyyyyyyyy', 'zzzyyyyyzzz', 'zzzyyyyyzzz'], 'magnified eye');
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
  assert.deepEqual(Object.keys(attitude), ids);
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
    for (const part of ['drive', 'neck']) {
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
