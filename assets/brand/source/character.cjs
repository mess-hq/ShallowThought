// BRAND.1a model sheet. Measure from the top left in 64ths of the square.
// Left and right follow the viewer. The grip selects both linkage and glove.
const { layer } = require('../tools/pixels.cjs');

const model = {
  case: [8, 9, 48, 29], caseCuts: [5, 3, 2, 1, 1],
  glass: [12, 13, 34, 21], glassCuts: [3, 1, 1],
  drive: [16, 41, 32, 14], driveCuts: [2, 1],
  slot: [20, 47, 11, 2], stripes: [34, 37, 40, 43],
  shoulders: { left: [16, 46], right: [47, 46] },
};

const hands = {
  cradleL: { elbow: [7, 50], wrist: [11, 42] },
  cradleR: { elbow: [56, 50], wrist: [52, 42] },
  rest:    { elbow: [55, 44], wrist: [54, 52] },
  lens:    { elbow: [6, 48], wrist: [13, 42] },
  slip:    { elbow: [56, 47], wrist: [54, 39] },
  press:   { elbow: [9, 40], wrist: [8, 46] },
};

const poses = {
  idle:          { left: 'cradleL', right: 'rest' },
  investigating: { left: 'lens',    right: 'rest' },
  reviewing:     { left: 'cradleL', right: 'slip' },
  concluded:     { left: 'press',   right: 'cradleR' },
  inconclusive:  { left: 'cradleL', right: 'cradleR', receipt: true },
};

// The neutral view is for measuring the housing. Each portrait sets its
// own projected width, visible side, slope and gaze. Brow lift is in units.
const neutral = {
  x: model.case[0], w: model.case[2], left: 0, right: 5, angle: 0, eyes: [18, 32], line: 24,
};
const attitude = {
  idle:          { ...neutral, angle: -0.11 },
  investigating: { ...neutral, x: 7, left: 5, right: 0, eyes: [18, 35], brow: 6 },
  reviewing:     { x: 4, w: 46, left: 6, right: 0, angle: -0.07, eyes: [21, 35], line: 24, brow: 6, open: true },
  concluded:     { ...neutral, x: 9, right: 7, angle: 0.095, eyes: [16, 30], line: 26 },
  inconclusive:  { ...neutral, brow: 7 },
};

function chassis(layers) {
  const drive = layer(layers, 'drive');
  drive.box('k', ...model.drive, model.driveCuts);
  drive.box('h', 17, 42, 30, 12, [1]);
  drive.box('m', 17, 42, 29, 11, [1]);
  drive.box('p', 18, 42, 27, 1);
  drive.box('i', 17, 43, 28, 1);
  drive.box('i', 17, 44, 1, 7);
  drive.box('h', 20, 49, 11, 1);
  drive.box('k', ...model.slot);
  model.stripes.forEach((x, i) => drive.box('voag'[i], x, 45, 2, 7));

  const neck = layer(layers, 'neck');
  neck.box('k', 27, 35, 10, 6);
  neck.box('r', 28, 36, 8, 4);
  neck.box('t', 28, 38, 6, 1);
}

// Draw in local coordinates first. The front face excludes the exposed
// side panel, so turning the case also moves the highlight and the vents.
function housing({ x, w, left, right }) {
  const parts = {};
  const front = x + left, span = w - left - right - 1;
  const shell = layer(parts, 'case');
  shell.box('k', x, model.case[1], w, model.case[3], model.caseCuts);
  const bevel = [4, 2, 1, 1];
  shell.box('r', x + 1, 10, w - 2, 27, bevel);
  shell.box('t', front + (left ? 0 : 1), 10, span, 27, bevel);
  shell.box('o', front + 1, 10, span - 1, 26, bevel);
  shell.box('f', front + 5, 10, span - 8, 1);
  shell.sprite(front + 2, 11, ['..iii', '.ii..', 'aa...', 'aa...']);
  for (const y of [20, 23, 26]) shell.box('k', left ? x + 1 : x + w - 3, y, 2, 1);

  const glass = layer(parts, 'glass');
  const inset = model.glass[0] - model.case[0];
  glass.box('d', front + inset, model.glass[1], span - 2 * inset, model.glass[3], model.glassCuts);
  glass.sprite(front + inset + 1, 14, ['..zzzzzzz', 'zz.......', 'z........']);
  return parts;
}

