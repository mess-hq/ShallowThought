// Small integer-pixel canvas. Sample at pixel centers so a rotated case keeps
// a hard silhouette. Retain coverage before occlusion for construction checks.
const size = 128;

function canvas() {
  const colors = Array(size * size).fill(null);
  const masks = {};
  const owners = Array(colors.length).fill(null);

  function layer(name, [cx, cy] = [0, 0], degrees = 0, mirror = false) {
    const mask = masks[name] ??= new Uint8Array(colors.length);
    const angle = degrees * Math.PI / 180;
    const cos = Math.cos(angle), sin = Math.sin(angle);

    function paint(color, inside) {
      for (let i = 0; i < colors.length; i++) {
        const x = i % size + 0.5 - cx, y = Math.floor(i / size) + 0.5 - cy;
        if (inside((mirror ? -1 : 1) * (x * cos + y * sin), y * cos - x * sin)) {
          colors[i] = color;
          mask[i] = 1;
          owners[i] = name;
        }
      }
    }

    function box(color, x, y, w, h, radius = 0) {
      if (!radius) return paint(color, (px, py) => px >= x && px < x + w && py >= y && py < y + h);
      paint(color, (px, py) => {
        const dx = Math.max(x + radius - px, 0, px - x - w + radius);
        const dy = Math.max(y + radius - py, 0, py - y - h + radius);
        return dx * dx + dy * dy <= radius * radius;
      });
    }

    function dot(color, x, y, radius) {
      paint(color, (px, py) => (px - x) ** 2 + (py - y) ** 2 <= radius ** 2);
    }

    function line(color, width, [x, y], [endX, endY]) {
      const dx = endX - x, dy = endY - y;
      paint(color, (px, py) => {
        const t = Math.max(0, Math.min(1, ((px - x) * dx + (py - y) * dy) / (dx * dx + dy * dy)));
        return (px - x - t * dx) ** 2 + (py - y - t * dy) ** 2 <= width * width / 4;
      });
    }

    return { box, dot, line };
  }

  function rgba() {
    const buffer = Buffer.alloc(colors.length * 4);
    colors.forEach((color, i) => {
      if (color) buffer.writeUInt32BE(parseInt(color.slice(1) + 'ff', 16), i * 4);
    });
    return buffer;
  }
  return { colors, masks, owners, layer, rgba };
}

module.exports = { canvas, size };
