// Capture a fixed specimen in a real terminal emulator. No product entry point.
const { chromium } = require('playwright-core');
const { mkdirSync, readFileSync } = require('node:fs');
const { join } = require('node:path');
const { cells } = require('./grid.cjs');
const { ids } = require('./export.cjs');

const themes = {
  light: { background: '#fff9ed', foreground: '#342219' },
  dark: { background: '#222323', foreground: '#ffecc9' },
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
    'Record unavailable. Select another record.', ''];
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

function examples(art) {
  const { concluded, inconclusive, compact } = portraits(art, 'dark');
  const columns = (...parts) => '  ' + parts.map(text => text.padEnd(40)).join('');
  return [
    '', '  EXAMPLES    /    Report progress every 32 files?'.padEnd(118) + 'MESS',
    '', '  Require 10 paired scans per layout, identical paths and sizes, and at least 5% lower median CPU time on each.',
    '',
    ...concluded.map((line, y) => ' '.repeat(10) + line + ' '.repeat(18) +
      inconclusive[y] + ' '.repeat(21) + (compact[y - 1] ?? '')),
    '',
    columns('REJECT THE CHANGE', 'INCONCLUSIVE', 'RECORD UNAVAILABLE'),
    '',
    columns('10 pairs each. Paths and sizes match.', 'Only 7 wide pairs before timeout.', 'The evidence file is missing.'),
    columns('Deep   1250 to 1100 ms   -12%', 'The sample is incomplete.', 'No result can be checked.'),
    columns('Wide   1000 to 1060 ms    +6%', 'The question remains open.', 'Select another record.'),
    '',
  ];
}

async function capture(page, path, lines, theme) {
  await page.evaluate(async ({ lines, theme }) => {
    document.body.replaceChildren();
    const term = new Terminal({
      cols: 124, rows: lines.length, theme, fontFamily: 'DejaVu Sans Mono',
      // Integral 10 x 19 cells keep block edges aligned at device scale 1.
      fontSize: 16.61, lineHeight: 1.05, scrollback: 0,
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
    await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
    window.proofTerminal = term;
  }, { lines, theme });
  await page.locator('.xterm-screen').screenshot({ path });
  await page.evaluate(() => window.proofTerminal.dispose());
}

function data(path, mime = 'image/png') {
  return 'data:' + mime + ';base64,' + readFileSync(path).toString('base64');
}

async function proofs(root, art) {
  const dir = join(root, 'proofs');
  mkdirSync(dir, { recursive: true });
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || '/usr/bin/chromium' });
  try {
    const page = await browser.newPage({ offline: true, viewport: { width: 1400, height: 900 } });
    const seal = data('source/MESS-sunburst.svg', 'image/svg+xml');
    const poses = ids.map(id => `<section><img width="208" height="208"
      src="${data(join(root, 'exports', id + '.png'))}"><div>${id}</div></section>`).join('');
    await page.setContent(`<style>
      body { margin:0; font: 16px "DejaVu Sans Mono" }
      main { width:1200px }
      article { padding:20px 20px 25px }
      header { display:flex; align-items:center; gap:14px; margin:0 16px 5px }
      b { margin-right:auto; font-size:19px }
      section { display:inline-block; width:20%; text-align:center }
      </style><main>${[themes.light, themes.dark].map(t => `
        <article style="background:${t.background};color:${t.foreground}">
          <header><b>Shallow Thought</b>Ministry of Extremely Serious Science<img src="${seal}"></header>
          ${poses}</article>`).join('')}</main>`);
    await page.locator('main').screenshot({ path: join(dir, 'illustrations.png') });
    await page.addStyleTag({ path: require.resolve('@xterm/xterm/css/xterm.css') });
    await page.addScriptTag({ path: require.resolve('@xterm/xterm') });
    for (const [mode, theme] of Object.entries(themes)) {
      await capture(page, join(dir, mode + '.png'), specimen(art, mode),
        mode === 'light' ? { ...theme, background: '#dfe8ee' } : theme);
    }
    await capture(page, join(dir, 'examples.png'), examples(art), themes.dark);
  } finally {
    await browser.close();
  }
}

module.exports = { proofs };
