// Offline plates use the same browser as the terminal captures. All images
// come from local files or the named layers used to paint the exports.
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { hands, model, portrait, poses } = require('../source/character.cjs');
const { png } = require('./export.cjs');
const { ids } = require('./grid.cjs');
const { layer, rgba } = require('./pixels.cjs');
const { reference } = require('./reference.cjs');
const { changes, previous } = require('./shoulders.cjs');
const { registered } = require('./heads.cjs');
const baseline = require('./baselines.json');

const paper = '#f6ebcf', ink = '#352219', teal = '#20534e', rust = '#a43a15';
const dark = '#1b2323', cream = '#fff9ec', gold = '#ffb642';
const data = (bytes, type = 'png') => 'data:image/' + type + ';base64,' + bytes.toString('base64');
const rect = (x, y, w, h, fill) => `<rect x="${x}" y="${y}" width="${w}" height="${h}" fill="${fill}"/>`;
const text = (x, y, label, color = ink, style = 'label', anchor = 'start') =>
  `<text x="${x}" y="${y}" fill="${color}" class="${style}" text-anchor="${anchor}">${label}</text>`;
const line = (d, color, dash = 'none', width = 2) =>
  `<path d="${d}" fill="none" stroke="${color}" stroke-width="${width}" stroke-dasharray="${dash}"/>`;
const image = (src, x, y, w, h = w, opacity = 1) =>
  `<image href="${src}" x="${x}" y="${y}" width="${w}" height="${h}" opacity="${opacity}"/>`;
const row = draw => ids.map((id, i) => draw(id, 40 + i * 256, i)).join('');
const names = y => row((id, x) => text(x + 128, y, id.toUpperCase(), ink, 'label', 'middle'));
const cross = (x, y) => {
  const path = `M${x - 5} ${y - 5}l10 10m0 -10l-10 10`;
  return line(path, cream, 'none', 6) + line(path, rust, 'none', 3);
};

function sheet(title, height, body) {
  const seal = data(readFileSync('source/MESS-sunburst.svg'), 'svg+xml');
  return `<style>
    body { margin:0 }
    svg { display:block }
    image { image-rendering:pixelated }
    .label { font:bold 17px 'DejaVu Sans Mono'; letter-spacing:0.6px }
    .detail { font:16px 'DejaVu Sans Mono'; white-space:pre }
    .prose { font:19px 'DejaVu Sans' }
    .title { font:bold 34px 'DejaVu Serif' }
  </style><svg id="sheet" xmlns="http://www.w3.org/2000/svg" width="1360" height="${height}">
    <defs>
      <pattern id="checks" patternUnits="userSpaceOnUse" width="32" height="32">
        ${rect(0, 0, 32, 32, cream)}${rect(0, 0, 16, 16, '#f1e6ce')}${rect(16, 16, 16, 16, '#f1e6ce')}
      </pattern>
      <pattern id="grid" patternUnits="userSpaceOnUse" width="8" height="8">
        ${line('M0 8V0H8', '#d4be99', 'none', 1)}
      </pattern>
    </defs>
    ${rect(0, 0, 1360, height, paper)}${rect(0, 0, 1360, 72, ink)}
    ${image(seal, 40, 16, 40)}${text(96, 43, 'MESS   /   SHALLOW THOUGHT', cream)}
    ${text(1320, 43, 'BRAND.1a   /   ' + title, gold, 'label', 'end')}
    ${['#b43814', '#f96c13', gold, '#3e7972'].map((c, i) => rect(i * 340, 72, 340, 6, c)).join('')}
    ${body}
  </svg>`;
}

function illustrations(files) {
  return sheet('PRODUCT PORTRAITS', 886,
    text(40, 137, 'One machine, five assignments', ink, 'title') +
    text(1320, 134, 'TRANSPARENT   /   512 × 512', teal, 'label', 'end') +
    rect(0, 166, 1360, 290, cream) +
    row((id, x) => image(files[id], x, 158, 256)) + names(432) +
    rect(0, 456, 1360, 270, dark) +
    row((id, x) => image(files[id], x, 460, 256)) +
    text(40, 766, 'MINIMUM   /   64 PX', teal) +
    text(1320, 766, 'Keep the canvas intact. Pair small details with a text label.', ink, 'prose', 'end') +
    row((id, x) => image(files[id], x + 96, 789, 64)));
}

