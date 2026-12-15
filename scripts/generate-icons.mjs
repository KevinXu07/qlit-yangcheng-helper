#!/usr/bin/env node
/**
 * 生成应用图标（PNG / ICO / ICNS），避免引入图形依赖。
 * 用法：node scripts/generate-icons.mjs
 *
 * 设计要求：深蓝圆角底 + 白色打开的书本轮廓，小尺寸下仍可辨识。
 * 注：现用图标改自原项目母版（scripts/app-icon-master.png），请用 generate-icons-from-source.mjs 重新生成；本脚本保留作备选绘制。
 */
import { deflateSync } from "node:zlib";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const outDir = join(root, "src-tauri", "icons");
mkdirSync(outDir, { recursive: true });

const BG = [0x1f, 0x4e, 0xd8, 255];
const FG = [0xff, 0xff, 0xff, 255];

// 几何：单位坐标系 0..1024 的圆角矩形与书本。
function inRoundedRect(x, y, x0, y0, x1, y1, r) {
  const cx = Math.max(x0 + r, Math.min(x, x1 - r));
  const cy = Math.max(y0 + r, Math.min(y, y1 - r));
  const dx = x - cx;
  const dy = y - cy;
  return dx * dx + dy * dy <= r * r;
}

function inQuad(x, y, pts) {
  let inside = false;
  for (let i = 0, j = pts.length - 1; i < pts.length; j = i++) {
    const [xi, yi] = pts[i];
    const [xj, yj] = pts[j];
    const intersects =
      yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi;
    if (intersects) inside = !inside;
  }
  return inside;
}

const LEFT_PAGE = [
  [250, 350],
  [496, 384],
  [496, 706],
  [250, 696],
];
const RIGHT_PAGE = [
  [528, 384],
  [774, 350],
  [774, 696],
  [528, 706],
];

// 页面上的蓝色文字线，让图标在中等尺寸下读作“书本”而非方块。
function inTextLine(x, y) {
  const rows = [438, 500, 562];
  for (const row of rows) {
    if (y < row || y > row + 16) continue;
    const left = x >= 300 && x <= 452 - (row - 438) * 0.45;
    const right = x >= 572 + (row - 438) * 0.45 && x <= 724;
    if (left || right) return true;
  }
  return false;
}

function inBook(x, y) {
  if (inQuad(x, y, LEFT_PAGE) || inQuad(x, y, RIGHT_PAGE)) {
    return !inTextLine(x, y);
  }
  return false;
}

function sample(x, y) {
  if (!inRoundedRect(x, y, 48, 48, 976, 976, 216)) return [0, 0, 0, 0];
  if (inBook(x, y)) return FG;
  return BG;
}

function render(size) {
  const scale = 1024 / size;
  const data = Buffer.alloc(size * size * 4);
  const SS = 3; // 3x3 超采样，边缘更干净
  for (let py = 0; py < size; py++) {
    for (let px = 0; px < size; px++) {
      let r = 0, g = 0, b = 0, a = 0;
      for (let sy = 0; sy < SS; sy++) {
        for (let sx = 0; sx < SS; sx++) {
          const x = (px + (sx + 0.5) / SS) * scale;
          const y = (py + (sy + 0.5) / SS) * scale;
          const [cr, cg, cb, ca] = sample(x, y);
          const alpha = ca / 255;
          r += cr * alpha;
          g += cg * alpha;
          b += cb * alpha;
          a += ca;
        }
      }
      const n = SS * SS;
      const alpha = a / n;
      const idx = (py * size + px) * 4;
      if (alpha > 0) {
        const premul = a / 255;
        data[idx] = Math.round(r / premul);
        data[idx + 1] = Math.round(g / premul);
        data[idx + 2] = Math.round(b / premul);
      }
      data[idx + 3] = Math.round(alpha);
    }
  }
  return data;
}

// ── 最小 PNG 编码器 ──
const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (const byte of buf) c = CRC_TABLE[(c ^ byte) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, payload) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(payload.length, 0);
  const typ = Buffer.from(type, "ascii");
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([typ, payload])), 0);
  return Buffer.concat([len, typ, payload, crc]);
}

function png(size) {
  const raw = render(size);
  const stride = size * 4;
  const filtered = Buffer.alloc((stride + 1) * size);
  for (let y = 0; y < size; y++) {
    filtered[y * (stride + 1)] = 0;
    raw.copy(filtered, y * (stride + 1) + 1, y * stride, (y + 1) * stride);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(filtered, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

// ── ICO（PNG 载荷） ──
function ico(sizes) {
  const images = sizes.map((size) => png(size));
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(sizes.length, 4);
  const dirSize = 16 * sizes.length;
  let offset = 6 + dirSize;
  const entries = sizes.map((size, i) => {
    const entry = Buffer.alloc(16);
    entry[0] = size >= 256 ? 0 : size;
    entry[1] = size >= 256 ? 0 : size;
    entry[2] = 0;
    entry[3] = 0;
    entry.writeUInt16LE(1, 4);
    entry.writeUInt16LE(32, 6);
    entry.writeUInt32LE(images[i].length, 8);
    entry.writeUInt32LE(offset, 12);
    offset += images[i].length;
    return entry;
  });
  return Buffer.concat([header, ...entries, ...images]);
}

// ── ICNS ──
function icns() {
  const parts = [
    ["icp4", png(16)],
    ["icp5", png(32)],
    ["icp6", png(64)],
    ["ic07", png(128)],
    ["ic08", png(256)],
    ["ic09", png(512)],
    ["ic10", png(1024)],
  ].map(([type, data]) => {
    const head = Buffer.alloc(8);
    head.write(type, 0, 4, "ascii");
    head.writeUInt32BE(data.length + 8, 4);
    return Buffer.concat([head, data]);
  });
  const body = Buffer.concat(parts);
  const header = Buffer.alloc(8);
  header.write("icns", 0, 4, "ascii");
  header.writeUInt32BE(body.length + 8, 4);
  return Buffer.concat([header, body]);
}

const files = {
  "32x32.png": png(32),
  "128x128.png": png(128),
  "128x128@2x.png": png(256),
  "icon.png": png(512),
  "icon.ico": ico([16, 32, 48, 64, 128, 256]),
  "icon.icns": icns(),
};

for (const [name, data] of Object.entries(files)) {
  writeFileSync(join(outDir, name), data);
  console.log(`icons/${name} (${data.length} bytes)`);
}

// 前端侧边栏 logo 使用同一份 256px 图标。
const assetsDir = join(root, "src", "assets");
mkdirSync(assetsDir, { recursive: true });
writeFileSync(join(assetsDir, "app-icon.png"), files["128x128@2x.png"]);
console.log("src/assets/app-icon.png (synced)");
