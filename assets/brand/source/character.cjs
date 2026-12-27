// Editable master. Units are pixels on a 128-square canvas, before enlargement.
// Left and right are the viewer's. The dial, glass and eyes tilt with the case.
const { canvas } = require('../tools/pixels.cjs');

const pivot = [60, 42];
const mounts = { left: [32, 87], right: [96, 87] };
const poses = {
  idle:          { roll: -7, left: [14, 99], right: [115, 89], grips: ['cup', 'rest'] },
  investigating: { roll:  0, left: [22, 104], right: [115, 89], grips: ['lens', 'rest'] },
  reviewing:     { roll:  0, left: [25, 106], right: [115, 103], grips: ['point', 'slip'] },
  concluded:     { roll:  4, left: [11, 69], right: [115, 100], grips: ['stamp', 'cup'] },
  inconclusive:  { roll: -4, left: [13, 99], right: [115, 99], grips: ['cup', 'cup'] },
};

const ink = '#301a14', glass = '#1c1a1c', rust = '#a83b16', red = '#c54b15';
const orange = '#fa6d16', light = '#ff9d35', amber = '#ffb524', brass = '#dc7925';
const cream = '#f5cd8b', ivory = '#ffedbc', shade = '#bd884d', teal = '#327975';

function chassis(scene) {
  const { box } = scene.layer('drive');
  box(ink, 31, 80, 66, 32, 6);
  box(shade, 33, 82, 62, 28, 4);
  box(ivory, 34, 83, 59, 22, 3);
  box(cream, 34, 87, 59, 22, 2);
  box(ink, 54, 64, 20, 20, 2);
  box(rust, 56, 67, 16, 15);
  box(red, 56, 77, 11, 5);
  box(ink, 39, 94, 25, 5, 1);
  box(shade, 39, 99, 25, 2);
  for (const [i, color] of [rust, orange, amber, teal].entries()) {
    box(color, 69 + 6 * i, 91, 5, 14);
  }
}

// Work about the same pivot for the cast shell, screen, dial and expression.
function head(scene, id, roll) {
  const { box } = scene.layer('case', pivot, roll);
  for (const [x, color] of [[-40, rust], [-48, orange]]) {
    box(ink, x, -30, 96, 60, 14);
    box(color, x + 2, -28, 92, 56, 12);
  }
  box(red, -46, -26, 92, 54, 12);
  box(orange, -46, -28, 92, 53, 12);
  box(light, -35, -28, 69, 2, 1);
  box(ivory, -39, -24, 5, 3);
  box(ivory, -41, -22, 3, 4);
  box(rust, -41, -22, 75, 45, 9);
  scene.layer('screen', pivot, roll).box(glass, -39, -20, 71, 41, 7);

  const dial = scene.layer('dial', pivot, roll);
  for (const [x, y] of [[-5, -5], [4, -5], [-5, 4], [4, 4]]) {
    dial.box(ink, 39 + x, 13 + y, 2, 2);
  }
  dial.dot(ink, 40, 14, 5);
  dial.dot(amber, 40, 14, 3);
  dial.box(ivory, 39, 11, 2, 2);

  const eyes = scene.layer('eyes', pivot, roll);
  for (const x of [-18, 11]) {
    const reading = id === 'reviewing' && x > 0;
    eyes.box(amber, x - (reading ? 4 : 8), 3, reading ? 8 : 16, 3);
    eyes.box(amber, x - 4, 6, 8, 3);
  }
  if (['investigating', 'reviewing', 'inconclusive'].includes(id)) {
    eyes.line(amber, 2.8, [9, -5], [15, -9]);
    eyes.line(amber, 2.8, [15, -9], [19, -8]);
  }
}

function joint({ dot }, [x, y]) {
  dot(ink, x, y, 5);
  dot(brass, x, y, 3);
  dot(rust, x, y, 1.5);
}

function arm(scene, side, elbow, wrist) {
  const mount = mounts[side];
  const links = scene.layer(side + 'Arm');
  const { line } = links;
  for (const [a, b] of [[mount, elbow], [elbow, wrist]]) {
    line(ink, 8, a, b);
    line(red, 4, a, b);
    line(orange, 2, [a[0], a[1] - 1], [b[0], b[1] - 1]);
  }
  joint(links, elbow);
  joint(links, mount);
}

// The two cupped hands follow the lower casting, even at maximum tilt.
function palm(roll, side) {
  const angle = roll * Math.PI / 180;
  const x = side === 'left' ? -35 : 35;
  return [pivot[0] + x * Math.cos(angle) - 28 * Math.sin(angle),
          pivot[1] + x * Math.sin(angle) + 28 * Math.cos(angle)];
}

function contacts(grip, roll, side) {
  switch (grip) {
    case 'cup': {
      const [x, y] = palm(roll, side);
      return { at: [x, y], wrist: [x + (side === 'left' ? -6 : 6), y + 3], turn: roll, mirror: side === 'right' };
    }
    case 'lens': return { at: [19, 83], wrist: [14, 88], turn: 34 };
    case 'rest': return { at: [109, 102], wrist: [111, 98] };
    case 'point': return { at: [48, 76], wrist: [44, 81] };
    case 'slip': return { at: [108, 88], wrist: [108, 93] };
    case 'stamp': return { at: [20, 86], wrist: [15, 84] };
  }
}