function registration(files) {
  const old = Object.fromEntries(ids.map(id => [id, data(reference(id))]));
  const baseline = y => line('M40 ' + (y + 220) + 'h1280', rust, '6 5');
  return sheet('REGISTRATION', 1106,
    text(40, 120, '01   /   FITTED EXPORTS AT d4a5f5a', rust) +
    text(1320, 120, 'Same square, variable scale', ink, 'prose', 'end') +
    row((id, x) => image(old[id], x, 136, 256)) + baseline(136) + names(414) +
    text(40, 465, '02   /   REGISTERED PORTRAITS', teal) +
    text(1320, 465, 'Checkerboard shows transparent areas', ink, 'prose', 'end') +
    rect(40, 484, 1280, 256, 'url(#checks)') +
    row((id, x) => image(files[id], x, 484, 256)) + baseline(484) +
    text(40, 787, '03   /   OVERLAY', teal) +
    text(1320, 787, 'Faint original · current portrait · hidden mounts · stripe starts · drive baseline',
      ink, 'prose', 'end') +
    row((id, x) => image(old[id], x, 806, 256, 256, 0.35) +
      image(files[id], x, 806, 256, 256, 0.78) +
      line(`M${x + 128} 816v226`, teal, '5 5', 1) +
      cross(x + 66, 992) + cross(x + 190, 992) +
      model.stripes.map(s => line(`M${x + s * 4} 980v38`, ink, 'none', 1)).join('')) +
    baseline(806) + text(40, 1082, 'DRIVE   /   (16, 41)    32 × 14     LAST ROW   /   54', teal) +
    text(1320, 1082, 'ALL CANVASES   /   256 PX', teal, 'label', 'end'));
}

function shoulders(level) {
  const study = {};
  for (const id of ids) {
    const after = level[id], before = previous(id, after);
    const a = rgba(before), b = rgba(after);
    const counts = changes(id, a, b);
    const masks = [14, 45].map(left => {
      let result = '';
      for (let y = 0; y < 5; y++) {
        for (let x = 0; x < 5; x++) {
          const i = ((44 + y) * 512 + left + x) * 8 * 4;
          const fill = a.readUInt32BE(i) === b.readUInt32BE(i) ? '#43504b' : gold;
          result += rect(x * 13, y * 13, 12, 12, fill);
        }
      }
      return result;
    });
    study[id] = { cap: data(png(before)), counts, masks };
  }
  return sheet('SHOULDER STUDY', 994,
    text(40, 130, 'A   /   FORMER CAPS', rust) +
    text(1320, 130, 'Registered reference before the change', ink, 'prose', 'end') +
    row((id, x) => image(study[id].cap, x, 132, 256)) + names(414) +
    rect(0, 440, 1360, 332, cream) +
    text(40, 487, 'B   /   APPROVED HIDDEN MOUNTS', teal) +
    text(1320, 487, 'Drive over arm roots · brass pivots at the elbows', ink, 'prose', 'end') +
    row((id, x) => image(data(png(level[id])), x, 496, 256)) +
    rect(0, 772, 1360, 222, dark) +
    text(40, 815, 'CHANGED UNITS   /   LEFT + RIGHT', gold) +
    text(1320, 815, 'No changes outside the two 5 × 5 windows', cream, 'prose', 'end') +
    row((id, x) => study[id].masks.map((mask, i) =>
      `<g transform="translate(${x + 52 + i * 88} 842)">${mask}</g>`).join('') +
      text(x + 128, 938, study[id].counts.map(n => n / 64).join('   +   '), cream, 'detail', 'middle')) +
    text(680, 973, 'x 14–18 and 45–49    /    y 44–48    /    Gold marks the units that changed.',
      cream, 'detail', 'middle'));
}

