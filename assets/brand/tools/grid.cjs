const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');

const ids = ['idle', 'investigating', 'reviewing', 'concluded', 'inconclusive'];
const patch = (rows, x, y, w, h) => rows.slice(y, y + h).map(row => row.slice(x, x + w));

function checkFrame(id, rows) {
  assert.equal(rows[1], '....oiooooooooooot....', id + ' level case');
  assert.equal(rows[2], '...oiodddddddddootr...', id + ' right depth');
  assert.equal(rows[10].slice(9, 13), 'rrrr', id + ' neck');
  assert.equal(rows[12][4] + rows[12][17], 'oo', id + ' grid shoulders');
  assert.equal(rows[8].slice(14, 17), 'byb', id + ' dial');
  const brow = rows[3].slice(13, 15) + rows[4][12];
  assert.equal(brow, id === 'reviewing' ? 'yyy' : 'ddd', id + ' eyebrow');
  for (const x of id === 'investigating' ? [12] : [7, 12]) {
    assert.deepEqual(patch(rows, x, 5, 3, 2), ['yyy', 'dyd'], id + ' level lids');
  }

  // The receipt occludes exactly nine columns. Verify every other drive
  // pixel against fixed coordinates, even when all five frames change.
  const drive = ['.iiiiiimmmm.', 'mkkkkkmroagm', 'mmmmmmmroagm', '.hhhhhhhhhh.'];
  for (const [j, row] of drive.entries()) {
    const start = id === 'inconclusive' && j > 0 ? 9 : 0;
    assert.equal(rows[j + 11].slice(5 + start, 17), row.slice(start), id + ' drive and stripes');
  }
  if (id === 'inconclusive') {
    assert.deepEqual(patch(rows, 5, 12, 9, 4),
      ['pppITpppp', 'ppppppppp', 'pDEPENDSp', 'ppppppppp'], 'receipt paper');
  }
}

function checkMark(rows, idle) {
  assert.equal(rows[0], '.oiooooooooooo.', 'compact level top and glint');
  assert.equal(rows[1], 'ooddddddddddoot', 'compact upper glass');
  for (const row of rows.slice(2, 6)) assert.match(row, /^o[dy]{12}ot$/, 'compact vertical sides');
  assert.equal(rows[6], 'ooddddddddddyot', 'compact lower glass and dial');
  assert.equal(rows[7], '.ttttttttttttt.', 'compact level bottom');
  for (const [x, source] of [[3, 7], [8, 12]]) {
    assert.deepEqual(patch(rows, x, 3, 3, 2), patch(idle, source, 5, 3, 2), 'compact idle eyes');
  }
  assert.equal(rows.slice(0, 8).join('').match(/y/g).length, 9, 'two lids and one dial');
  assert.equal(rows[8], '.....rrrrr.....', 'compact centered stand');
  const stripes = idle[12].slice(12, 16);
  assert.deepEqual(rows.slice(9), ['...iiiim' + stripes + '...', '..mkkkkm' + stripes + 'm..',
    '...hhhhhhhhh...'], 'compact drive corners, slot and stripes');
}

// Check the small receipt text in both color treatments using relative
// luminance. The paper must remain lighter than the ink.
function checkReceiptInk({ p, k }) {
  function luminance(color) {
    const [r, g, b] = color.slice(1).match(/../g).map(hex => {
      const c = parseInt(hex, 16) / 255;
      return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  }
  assert((luminance(p) + 0.05) / (luminance(k) + 0.05) >= 4.5, 'receipt ink contrast');
}

function validate({ palette, monoInk, frames, compact, ...extra }) {
  assert.deepEqual(extra, {});
  assert.deepEqual(Object.keys(frames), ids);
  assert.equal(new Set(Object.values(frames).map(rows => rows.join('\n'))).size, ids.length);
  for (const [key, color] of Object.entries(palette)) {
    assert.match(key, /^[a-z]$/);
    assert.match(color, /^#[0-9a-f]{6}$/);
  }
  assert.match(monoInk, /^[a-z]+$/);
  for (const key of monoInk) assert(Object.hasOwn(palette, key), 'mono palette');
  assert(monoInk.includes('p') && !monoInk.includes('k'), 'receipt contrast');
  assert(monoInk.includes('y') && !monoInk.includes('d'), 'monochrome eyes');
  assert(['t', 'g'].every(key => monoInk.includes(key)) && !monoInk.includes('z'),
    'monochrome lens contrast');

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
    if (id !== 'compact') checkFrame(id, rows);
  }
  assert.deepEqual(patch(frames.investigating, 2, 5, 8, 4),
    ['tzpzzzzt', 'tzzzzzzt', 'tzyyyzzt', 'tzzyzzzt'], 'magnifier');
  assert.deepEqual(patch(frames.reviewing, 17, 6, 5, 6),
    ['ppppp', 'pkkkp', 'pppkp', 'ppkpp', 'ppppp', 'ipkpi'], 'question slip');
  assert.deepEqual(patch(frames.concluded, 0, 13, 4, 3), ['vvvv', 'kkkk', 'pppp'], 'stamp on paper');
  checkMark(compact, frames.idle);
  checkReceiptInk(palette);
}

function readArt() {
  const source = readFileSync('poses.json', 'utf8');
  const art = JSON.parse(source);
  validate(art);
  // The canonical spelling also excludes duplicate JSON keys.
  assert.equal(source, JSON.stringify(art, null, 2) + '\n', 'noncanonical poses.json');
  const paper = require('../source/on-paper.json');
  for (const [key, color] of Object.entries(paper)) {
    assert(Object.hasOwn(art.palette, key), 'unknown light proof color');
    assert.match(color, /^#[0-9a-f]{6}$/, 'light proof color');
  }
  checkReceiptInk({ ...art.palette, ...paper });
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

module.exports = { ids, validate, readArt, cells };
