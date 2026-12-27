// The comparison target is the registered artwork immediately before option B,
// distinct from the old fitted exports at d4a5f5a. Freeze decoded RGBA, so a
// different PNG compressor cannot change the reference.
const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { layer, rgba } = require('./pixels.cjs');

const registered = {
  idle: '31f72f61fd5828c61b966a90dacc1d4bac0ca3a3db5375d780ca091a9bec4378',
  investigating: '833e3f4ed03f492a45cc6665a67ef078eb12e5dd6409823c2b28ec47ce793de0',
  reviewing: 'b88cf2c7952de43e5249aadaaaa5425471a660b4d817e4d4cc10ac9c1bcbc32d',
  concluded: '741dd6841f2b20ae4c2b3684d2955ba60fb67f58ef0ea6814c03d798821a5186',
  inconclusive: 'b22b1c83dfb18b430bfd8a0ead1265c33bad3c2a38f1c6b7e18d477df08866d1',
};

// Proof only. Reapply the old stacking order and the two former caps instead
// of storing a second set of portraits. Require the exact frozen result.
function previous(id, { drive, neck, leftArm, rightArm, ...rest }) {
  const base = { drive, neck, leftArm, rightArm };
  const caps = layer(base, 'formerCaps');
  for (const x of [14, 45]) {
    caps.sprite(x, 44, ['.kkk.', 'kiaak', 'karak', 'kaaak', '.kkk.']);
  }
  const before = { ...base, ...rest };
  const hash = createHash('sha256').update(rgba(before)).digest('hex');
  assert.equal(hash, registered[id], id + ' no longer matches the registered reference');
  return before;
}

function changes(id, before, after) {
  const counts = [0, 0];
  assert.equal(before.length, 512 * 512 * 4);
  assert.equal(after.length, before.length);
  for (let i = 0; i < before.length; i += 4) {
    if (before.readUInt32BE(i) === after.readUInt32BE(i)) continue;
    const x = Math.floor((i / 4 % 512) / 8);
    const y = Math.floor(i / (4 * 512 * 8));
    const side = [14, 45].findIndex(left => x >= left && x < left + 5);
    assert(side >= 0 && y >= 44 && y <= 48, id + ' outside shoulder windows at ' + [x, y]);
    counts[side]++;
  }
  assert(counts.every(count => count > 0), id + ' must change both shoulders');
  return counts;
}

module.exports = { previous, changes };