function heads(level, files) {
  const cues = ['Lean left', 'Sight the lens', 'Face the slip', 'Watch the stamp', 'Lift one brow'];
  const guide = y => line('M40 ' + (y + 220) + 'h1280', rust, '6 5', 1);
  function difference(id, x) {
    const a = rgba(level[id]), b = rgba(portrait(id));
    const mask = {}, dots = layer(mask, 'changes');
    // Only full-unit head pixels change. The half-unit type is fixed.
    for (let y = 0; y < 64; y++) {
      for (let col = 0; col < 64; col++) {
        const i = (y * 512 + col) * 8 * 4;
        if (a.readUInt32BE(i) !== b.readUInt32BE(i)) dots.pixel('a', col, y);
      }
    }
    return image(files[id], x + 32, 833, 192, 192, 0.3) +
      image(data(png(mask)), x + 32, 833, 192) +
      text(x + 128, 1052, baseline.poses[id].headDelta.toLocaleString('en-US') + ' px', cream, 'detail', 'middle');
  }
  return sheet('HEAD POSES', 1094,
    text(40, 128, '01   /   LEVEL REFERENCE   ·   ' + baseline.revision.slice(0, 7), rust) +
    text(1320, 128, 'Hidden mounts · drive baseline at the foot of row 54', ink, 'prose', 'end') +
    row((id, x) => image(data(png(level[id])), x, 136, 256)) + guide(136) + names(414) +
    rect(0, 440, 1360, 334, cream) +
    text(40, 486, '02   /   EXPRESSIVE PORTRAITS', teal) +
    text(1320, 486, 'Case, glass, eyes and dial move together', ink, 'prose', 'end') +
    row((id, x, i) => image(files[id], x, 487, 256) +
      text(x + 128, 755, cues[i], ink, 'prose', 'middle')) + guide(487) +
    rect(0, 774, 1360, 320, dark) +
    text(40, 819, '03   /   CHANGED PIXELS AT 512 × 512', gold) +
    text(1320, 819, 'Gold marks the difference. The drive, arms and tools stay fixed.', cream, 'prose', 'end') +
    row(difference));
}

function construction(art) {
  const base = portrait();
  const corners = ['case', 'glass', 'drive'].map((part, i) => {
    const [x, y, w, h] = model[part];
    const grid = base[part];
    const left = 648 + i * 234;
    let tiles = '';
    for (let j = 0; j < 7; j++) {
      for (let k = 0; k < 7; k++) {
        tiles += rect(left + 20 * k, 246 + 20 * j, 19, 19, art.palette[grid[y + j][x + k]] || cream);
      }
    }
    return tiles + text(left, 222, part.toUpperCase() + '  ' + w + '×' + h, teal) +
      text(left, 416, model[part + 'Cuts'].join(', '), ink, 'detail');
  }).join('');
  const swatches = { o: 'Shell', y: 'Eyes', d: 'Glass', i: 'Glove', m: 'Drive',
    v: 'Rust', a: 'Ochre', g: 'Teal', k: 'Ink', p: 'Receipt' };
  return sheet('CONSTRUCTION', 864,
    text(40, 139, 'Measure the neutral view', ink, 'title') +
    text(1320, 137, '64 × 64   /   8 PX PER UNIT', teal, 'label', 'end') +
    rect(40, 176, 512, 512, cream) + rect(40, 176, 512, 512, 'url(#grid)') +
    image(data(png(base)), 40, 176, 512) +
    line('M64 200H528V664H64Z', teal, '5 4', 1) +
    line('M104 244v-12h384v12M168 620v12h256v-12', rust) +
    text(296, 223, '48 UNITS', rust, 'detail', 'middle') +
    text(296, 654, '32 UNITS', rust, 'detail', 'middle') +
    line('M296 248V616', teal, '6 6') + cross(172, 548) + cross(420, 548) + corners +
    text(648, 473, 'Mirror all four corners before tilting the case.', ink, 'prose') +
    text(648, 505, 'Keep the slot, vents, lids and stripes square.', ink, 'prose') +
    line('M648 539H1320', '#bea67d', 'none', 1) +
    text(648, 584, 'HIDDEN MOUNTS   /   (16, 46)    (47, 46)', rust) +
    text(648, 620, 'The red crosses belong to the diagram alone.', ink, 'prose') +
    text(648, 652, 'The dashed border reserves three clear units per side.', ink, 'prose') +
    Object.entries(swatches).map(([key, name], i) => {
      const x = 40 + i * 128;
      return rect(x, 726, 120, 43, art.palette[key]) + text(x, 800, name, ink) +
        text(x, 826, art.palette[key].toUpperCase(), ink, 'detail');
    }).join(''));
}

