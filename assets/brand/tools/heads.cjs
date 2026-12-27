// Offline comparisons. level.json contains only the occupied rectangles of
// the four head layers at a5c7626. Review had a different pair of eyes.
// Keep these fixtures independent of both the drawing and the manifest.
const assert = require('node:assert/strict');
const { hash } = require('node:crypto');
const { layer, rgba } = require('./pixels.cjs');
const { previous, changes } = require('./shoulders.cjs');
const level = require('./level.json');
const baseline = require('./baselines.json');

const head = ['case', 'glass', 'eyes', 'dial'];

function registered(id, layers) {
  // The four head layers sit above the arms, drive and neck, below props
  // and gloves. Hash every other grid in paint order, even hidden pixels.
  const names = Object.keys(layers);
  assert.deepEqual(names.slice(4, 8), head, id + ' head layer order');
  const body = Object.fromEntries(Object.entries(layers).filter(([name]) => !head.includes(name)));
  assert.equal(hash('sha256', JSON.stringify(body)), baseline.poses[id].nonHead, id + ' non-head layers at a5c7626');

  const result = {};
  for (const name of names) {
    if (head.includes(name)) {
      const key = id === 'reviewing' && name === 'eyes' ? 'reviewEyes' : name;
      const { x, y, rows } = level[key];
      layer(result, name).sprite(x, y, rows);
    } else {
      result[name] = layers[name];
    }
  }
  assert.equal(hash('sha256', rgba(result)), baseline.poses[id].registered, id + ' registered at a5c7626');
  return result;
}

function compare(id, layers, pixels) {
  const expected = baseline.poses[id];
  const reference = registered(id, layers);
  const before = rgba(reference);

  // Only the former caps → registered comparison uses the shoulder mask.
  const shoulders = changes(id, rgba(previous(id, reference)), before);
  assert.deepEqual(shoulders, expected.shoulders, id + ' historical shoulder counts');

  assert.equal(hash('sha256', pixels), expected.rgba, id + ' approved portrait');
  let changed = 0;
  for (let i = 0; i < before.length; i += 4) {
    if (before.readUInt32BE(i) !== pixels.readUInt32BE(i)) changed++;
  }
  assert.equal(changed, expected.headDelta, id + ' head changes from a5c7626');
  return shoulders[0] + shoulders[1];
}

module.exports = { registered, compare };
