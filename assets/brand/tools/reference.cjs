// Recreate d4a5f5a for the registration sheet, even in a source archive
// with no Git history. The product exporter never fits or trims a pose.
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const { createHash } = require('node:crypto');
const layout = require('../source/pose-layout.json');

const hashes = {
  idle: '49e67e0128200e0fa09eb78ecc60007f876d47cfbaa4d85d7eb7cd80f6dcec8a',
  investigating: '5d97f14a1b96d1edd384fa13dddfe18767d0d8bf1980119686c9fde8bde30cb8',
  reviewing: '2a5f58e758ef20abb87491b5f8b8daa0a1729880cf7b6b9b4efb9727d7c889f5',
  concluded: '9a1c48972e85c29482866dbc8289ed83a7ede202832a025d66cea2c845e2350b',
  inconclusive: '43556775f634bbcf062ff4e7b8ae6c5b6dd9e6b7c94c100d3874ce134940b005',
};

function reference(id) {
  const { file, translateX, viewBox, outline, holes = [] } = layout[id];
  assert(['poses.png', 'it-depends.png', 'investigating.png'].includes(file));
  const [x, y, w, h] = viewBox;
  const args = ['source/' + file];
  if (file === 'poses.png') {
    // Draw in each sheet cell's local coordinates. Keying out charcoal
    // would punch through the screen and the dark outline of the gloves.
    args.push('-crop', '724x724+' + -translateX + '+0', '+repage',
      '(', '-size', '724x724', 'xc:black');
    for (const [fill, paths] of [['white', outline], ['black', holes]]) {
      for (const path of paths) {
        assert(/^[MLHVZ 0-9]+$/.test(path));
        args.push('-fill', fill, '-draw', "path '" + path + "'");
      }
    }
    args.push('-alpha', 'off', ')', '-compose', 'CopyOpacity', '-composite', '-compose', 'Over');
  } else {
    // The transparent originals have low-alpha noise beyond the outlines.
    args.push('-channel', 'A', '-level', '10%,97%', '+channel');
  }
  const png = execFileSync('magick', [...args, '-crop', `${w}x${h}+${x}+${y}`, '+repage',
    '-background', 'none', '-alpha', 'background', '-trim', '+repage',
    '-filter', 'Triangle', '-resize', '464x464', '-gravity', 'center',
    '-extent', '512x512', '-strip', '-define', 'png:exclude-chunks=all',
    'PNG32:-']);
  assert.equal(createHash('sha256').update(png).digest('hex'), hashes[id], id + ' at d4a5f5a');
  return png;
}

module.exports = { reference };
