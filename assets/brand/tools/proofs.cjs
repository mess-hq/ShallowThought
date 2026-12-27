// Capture a fixed specimen in a real terminal emulator. No product entry point.
const { chromium } = require('playwright-core');
const { mkdirSync } = require('node:fs');
const { join } = require('node:path');
const assert = require('node:assert/strict');
const { cells, ids } = require('./grid.cjs');
const { sheets } = require('./sheets.cjs');
const paper = require('../source/on-paper.json');

const themes = {
  light: { background: '#f6ebcf', foreground: '#342219' },
  dark: { background: '#1b2323', foreground: '#ffecc9' },
  mono: { background: '#ffffff', foreground: '#111111' },
};

function portraits({ palette, monoInk, frames, compact }, mode) {
  const mono = mode === 'mono';
  function color(key, plane) {
    if (key === '.') return plane + 9;
    const rgb = palette[key].slice(1).match(/../g).map(hex => parseInt(hex, 16));
    return [plane + 8, 2, ...rgb].join(';');
  }
  function portrait(rows) {
    return cells(rows, mono && monoInk).map(line => line.map(([glyph, ink, paper]) => {
      if (mono) return ink === '.' && paper === '+' ? '\x1b[7m' + glyph + '\x1b[0m' : glyph;
      return `\x1b[${color(ink, 30)};${color(paper, 40)}m${glyph}`;
    }).join('') + '\x1b[0m');
  }
  return Object.fromEntries(Object.entries({ ...frames, compact })
    .map(([id, rows]) => [id, portrait(rows)]));
}

function specimen(art, mode) {
  const poses = portraits(art, mode);
  const lines = ids.map(id => poses[id]);
  const mark = poses.compact;
  const fallback = ['', 'TEXT ONLY', '', 'Shallow Thought   MESS',
    'Record unavailable. The evidence file is missing.', 'Select another record.'];
  return [
    '',
    '  ' + ('Shallow Thought    /    ' + mode.toUpperCase()).padEnd(116) + 'MESS',
    '',
    ...lines[0].map((_, y) => '   ' + lines.map(p => p[y]).join('  ')),
    '',
    '   ' + ids.map(id => id.padStart(11 + Math.floor(id.length / 2)).padEnd(22)).join('  '),
    '',
    '  ' + '─'.repeat(120),
    '',
    ...mark.map((line, y) => '      ' + line + '     ' + (y === 2 ? 'COMPACT   15 x 6' : '').padEnd(28) + fallback[y]),
    '',
  ];
}

function examples(art, withArt) {
  const { concluded, inconclusive, compact } = portraits(art, 'dark');
  const columns = (...parts) => '  ' + parts.map(text => text.padEnd(40)).join('');
  return [
    '', '  EXAMPLES    /    Report progress every 32 files?'.padEnd(118) + 'MESS',
    '', '  Require 10 paired scans per layout, identical paths and sizes, and at least 5% lower median CPU time on each.',
    '',
    ...(withArt ? concluded.map((line, y) => ' '.repeat(10) + line + ' '.repeat(18) +
      inconclusive[y] + ' '.repeat(21) + (compact[y - 1] ?? '')).concat('') : []),
    columns('REJECT THE CHANGE', 'INCONCLUSIVE', 'RECORD UNAVAILABLE'),
    '',
    columns('10 pairs each. Paths and sizes match.', 'Only 7 wide pairs before timeout.', 'The evidence file is missing.'),
    columns('Deep   1250 to 1100 ms   -12%', 'The sample is incomplete.', 'No result can be checked.'),
    columns('Wide   1000 to 1060 ms    +6%', 'The question remains open.', ''),
    '',
    columns('Keep the current behavior.', 'Collect ten complete pairs.', 'Select another record.'),
    '',
  ];
}

// One capture supplies both columns of the design sheet. Leave room for
// a 4 × 2 seal before MESS and a two-column gutter after each portrait.
function comparison(art, mode) {
  const frames = portraits(art, mode);
  const samples = {
    idle:          ['Ready', 'No active investigation.', 'Ask a question'],
    investigating: ['Investigating', '7 of 10 wide pairs complete.', 'View progress'],
    reviewing:     ['Reviewing', 'Do the file lists match?', 'Inspect the evidence'],
    concluded:     ['Concluded · reject', 'Wide scans used 6% more CPU.', 'Keep the current behavior'],
    inconclusive:  ['Inconclusive', 'Only 7 pairs before timeout.', 'Collect 10 complete pairs'],
  };
  const accent = mode === 'light' ? '164;58;21' : '255;182;66';
  const lines = [];
  for (const id of ids) {
    const [state, reason, action] = samples[id];
    const copy = ['Shallow Thought         MESS', 'Sweep #92', '', state, reason, '', '> ' + action, ''];
    if (lines.length) lines.push('');
    for (const [y, words] of copy.entries()) {
      assert(words.length <= 28, id + ' sample width');
      const text = words.padEnd(28);
      const label = y === 3 ? '\x1b[1;38;2;' + accent + 'm' + text + '\x1b[0m' : text;
      lines.push(frames[id][y] + '  ' + label);
    }
  }
  return lines;
}