function glove(scene, side, grip, { at, turn, mirror }) {
  const { box, line } = scene.layer(side + 'Hand', at, turn, mirror);
  // Outline each connected silhouette before filling the fingers together.
  for (const [color, edge] of [[ink, 2], [ivory, 0]]) {
    function finger(a, b, width = 4) { line(color, width + edge * 2, a, b); }
    if (grip === 'cup') {
      finger([-1, 4], [3, 4], 7);
      finger([-1, 2], [-8, -1], 7);
      finger([-8, -1], [-10, -5], 5);
      finger([2, 2], [-4, -2], 5);
    } else if (grip === 'point') {
      finger([-2, -2], [-2, 3], 11);
      finger([-4, -3], [-4, -11]);
      finger([0, -3], [12, -10], 5);
      finger([0, 2], [4, 0]);
    } else if (grip === 'slip') {
      finger([-1, 0], [-1, 4], 10);
      finger([-4, 0], [0, -5], 5);
    } else if (grip === 'lens' || grip === 'stamp') {
      finger([-3, -2], [-3, 3], 9);
      for (const y of [-5, 0, 5]) finger([-3, y], [y === 5 ? 2 : 4, y], 5);
    } else {
      box(color, -8 - edge, -6 - edge, 16 + 2 * edge, 12 + 2 * edge, 5 + edge);
      for (const x of [-5, 0, 5]) finger([x, 1], [x - 1, 6], 5);
    }
  }
  if (grip === 'cup') {
    line(shade, 1.8, [-3, 4], [3, 6]);
    line(shade, 1.5, [-6, -4], [-5, -1]);
  } else if (grip === 'slip') {
    line(ink, 1.8, [-2, 0], [3, -2]);
  } else if (grip === 'lens' || grip === 'stamp') {
    for (const y of [-2, 3]) line(ink, 1.8, [1, y], [6, y]);
    line(shade, 1.6, [-5, 5], [-2, 6]);
  } else if (grip === 'rest') {
    for (const x of [-2, 3]) line(ink, 1.8, [x, 3], [x - 1, 8]);
  }
}

function magnifier(scene) {
  const { line, dot, box } = scene.layer('lens');
  line(ink, 9, [12, 93], [33, 62]);
  line(rust, 5, [12, 93], [33, 62]);
  for (const [r, color] of [[20, ink], [18, brass], [15, ink], [13, teal], [11, '#214144']]) {
    dot(color, 42, 49, r);
  }
  box(amber, 33, 46, 18, 4);
  box(amber, 38, 50, 8, 4);
  line(ivory, 3, [33, 42], [38, 38]);
}

function question(scene) {
  const { box } = scene.layer('slip', [111, 69], 5);
  box(ink, -9, -13, 18, 31);
  box(ivory, -7, -11, 14, 27);
  for (const x of [-5, 0, 5]) box(ink, x - 1, -11, 2, 1);
  box(ink, -4, -7, 8, 3, 1);
  box(ink, -5, -6, 3, 4);
  box(ink, 2, -6, 3, 6);
  box(ink, -1, -1, 5, 2);
  box(ink, -1, 0, 3, 3);
  box(ink, -1, 5, 3, 3);
}

function stamp(scene) {
  const paper = scene.layer('paper');
  paper.box(ink, 7, 104, 29, 16, 1);
  paper.box(ivory, 9, 106, 25, 12);
  paper.box(rust, 12, 110, 19, 6);
  paper.box(ivory, 14, 112, 15, 2);
  const { box, dot } = scene.layer('stamp');
  dot(ink, 20, 81, 6);
  dot(rust, 20, 81, 4);
  box(ink, 15, 82, 10, 22);
  box(rust, 17, 82, 6, 21);
  box(ink, 8, 99, 24, 9, 2);
  box(rust, 10, 101, 20, 4);
  box(red, 11, 101, 12, 2);
}

function receipt(scene) {
  const { box } = scene.layer('receipt');
  for (let y = 96; y < 122; y++) {
    const x = Math.min(13, Math.floor((y - 96) * 0.85));
    box(ink, 40 - x, y, 23 + x * 2, 1);
    if (y < 120) box(ivory, 42 - x, y, 19 + x * 2, 1);
    if (y % 3 === 0) {
      box(shade, 43 - x, y, 1, 1);
      box(shade, 59 + x, y, 1, 1);
    }
  }
  const font = {
    I: [7, 2, 2, 2, 7], T: [7, 2, 2, 2, 2],
    D: [30, 27, 27, 27, 27, 27, 30], E: [31, 24, 24, 30, 24, 24, 31],
    P: [30, 27, 27, 30, 24, 24, 24], N: [17, 25, 25, 21, 19, 19, 17],
    S: [15, 24, 24, 14, 3, 3, 30],
  };
  function print(word, x, y, width, scale) {
    for (const letter of word) {
      font[letter].forEach((bits, j) => {
        for (let k = 0; k < width; k++) {
          if (bits & (1 << k)) box(ink, x + (width - k - 1) * scale, y + j * scale, scale, scale);
        }
      });
      x += (width + 1) * scale;
    }
  }
  print('IT', 45, 99, 3, 2);
  print('DEPENDS', 31, 111, 5, 1);
}

function model(id) {
  const scene = canvas();
  chassis(scene);
  head(scene, id, id ? poses[id].roll : 0);
  if (!id) {
    for (const mount of Object.values(mounts)) joint(scene.layer('pins'), mount);
  }
  return scene;
}

function portrait(id) {
  const scene = model(id);
  const pose = poses[id];
  for (const [index, side] of ['left', 'right'].entries()) {
    const grip = pose.grips[index];
    const contact = contacts(grip, pose.roll, side);
    arm(scene, side, pose[side], contact.wrist);
    if (grip === 'lens') magnifier(scene);
    if (grip === 'slip') question(scene);
    if (grip === 'stamp') stamp(scene);
    glove(scene, side, grip, contact);
  }
  if (id === 'inconclusive') receipt(scene);
  return scene;
}

module.exports = { model, portrait, poses };