function diagram(id, x) {
  const point = ([px, py]) => [x + 4 * px + 2, 342 + 4 * py + 2];
  let out = rect(x + 64, 506, 128, 56, '#e7d5ac');
  for (const side of ['left', 'right']) {
    const hand = hands[poses[id][side]];
    const start = point(model.shoulders[side]), elbow = point(hand.elbow), wrist = point(hand.wrist);
    out += line(`M${start}L${elbow}L${wrist}`, ink, 'none', 4) +
      `<circle cx="${elbow[0]}" cy="${elbow[1]}" r="5" fill="${ink}"/>
       <circle cx="${wrist[0]}" cy="${wrist[1]}" r="7" fill="${teal}"/>` + cross(...start);
    const task = { cradleL: 'Support', cradleR: 'Support', rest: 'Rest', lens: 'Grip lens',
      slip: 'Hold slip', press: 'Press stamp' }[poses[id][side]];
    out += text(x + 128, side === 'left' ? 610 : 642,
      side[0].toUpperCase() + '  ' + task + '  ' + hand.wrist.join(', '), ink, 'detail', 'middle');
  }
  return out;
}

function contacts(files) {
  const { leftArm, rightArm } = portrait('reviewing');
  const arms = data(png({ leftArm, rightArm }));
  const detail = (src, x) => `<svg x="${x}" y="754" width="640" height="226">
    ${image(src, 0, -336, 640)}</svg>`;
  return sheet('JOINT MAP', 1024,
    text(40, 139, 'From the shoulder to the wrist', ink, 'title') +
    text(1320, 136, 'VIEWER’S LEFT AND RIGHT', teal, 'label', 'end') +
    row((id, x) => image(files[id], x, 158, 256)) + names(440) + row(diagram) +
    line('M40 675H1320', '#bea67d', 'none', 1) +
    text(40, 729, '01   /   ARM LAYER', rust) +
    text(680, 729, '02   /   FINISHED DRIVE', teal) +
    text(1320, 729, 'REVIEWING', ink, 'detail', 'end') +
    rect(40, 754, 1280, 226, cream) + detail(arms, 40) + detail(files.reviewing, 680) +
    line('M200 828H520V968H200Z', teal, '5 5') + cross(205, 883) + cross(515, 883) +
    line('M680 754V980', paper, 'none', 8) +
    cross(49, 1001) + text(69, 1007, 'Hidden mount', ink, 'detail') +
    `<circle cx="260" cy="1001" r="5" fill="${ink}"/>` + text(277, 1007, 'Elbow', ink, 'detail') +
    `<circle cx="380" cy="1001" r="7" fill="${teal}"/>` + text(399, 1007, 'Wrist', ink, 'detail'));
}

function grids({ frames, palette, compact, monoInk }, mark, light) {
  function pixels(rows, colors, x, y, step) {
    return rows.map((row, j) => [...row].map((key, i) => {
      if (key === '.') return '';
      return rect(x + i * step, y + j * step, step, step, colors[key]);
    }).join('')).join('');
  }
  const mono = Object.fromEntries(Object.keys(palette).map(key => [key, monoInk.includes(key) ? ink : paper]));
  return sheet('OPTICAL REDUCTIONS', 764,
    text(40, 138, 'Idle leans. The compact mark stays upright.', ink, 'title') +
    text(1320, 136, 'PAIR ROWS FROM THE TOP', teal, 'label', 'end') +
    rect(0, 176, 1360, 454, dark) +
    text(292, 217, 'IDLE   /   22 × 8 CELLS', cream, 'label', 'middle') +
    text(768, 217, 'COMPACT   /   15 × 6 CELLS', gold, 'label', 'middle') +
    pixels(frames.idle, palette, 72, 232, 20) + image(mark, 618, 292, 300, 240) +
    line('M618 362H918M72 362H282V342H512', cream, '4 6', 1) +
    line('M768 260V560', cream, '4 6', 1) +
    text(292, 594, 'Left lid on row 6 · right lid on row 5', cream, 'prose', 'middle') +
    text(768, 594, 'Lids on row 3 · center at x 7', cream, 'prose', 'middle') +
    rect(1000, 176, 360, 454, paper) +
    text(1180, 217, 'PAPER', teal, 'label', 'middle') + pixels(compact, light, 1090, 236, 12) +
    text(1180, 438, 'SINGLE INK', teal, 'label', 'middle') + pixels(compact, mono, 1090, 457, 12) +
    text(40, 683, '01   /   KEEP THE EYES', teal) + text(510, 683, '02   /   CENTER THE STAND', teal) +
    text(956, 683, '03   /   NAME THE STATE', teal) +
    text(40, 721, 'Three across, then one below.', ink, 'prose') +
    text(510, 721, 'Slot left, four stripes right.', ink, 'prose') +
    text(956, 721, 'The mark carries no verdict.', ink, 'prose'));
}

