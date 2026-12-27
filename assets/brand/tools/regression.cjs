// Independent visual landmarks. A new manifest alone must not bless drift.
const assert = require('node:assert/strict');
const { model, portrait } = require('../source/character.cjs');
const { size } = require('./pixels.cjs');

const at = (x, y) => y * size + x;

function corners({ masks }) {
  // Reflect each upright corner into the other three. The casting includes
  // the eight-pixel return on the right. The glass is inset independently.
  for (const [part, x, y, w, h, r] of [
    ['case', 12, 12, 104, 60, 14], ['screen', 21, 22, 71, 41, 7],
  ]) {
    for (let j = 0; j < r; j++) {
      for (let i = 0; i < r; i++) {
        const expected = Number(Math.hypot(i + 0.5 - r, j + 0.5 - r) <= r);
        for (const u of [x + i, x + w - 1 - i]) {
          for (const v of [y + j, y + h - 1 - j]) {
            assert.equal(masks[part][at(u, v)], expected, part + ' corner at ' + [u, v]);
          }
        }
      }
    }
  }
}

function checkPose(id, { masks, colors }) {
  function contact(a, b, minimum) {
    const count = masks[a].reduce((n, pixel, i) => n + (pixel & masks[b][i]), 0);
    assert(count >= minimum, id + ' contact ' + a + ' / ' + b);
  }

  for (const [side, x] of [['left', 32], ['right', 96]]) {
    const arm = side + 'Arm', hand = side + 'Hand';
    assert(masks[arm][at(x, 87)] && colors[at(x, 87)] === '#a83b16' &&
      colors[at(x - 2, 87)] === '#dc7925' && colors[at(x + 2, 87)] === '#dc7925',
      id + ' ' + side + ' shoulder');
    contact(arm, 'drive', 20);
    contact(hand, arm, 30);
    assert(masks[hand].some((v, i) => v && colors[i] === '#ffedbc'), id + ' visible ' + hand);
  }

  const [left, right] = {
    idle: ['case', 'rest'], investigating: ['lens', 'rest'], reviewing: ['case', 'slip'],
    concluded: ['stamp', 'case'], inconclusive: ['case', 'case'],
  }[id];
  contact('leftHand', left, 80);
  if (right === 'rest') {
    assert(masks.rightHand[at(109, 111)] && !masks.rightHand[at(109, 112)], id + ' resting glove');
  } else {
    contact('rightHand', right, 60);
  }

  if (id === 'investigating') contact('lens', 'eyes', 60);
  if (id === 'reviewing') {
    assert(colors[at(111, 73)] === '#ffedbc' && colors[at(111, 75)] === '#301a14' &&
      !masks.rightHand[at(111, 75)], 'visible question mark dot');
  }
  if (id === 'concluded') contact('stamp', 'paper', 40);
  if (id === 'inconclusive') contact('receipt', 'drive', 100);
  for (const [n, color] of ['#a83b16', '#fa6d16', '#ffb524', '#327975'].entries()) {
    assert.equal(colors[at(71 + n * 6, 92)], color, id + ' drive stripe ' + n);
  }
}

function testRegressions() {
  const upright = model();
  corners(upright);
  upright.masks.case[at(12, 12)] = 1;
  assert.throws(() => corners(upright), /case corner/);
  const idle = portrait('idle');
  idle.colors[at(32, 87)] = null;
  assert.throws(() => checkPose('idle', idle), /shoulder/);
  const review = portrait('reviewing');
  review.masks.slip.fill(0);
  assert.throws(() => checkPose('reviewing', review), /rightHand \/ slip/);
  console.log('Rejected squared corner, displaced shoulder and lost grip');
}

module.exports = { corners, checkPose, testRegressions };
