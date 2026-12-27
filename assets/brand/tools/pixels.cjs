// A layer keeps its palette keys, including pixels hidden by later layers.
// The paper's small type can use half units without resampling the machine.
const assert = require('node:assert/strict');
const { palette } = require('../poses.json');

const size = 64, scale = 8, guard = 3;
const width = size * scale;

function layer(layers, name, density = 1) {
  assert(!Object.hasOwn(layers, name), 'duplicate layer ' + name);
  const side = size * density;
  const grid = Array.from({ length: side }, () => Array(side).fill('.'));
  layers[name] = grid;

  function pixel(key, x, y) {
    assert(Object.hasOwn(palette, key), name + ' palette ' + key);
    const margin = guard * density;
    assert(x >= margin && x < side - margin && y >= margin && y < side - margin,
      name + ' outside clear space at ' + [x, y]);
    grid[y][x] = key;
  }

  // Mirror each row's cut at all four corners. No cuts gives square ends.
  function box(key, x, y, w, h, cuts = []) {
    for (let j = 0; j < h; j++) {
      const inset = cuts[Math.min(j, h - j - 1)] || 0;
      for (let i = inset; i < w - inset; i++) pixel(key, x + i, y + j);
    }
  }

  function sprite(x, y, rows, flip = false) {
    rows.forEach((row, j) => [...row].forEach((key, i) => {
      if (key !== '.') pixel(key, x + (flip ? row.length - 1 - i : i), y + j);
    }));
  }

  function disk(key, x, y, r) {
    for (let j = -r; j <= r; j++) {
      for (let i = -r; i <= r; i++) {
        if (i * i + j * j <= (r + 0.2) ** 2) pixel(key, x + i, y + j);
      }
    }
  }

  function rod(key, [x, y], [u, v], radius) {
    const steps = Math.max(Math.abs(x - u), Math.abs(y - v));
    assert(steps > 0, name + ' needs distinct joints');
    for (let i = 0; i <= steps; i++) {
      disk(key, x + Math.round((u - x) * i / steps), y + Math.round((v - y) * i / steps), radius);
    }
  }

  return { pixel, box, sprite, disk, rod };
}

// Paint on one fixed, initially transparent square. Never fit to bounds.
function rgba(layers) {
  const pixels = Buffer.alloc(width * width * 4);
  for (const grid of Object.values(layers)) {
    const step = width / grid.length;
    grid.forEach((row, y) => row.forEach((key, x) => {
      if (key === '.') return;
      const color = parseInt(palette[key].slice(1) + 'ff', 16);
      for (let j = 0; j < step; j++) {
        const start = (y * step + j) * width + x * step;
        for (let i = start; i < start + step; i++) pixels.writeUInt32BE(color, i * 4);
      }
    }));
  }
  return pixels;
}

module.exports = { size, guard, scale, width, layer, rgba };