// Keep the text pixels identical. Clip the Unicode art off the left copy,
// then center the 16 × 8 PNG in its 22 × 8 slot. One cell is 12 × 24 px.
function terminal(capture, files, seal, background, foreground) {
  const light = background === paper;
  const rule = light ? '#cbb890' : '#475754';
  const strip = data(capture);
  const copy = `<svg x="332" y="176" width="336" height="1056">
    ${image(strip, -24 * 12, 0, 624, 1056)}</svg>`;
  const panels = ids.map((id, i) => {
    const y = 176 + i * 9 * 24;
    return image(files[id], 44 + 3 * 12, y, 192) + image(seal, 44 + 43 * 12, y, 48) +
      (i ? line('M44 ' + (y - 12) + 'h1272', rule, 'none', 1) : '');
  }).join('');
  return sheet('TERMINAL ART   /   ' + (light ? 'PAPER' : 'DARK'), 1326,
    rect(0, 78, 1360, 1248, background) +
    text(44, 131, '01   /   NATIVE PNG', light ? rust : gold) +
    text(668, 131, 'Design mockup', foreground, 'detail', 'end') +
    text(692, 131, '02   /   UNICODE HALF-BLOCKS', light ? rust : gold) +
    text(1316, 131, 'xterm.js', foreground, 'detail', 'end') +
    line('M44 151h1272M44 1256h1272', rule, 'none', 1) +
    copy + image(strip, 692, 176, 624, 1056) + panels +
    line('M680 105V1232', rule, 'none', 1) +
    text(44, 1298, 'SYNTHETIC EXAMPLES', light ? teal : gold) +
    text(1316, 1298, '22 × 8 cells each   /   12 × 24 px per cell   /   Fixed title, state and prompt',
      foreground, 'detail', 'end'));
}

async function sheets(page, root, art, light, layouts) {
  const files = Object.fromEntries(ids.map(id =>
    [id, data(readFileSync(join(root, 'exports', id + '.png')))]));
  const mark = data(readFileSync(join(root, 'exports', 'small-mark.svg')), 'svg+xml');
  const seal = data(readFileSync(join(root, 'exports', 'MESS-sunburst.png')));
  const level = Object.fromEntries(ids.map(id => [id, registered(id, portrait(id))]));
  const plates = {
    illustrations: illustrations(files), construction: construction(art),
    registration: registration(files), shoulders: shoulders(level), heads: heads(level, files),
    contacts: contacts(files), grids: grids(art, mark, light),
    'terminal-light': terminal(layouts.light, files, seal, paper, ink),
    'terminal-dark': terminal(layouts.dark, files, seal, dark, cream),
  };
  for (const [name, html] of Object.entries(plates)) {
    await page.setContent(html);
    await page.locator('#sheet').screenshot({ path: join(root, 'proofs', name + '.png') });
  }

  // Independently decode the delivered SVG. Check every RGBA sample including
  // the transparent corners, not just the rectangle strings produced by Node.
  await page.evaluate(async ({ mark, compact, palette }) => {
    const image = new Image();
    image.src = mark;
    await image.decode();
    const context = new OffscreenCanvas(480, 384).getContext('2d');
    context.drawImage(image, 0, 0);
    const { data } = context.getImageData(0, 0, 480, 384);
    const pixels = new DataView(data.buffer);
    for (let y = 0; y < 384; y++) {
      for (let x = 0; x < 480; x++) {
        const key = compact[y >> 5][x >> 5];
        const expected = key === '.' ? 0 : parseInt(palette[key].slice(1) + 'ff', 16);
        if (pixels.getUint32((y * 480 + x) * 4) !== expected) {
          throw new Error('Compact SVG differs at ' + [x, y]);
        }
      }
    }
  }, { mark, compact: art.compact, palette: art.palette });
}

module.exports = { sheets };
