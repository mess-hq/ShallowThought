const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const fs = require('node:fs');
const { tmpdir } = require('node:os');
const { join } = require('node:path');
const { exportPoses, checkExports } = require('./export.cjs');
const { ids, readArt } = require('./grid.cjs');
const { testInputs } = require('./test.cjs');

process.chdir(join(__dirname, '..'));
const art = readArt();
const proofNames = [
  'illustrations', 'construction', 'registration', 'shoulders', 'heads', 'contacts', 'grids',
  'terminal-light', 'terminal-dark', 'light', 'dark', 'mono', 'examples', 'text',
];

function manifest(root) {
  checkExports(join(root, 'exports'), art);
  assert.deepEqual(fs.readdirSync(join(root, 'proofs')).sort(),
    proofNames.map(name => name + '.png').sort(), 'proof set');
  const lines = ['path\tdimensions\tbytes\tsha256\ttransparency'];
  function record(dir, path, transparency = '-') {
    const data = fs.readFileSync(join(dir, path));
    let size = '-';
    if (path.endsWith('.png')) size = data.readUInt32BE(16) + 'x' + data.readUInt32BE(20);
    if (path.endsWith('.svg')) size = data.toString().match(/viewBox="0 0 (\d+ \d+)"/)[1].replace(' ', 'x');
    lines.push([path, size, data.length, createHash('sha256').update(data).digest('hex'), transparency].join('\t'));
  }
  record('.', 'poses.json');
  for (const file of fs.readdirSync('source').sort()) record('.', 'source/' + file);
  record('.', 'tools/baselines.json');
  record('.', 'tools/level.json');
  for (const id of ids) record(root, 'exports/' + id + '.png', 'binary');
  record(root, 'exports/MESS-sunburst.png', 'graded');
  record(root, 'exports/small-mark.svg', 'binary');
  for (const name of proofNames) record(root, 'proofs/' + name + '.png');
  return lines.join('\n') + '\n';
}

async function build(root) {
  const { proofs } = require('./proofs.cjs');
  exportPoses(join(root, 'exports'), art);
  await proofs(root, art);
  return manifest(root);
}

async function main(command) {
  if (command === 'build') {
    fs.writeFileSync('manifest.tsv', await build('.'));
    return;
  }
  if (command === 'export') return exportPoses('exports', art);
  assert(['check', 'verify'].includes(command), 'Use check, export, build or verify');
  const expected = fs.readFileSync('manifest.tsv', 'utf8');
  assert.equal(manifest('.'), expected, 'committed assets differ from manifest');
  const tmp = fs.mkdtempSync(join(tmpdir(), 'brand-'));
  try {
    testInputs(tmp, art);
    if (command === 'verify') {
      for (const dir of ['first', 'second']) {
        assert.equal(await build(join(tmp, dir)), expected, dir + ' build differs from manifest');
        console.log('Matched ' + dir + ' clean build to checked-in hashes');
      }
    }
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
  console.log('Validated five portraits and grids, Ministry seal, compact mark, proofs and manifest');
}

main(process.argv[2]);
