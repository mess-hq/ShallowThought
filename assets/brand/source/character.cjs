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
  reviewing:     { left: 'cradleL', right: 'slip', brow: true },
  concluded:     { left: 'press',   right: 'cradleR' },
  inconclusive:  { left: 'cradleL', right: 'cradleR', receipt: true },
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

function monitor(layers, brow) {
  const shell = layer(layers, 'case');
  shell.box('k', ...model.case, model.caseCuts);
  const bevel = [4, 2, 1, 1];
  shell.box('r', 9, 10, 46, 27, bevel);
  shell.box('t', 9, 10, 43, 27, bevel);
  shell.box('o', 9, 10, 42, 26, bevel);
  shell.box('f', 13, 10, 34, 1);
  shell.sprite(10, 11, ['..iii', '.ii..', 'aa...', 'aa...']);
  for (const y of [20, 23, 26]) shell.box('k', 53, y, 2, 1);

  const glass = layer(layers, 'glass');
  glass.box('d', ...model.glass, model.glassCuts);
  glass.sprite(13, 14, ['..zzzzzzz', 'zz.......', 'z........']);

  const eyes = layer(layers, 'eyes');
  for (const x of [18, 32]) {
    eyes.box('y', x, 24, 8, 2);
    eyes.box('y', x + 2, 26, 4, 1);
  }
  if (brow) eyes.sprite(32, 18, ['...yyy..', '.yyyyyy.', 'yy....yy']);

  layer(layers, 'dial').sprite(45, 28, [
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
  monitor(layers, pose?.brow);
  if (!pose) return layers;
  if (pose.left === 'lens') magnifier(layers);
  if (pose.left === 'press') stamp(layers);
  if (pose.right === 'slip') question(layers);
  if (pose.receipt) receipt(layers);
  for (const side of Object.keys(model.shoulders)) glove(layers, side, pose[side]);
  return layers;
}

module.exports = { model, hands, poses, portrait };