function monitor(layers, view = neutral) {
  const { x, w, left, right, angle, eyes, line, brow, open } = view;
  const middle = x + (w - 1) / 2;
  const shift = y => Math.round((y - 23) * angle);
  const drop = u => Math.round((u - middle) * angle);

  // Two integer shears keep every pixel, with no holes or soft edges.
  for (const [name, grid] of Object.entries(housing(view))) {
    const part = layer(layers, name);
    grid.forEach((row, y) => row.forEach((key, col) => {
      if (key === '.') return;
      const u = col - shift(y);
      part.pixel(key, u, y + drop(u));
    }));
  }

  // Snap each lid and the dial as a single sprite to keep the ends square.
  const face = layer(layers, 'eyes');
  for (const [i, col] of eyes.entries()) {
    const y = line + drop(col + 3.5);
    if (i === 1 && open) {
      face.box('y', col + 2, y - 1, 5, 3);
    } else {
      face.box('y', col, y, 8, 2);
      face.box('y', col + 2, y + 2, 4, 1);
    }
    if (i === 1 && brow) face.sprite(col, y - brow, ['...yyy..', '.yyyyyy.', 'yy....yy']);
  }
  const dx = x + w - 1 - right - (left ? 4 : 2), dy = left ? 30 : 31;
  layer(layers, 'dial').sprite(dx - 3 - shift(dy), dy - 3 + drop(dx), [
    '...k...', '.k.k.k.', '..kyk..', 'kkyiykk', '..kyk..', '.k.k.k.', '...k...',
  ]);
}

function joint(part, [x, y]) {
  part.sprite(x - 2, y - 2, ['.kkk.', 'kiaak', 'karak', 'kaaak', '.kkk.']);
}

function arm(layers, side, grip) {
  const mount = model.shoulders[side];
  const { elbow, wrist } = hands[grip];
  const arm = layer(layers, side + 'Arm');
  for (const [a, b] of [[mount, elbow], [elbow, wrist]]) {
    const vertical = Math.abs(b[1] - a[1]) > Math.abs(b[0] - a[0]);
    const lit = ([x, y]) => vertical ? [x - 1, y] : [x, y - 1];
    arm.rod('k', a, b, 1);
    arm.rod('k', lit(a), lit(b), 1);
    arm.rod('t', a, b, 0);
    arm.rod('o', lit(a), lit(b), 0);
  }
  joint(arm, elbow);
}

// Offsets are relative to the wrist. Mirror the supporting palm across
// the case so either thumb can wrap the same lower corner.
const cup = [
  '.kk.......', 'kppk......', 'kpik......', 'kpikk.....', 'kpiipkkk..',
  '.kpiippikk', '..kpiiiihk', '...kiihhk.', '...khhhk..', '...kiihk..', '....kkk...',
];

function glove(layers, side, grip) {
  const { sprite } = layer(layers, side + 'Hand');
  const [x, y] = hands[grip].wrist;
  switch (grip) {
    case 'cradleL': return sprite(x - 5, y - 10, cup);
    case 'cradleR': return sprite(x - 4, y - 10, cup, true);
    case 'rest': return sprite(x - 4, y - 1, [
      '..kkkkk..', '.kpppppk.', 'kpiiiiihk', 'kpiiiiihk',
      'kpikikihk', 'khikikihk', '.kkkhkhk.', '....kkk..',
    ]);
    case 'lens': return sprite(x - 4, y - 5, [
      '...kkkk..', '..kppppk.', '.kpiiiihk', '.kiikkkk.', 'kpiiiiihk',
      'kiikkkkk.', 'kpiiiihk.', '.kihhhk..', '..kkkk...',
    ]);
    case 'slip': return sprite(x - 3, y - 7, [
      '..kk......', '.kppk..kk.', '.kpik.kphk', 'kpiikkihhk',
      'kpiiiiihk.', 'kpiiiiihk.', '.kiiihhk..', '..kkkkk...',
    ]);
    case 'press': return sprite(x - 5, y - 3, [
      '..kkkkk..', '.kpppppk.', 'kpiiiiihk', 'kpikikihk',
      'khikikihk', '.kkhkhkk.', '...kkk...',
    ]);
  }
}