const specimenSize = { cols: 124, fontSize: 16.61, lineHeight: 1.05, width: 10, height: 19 };
const comparisonSize = { cols: 52, fontSize: 19.94, lineHeight: 1, width: 12, height: 24 };

async function capture(page, path, lines, theme, receipt, size = specimenSize) {
  await page.evaluate(async ({ lines, theme, receipt, size }) => {
    document.body.replaceChildren();
    const term = new Terminal({
      cols: size.cols, rows: lines.length, theme, fontFamily: 'DejaVu Sans Mono',
      fontSize: size.fontSize, lineHeight: size.lineHeight, scrollback: 0,
    });
    term.open(document.body);
    await new Promise(done => term.write('\x1b[?25l' + lines.join('\r\n'), done));
    for (const [y, line] of lines.entries()) {
      const row = term.buffer.active.getLine(y);
      const expected = line.replace(/\x1b\[[0-9;]+m/g, '');
      if (row.isWrapped || row.translateToString(true).trimEnd() !== expected.trimEnd())
        throw new Error('Unexpected terminal content on line ' + (y + 1));
      for (let x = 0; x < expected.length; x++) {
        if (row.getCell(x).getWidth() !== 1) throw new Error('Non-unit cell width');
      }
    }
    if (receipt) {
      // Check the actual emulator buffer at the two letter positions.
      for (const [label, x, y] of [['IT', 107, 9], ['DEPENDS', 105, 10]]) {
        const row = term.buffer.active.getLine(y);
        for (const [i, letter] of [...label].entries()) {
          const cell = row.getCell(x + i);
          const contrast = receipt.mono ? cell.isInverse() :
            cell.getFgColor() === receipt.ink && cell.getBgColor() === receipt.paper;
          if (cell.getChars() !== letter || !contrast) throw new Error('Unreadable receipt ' + label);
        }
      }
    }
    await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
    const screen = document.querySelector('.xterm-screen').getBoundingClientRect();
    const rows = [...document.querySelectorAll('.xterm-rows > div')];
    if (screen.width !== size.cols * size.width || screen.height !== size.height * lines.length ||
        rows.length !== lines.length ||
        rows.some((row, i) => row.getBoundingClientRect().y !== screen.y + i * size.height)) {
      throw new Error('Unexpected terminal geometry ' + screen.width + ' × ' + screen.height);
    }
    window.proofTerminal = term;
  }, { lines, theme, receipt, size });
  const bytes = await page.locator('.xterm-screen').screenshot({ path });
  await page.evaluate(() => window.proofTerminal.dispose());
  return bytes;
}

async function proofs(root, art) {
  const dir = join(root, 'proofs');
  mkdirSync(dir, { recursive: true });
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || '/usr/bin/chromium' });
  try {
    const page = await browser.newPage({ offline: true, viewport: { width: 1400, height: 1400 } });
    const light = { ...art.palette, ...paper };
    const layouts = {};
    await page.setContent('<style>body { margin:0 }</style>');
    await page.addStyleTag({ path: require.resolve('@xterm/xterm/css/xterm.css') });
    await page.addScriptTag({ path: require.resolve('@xterm/xterm') });
    for (const [mode, theme] of Object.entries(themes)) {
      const palette = mode === 'light' ? light : art.palette;
      const sample = specimen({ ...art, palette }, mode);
      await capture(page, join(dir, mode + '.png'), sample, theme, {
        mono: mode === 'mono', ink: parseInt(palette.k.slice(1), 16), paper: parseInt(palette.p.slice(1), 16),
      });
      if (mode !== 'mono') {
        const lines = comparison({ ...art, palette }, mode);
        layouts[mode] = await capture(page, undefined, lines, theme, null, comparisonSize);
      }
    }
    const plain = examples(art, false);
    assert(plain.every(line => /^[ -~]*$/.test(line)), 'text fallback must be printable without styles');
    // Read each example independently, with every art row removed.
    for (const [i, parts] of [
      ['REJECT THE CHANGE', '+6%', 'Keep the current behavior.'],
      ['INCONCLUSIVE', 'Only 7 wide pairs before timeout.', 'Collect ten complete pairs.'],
      ['RECORD UNAVAILABLE', 'The evidence file is missing.', 'Select another record.'],
    ].entries()) {
      const column = plain.slice(5).map(line => line.slice(2 + i * 40, 42 + i * 40));
      for (const part of parts) assert(column.some(line => line.includes(part)), 'missing text ' + part);
    }
    await capture(page, join(dir, 'examples.png'), examples(art, true), themes.dark);
    await capture(page, join(dir, 'text.png'), plain, themes.dark);
    await sheets(page, root, art, light, layouts);
  } finally {
    await browser.close();
  }
}

module.exports = { proofs };
