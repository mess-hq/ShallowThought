const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const fs = require('node:fs');
const { tmpdir } = require('node:os');
const { join } = require('node:path');
const { ids, exportPoses, checkExports } = require('./export.cjs');
const { testRegressions } = require('./regression.cjs');
const { readArt, validate, cells } = require('./grid.cjs');

process.chdir(join(__dirname, '..'));
const art = readArt();
const proofNames = ['illustrations', 'construction', 'light', 'dark', 'mono', 'examples'];

function manifest(root) {
  checkExports(join(root, 'exports'));
  const lines = ['path\tdimensions\tbytes\tsha256'];
  function record(dir, path) {
    const data = fs.readFileSync(join(dir, path));
    let size = '-';
    if (path.endsWith('.png')) size = data.readUInt32BE(16) + 'x' + data.readUInt32BE(20);
    if (path.endsWith('.svg')) size = data.toString().match(/viewBox="0 0 (\d+ \d+)"/)[1].replace(' ', 'x');
    lines.push([path, size, data.length, createHash('sha256').update(data).digest('hex')].join('\t'));
  }
  record('.', 'poses.json');
  for (const file of fs.readdirSync('source').sort()) record('.', 'source/' + file);
  for (const id of ids) record(root, 'exports/' + id + '.png');
  for (const name of proofNames) record(root, 'proofs/' + name + '.png');
  return lines.join('\n') + '\n';
}

function testInputs(tmp) {
  for (const [id, rows] of Object.entries({ ...art.frames, compact: art.compact })) {
    for (const mono of [false, true]) {
      const lines = cells(rows, mono && art.monoInk);
      assert.equal(lines.length, id === 'compact' ? 6 : 8);
      for (const line of lines) assert.equal(line.length, id === 'compact' ? 15 : 22);
      if (id === 'inconclusive') {
        const receipt = lines.slice(-2).map(line => line.map(c => c[0]).join('').replace(/[^A-Z]/g, ''));
        assert.deepEqual(receipt, ['IT', 'DEPENDS']);
      }
    }
  }

  function rejects(name, mutate, reason) {
    const copy = structuredClone(art);
    mutate(copy);
    assert.throws(() => validate(copy), reason, name);
    console.log('Rejected ' + name);
  }
  rejects('short row', a => a.frames.idle[0] = '.'.repeat(21), /width/);
  rejects('unknown color', a => delete a.palette.d, /palette/);
  rejects('wrong letter', a => a.frames.inconclusive[12] = a.frames.inconclusive[12].replace('IT', 'IS'), /receipt/);
  rejects('missing paper', a => a.frames.inconclusive[15] = '.'.repeat(22), /receipt/);
  rejects('escape byte', a => a.compact[0] = '\x1b' + a.compact[0].slice(1), /printable ASCII/);
  rejects('moved grid shoulder', a => a.frames.idle[11] = a.frames.idle[11].replace('a', 'o'), /grid shoulder/);
  rejects('stray brow', a => a.frames.investigating[2] = a.frames.investigating[2].replace('ddoo', 'yyoo'), /eyebrow/);
  rejects('filled lens', a => a.monoInk += 'z', /monochrome lens/);
  testRegressions();
  for (const id of ids.slice(1)) fs.copyFileSync('exports/' + id + '.png', join(tmp, id + '.png'));
  assert.throws(() => checkExports(tmp), /export set/);
  console.log('Rejected missing export');
}

async function build(root) {
  const { proofs } = require('./proofs.cjs');
  exportPoses(join(root, 'exports'));
  await proofs(root, art);
  return manifest(root);
}

async function main(command) {
  if (command === 'build') {
    fs.writeFileSync('manifest.tsv', await build('.'));
    return;
  }
  if (command === 'export') return exportPoses('exports');
  assert(['check', 'verify'].includes(command), 'Use check, export, build or verify');
  const expected = fs.readFileSync('manifest.tsv', 'utf8');
  assert.equal(manifest('.'), expected, 'committed assets differ from manifest');
  const tmp = fs.mkdtempSync(join(tmpdir(), 'brand-'));
  try {
    testInputs(tmp);
    if (command === 'verify') {
      for (const dir of ['first', 'second']) {
        assert.equal(await build(join(tmp, dir)), expected, dir + ' build differs from manifest');
        console.log('Matched ' + dir + ' clean build to checked-in hashes');
      }
    }
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
  console.log('Validated five portraits, compact mark, proofs and manifest');
}

main(process.argv[2]);