function magnifier(layers) {
  const lens = layer(layers, 'lens');
  lens.rod('k', [17, 33], [10, 51], 1);
  lens.rod('a', [17, 33], [10, 51], 0);
  for (const [radius, key] of [[10, 'k'], [9, 't'], [8, 'g'], [7, 'z']]) {
    lens.disk(key, 21, 25, radius);
  }
  lens.box('y', 16, 24, 11, 2);
  lens.box('y', 19, 26, 5, 2);
  lens.sprite(16, 19, ['...pppp', '.ll....', 'l......', 'l......']);
}

function question(layers) {
  const slip = layer(layers, 'slip');
  slip.box('k', 52, 20, 9, 16);
  slip.box('p', 53, 21, 7, 14);
  slip.sprite(54, 22, [
    '.kkk.', 'kk.kk', '...kk', '..kk.', '.kk..', '.kk..', '.....', '.kk..', '.kk..',
  ]);
}

function stamp(layers) {
  const paper = layer(layers, 'paper');
  paper.box('k', 3, 52, 13, 7);
  paper.box('p', 4, 53, 11, 5);
  paper.box('v', 6, 54, 7, 3);
  paper.box('p', 7, 55, 5, 1);
  const stamp = layer(layers, 'stamp');
  stamp.box('k', 3, 38, 5, 5, [1]);
  stamp.box('v', 4, 39, 3, 3);
  stamp.box('o', 4, 39, 2, 1);
  stamp.box('k', 4, 42, 3, 9);
  stamp.box('v', 5, 42, 1, 8);
  stamp.box('k', 3, 49, 12, 4, [1]);
  stamp.box('v', 4, 50, 10, 2);
  stamp.box('o', 5, 50, 6, 1);
}

function receipt(layers) {
  const paper = layer(layers, 'receipt');
  for (let y = 48; y <= 60; y++) {
    const spread = Math.min(y - 48, 5);
    paper.box('k', 20 - spread, y, 11 + 2 * spread, 1);
    if (y < 60) paper.box(y < 50 ? 'h' : 'p', 21 - spread, y, 9 + 2 * spread, 1);
  }
  for (let x = 16; x < 35; x += 2) paper.pixel('i', x, 60);

  // Outlined on a half-unit grid for an exact, font-independent impression.
  const ink = layer(layers, 'type', 2);
  const glyphs = {
    I: [7, 2, 2, 2, 7], T: [7, 2, 2, 2, 2],
    D: [14, 9, 9, 9, 14], E: [15, 8, 14, 8, 15], P: [14, 9, 14, 8, 8],
    N: [17, 25, 21, 19, 17], S: [7, 4, 7, 1, 7],
  };
  function line(word, x, y) {
    for (const letter of word) {
      const width = Math.max(...glyphs[letter]).toString(2).length;
      glyphs[letter].forEach((bits, j) => {
        for (let i = 0; i < width; i++) {
          if (bits & (1 << (width - 1 - i))) ink.pixel('k', x + i, y + j);
        }
      });
      x += width + (letter === 'I' ? 2 : 1);
    }
  }
  line('IT', 47, 102);
  line('DEPENDS', 34, 111);
}

function portrait(id) {
  const layers = {};
  if (id !== undefined && !Object.hasOwn(poses, id)) throw new Error('Unknown pose ' + id);
  const pose = poses[id];
  // Option B. Run both links to their fixed mounts, then cover the roots
  // with the unbroken drive edge. Only the elbows carry brass pivots.
  if (pose) {
    for (const side of Object.keys(model.shoulders)) arm(layers, side, pose[side]);
  }
  chassis(layers);
  monitor(layers, attitude[id]);
  if (!pose) return layers;
  if (pose.left === 'lens') magnifier(layers);
  if (pose.left === 'press') stamp(layers);
  if (pose.right === 'slip') question(layers);
  if (pose.receipt) receipt(layers);
  for (const side of Object.keys(model.shoulders)) glove(layers, side, pose[side]);
  return layers;
}

module.exports = { model, hands, poses, attitude, housing, portrait };
