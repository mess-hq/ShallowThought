const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { ids } = require('./export.cjs');

function validate({ palette, monoInk, frames, compact, ...extra }) {
  assert.deepEqual(extra, {});
  assert.deepEqual(Object.keys(frames), ids);
  assert.equal(new Set(Object.values(frames).map(rows => rows.join('\n'))).size, 5);
  for (const [key, color] of Object.entries(palette)) {
    assert.match(key, /^[a-z]$/);
    assert.match(color, /^#[0-9a-f]{6}$/);
  }
  assert.match(monoInk, /^[a-z]+$/);
  for (const key of monoInk) assert(Object.hasOwn(palette, key), 'mono palette');
  assert(monoInk.includes('p') && !monoInk.includes('k'), 'receipt contrast');

  for (const [id, rows] of Object.entries({ ...frames, compact })) {
    const [width, height] = id === 'compact' ? [15, 12] : [22, 16];
    assert(Array.isArray(rows) && rows.length === height, id + ' height');
    for (const [y, row] of rows.entries()) {
      const at = id + ' row ' + (y + 1);
      assert.match(row, /^[ -~]+$/, at + ' printable ASCII');
      assert.equal(row.length, width, at + ' width');
      for (const [x, key] of [...row].entries()) {
        const letter = id === 'inconclusive' &&
          (y === 12 ? 'IT'[x - 8] : y === 14 && 'DEPENDS'[x - 6]);
        if (letter) {
          assert(key === letter && rows[y + 1][x] === 'p', at + ' receipt');
        } else {
          assert(key === '.' || Object.hasOwn(palette, key), at + ' palette');
        }
      }
    }
    if (id === 'compact') continue;
    assert(rows[11][4] === 'a' && rows[11][17] === 'a', id + ' grid shoulder');
    assert.equal(rows[11].slice(12, 16), 'roag', id + ' grid stripes');
    assert.equal(rows[9].slice(9, 13), 'rrrr', id + ' neck');
    assert.equal(rows[0], '....ooooooooooooor....', id + ' casing');
    const brow = rows[2].slice(13, 15) + rows[3][12];
    assert.equal(brow, id === 'reviewing' ? 'yyy' : id === 'idle' ? 'ddy' : 'ddd',
      id + ' eyebrow and eyelid');
    if (id !== 'inconclusive') assert.equal(rows[12].slice(6, 11), 'kkkkk', id + ' slot');
  }
  assert.deepEqual(frames.investigating.slice(4, 7).map(row => row.slice(2, 10)),
    ['tlgzzzgt', 'tgzyyyzt', 'tgzzyzzt'], 'magnifier');
  assert(['t', 'g', 'y'].every(key => monoInk.includes(key)) && !monoInk.includes('z'),
    'monochrome lens contrast');
}

function readArt() {
  const source = readFileSync('poses.json', 'utf8');
  const art = JSON.parse(source);
  validate(art);
  // The canonical spelling also excludes duplicate JSON keys.
  assert.equal(source, JSON.stringify(art, null, 2) + '\n', 'noncanonical poses.json');
  return art;
}

// Only for still proofs. Every tuple is [printable glyph, ink, paper].
// Monochrome uses inverse video for receipt type and cuts out the screen.
function cells(rows, monoInk) {
  const pixel = key => monoInk ? (monoInk.includes(key) ? '+' : '.') : key;
  const lines = [];
  for (let y = 0; y < rows.length; y += 2) {
    const line = [...rows[y]].map((top, x) => {
      if (/[A-Z]/.test(top)) return [top, pixel('k'), pixel('p')];
      const a = pixel(top), b = pixel(rows[y + 1][x]);
      if (a === b) return [a === '.' ? ' ' : '█', a, b];
      return a === '.' ? ['▄', b, '.'] : ['▀', a, b];
    });
    assert.match(line.map(([glyph]) => glyph).join(''), /^[ ▀▄█A-Z]+$/);
    assert.equal(line.length, rows[0].length);
    lines.push(line);
  }
  return lines;
}

module.exports = { validate, readArt, cells };
