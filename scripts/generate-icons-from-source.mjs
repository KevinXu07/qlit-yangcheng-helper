#!/usr/bin/env node
/**
 * 从原图母版生成应用图标（PNG / ICO / ICNS），无图形依赖。
 * 用法：node scripts/generate-icons-from-source.mjs [源PNG路径]
 * 默认源：scripts/app-icon-master.png（原项目图标）
 */
import { deflateSync, inflateSync } from "node:zlib";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const srcPath = process.argv[2] ?? join(root, "scripts", "app-icon-master.png");
const outDir = join(root, "src-tauri", "icons");
mkdirSync(outDir, { recursive: true });

// ── PNG 解码（8-bit、非隔行、RGB/RGBA，含 Paeth 等全部过滤器）──
function decodePng(buf) {
  if (buf.readUInt32BE(0) !== 0x89504e47) throw new Error("不是 PNG 文件");
  let offset = 8;
  let width = 0;
  let height = 0;
  let colorType = 6;
  const idat = [];
  while (offset < buf.length) {
    const len = buf.readUInt32BE(offset);
    const type = buf.toString("ascii", offset + 4, offset + 8);
    const data = buf.subarray(offset + 8, offset + 8 + len);
    if (type === "IHDR") {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      const bitDepth = data[8];
      colorType = data[9];
      const interlace = data[12];
      if (bitDepth !== 8 || interlace !== 0) {
        throw new Error(`不支持的 PNG（bitDepth=${bitDepth}, interlace=${interlace}）`);
      }
    } else if (type === "IDAT") {
      idat.push(data);
    } else if (type === "IEND") {
      break;
    }
    offset += 12 + len;
  }
  const channels = colorType === 6 ? 4 : 3;
  if (colorType !== 6 && colorType !== 2) {
    throw new Error(`不支持的颜色类型 ${colorType}`);
  }
  const raw = inflateSync(Buffer.concat(idat));
  const stride = width * channels;
  const recon = Buffer.alloc(stride * height);
  let pos = 0;
  for (let y = 0; y < height; y++) {
    const filter = raw[pos++];
    for (let x = 0; x < stride; x++) {
      const f = raw[pos++];
      const a = x >= channels ? recon[y * stride + x - channels] : 0;
      const b = y > 0 ? recon[(y - 1) * stride + x] : 0;
      const c = x >= channels && y > 0 ? recon[(y - 1) * stride + x - channels] : 0;
      let v;
      switch (filter) {
        case 0:
          v = f;
          break;
        case 1:
          v = f + a;
          break;
        case 2:
          v = f + b;
          break;
        case 3:
          v = f + Math.floor((a + b) / 2);
          break;
        case 4: {
          const p = a + b - c;
          const pa = Math.abs(p - a);
          const pb = Math.abs(p - b);
          const pc = Math.abs(p - c);
          const pr = pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
          v = f + pr;
          break;
        }
        default:
          throw new Error(`未知 PNG 过滤器 ${filter}`);
      }
      recon[y * stride + x] = v & 0xff;
    }
  }
  const rgba = Buffer.alloc(width * height * 4);
  if (channels === 4) {
    recon.copy(rgba);
  } else {
    for (let i = 0; i < width * height; i++) {
      rgba[i * 4] = recon[i * 3];
      rgba[i * 4 + 1] = recon[i * 3 + 1];
      rgba[i * 4 + 2] = recon[i * 3 + 2];
      rgba[i * 4 + 3] = 255;
    }
  }
  return { width, height, data: rgba };
}

// ── 区域平均缩放（alpha 加权，避免透明边缘黑边）──
function resize(src, size) {
  const { width: sw, height: sh, data } = src;
  const out = Buffer.alloc(size * size * 4);
  for (let y = 0; y < size; y++) {
    const y0 = Math.floor((y * sh) / size);
    const y1 = Math.max(y0 + 1, Math.floor(((y + 1) * sh) / size));
    for (let x = 0; x < size; x++) {
      const x0 = Math.floor((x * sw) / size);
      const x1 = Math.max(x0 + 1, Math.floor(((x + 1) * sw) / size));
      let r = 0,
        g = 0,
        b = 0,
        a = 0,
        n = 0;
      for (let sy = y0; sy < y1; sy++) {
        for (let sx = x0; sx < x1; sx++) {
          const idx = (sy * sw + sx) * 4;
          const alpha = data[idx + 3] / 255;
          r += data[idx] * alpha;
          g += data[idx + 1] * alpha;
          b += data[idx + 2] * alpha;
          a += data[idx + 3];
          n++;
        }
      }
      const idx = (y * size + x) * 4;
      const avgA = a / n;
      if (avgA > 0) {
        const unpremul = 255 / avgA;
        out[idx] = Math.min(255, Math.round((r / n) * unpremul));
        out[idx + 1] = Math.min(255, Math.round((g / n) * unpremul));
        out[idx + 2] = Math.min(255, Math.round((b / n) * unpremul));
      }
      out[idx + 3] = Math.round(avgA);
    }
  }
  return out;
}

// ── PNG 编码（复用 generate-icons.mjs 的实现）──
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
function encodePng(rgba, size) {
  const stride = size * 4;
  const filtered = Buffer.alloc((stride + 1) * size);
  for (let y = 0; y < size; y++) {
    filtered[y * (stride + 1)] = 0;
    rgba.copy(filtered, y * (stride + 1) + 1, y * stride, (y + 1) * stride);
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
function pngAt(src, size) {
  return encodePng(resize(src, size), size);
}
function ico(src, sizes) {
  const images = sizes.map((size) => pngAt(src, size));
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
    entry.writeUInt16LE(1, 4);
    entry.writeUInt16LE(32, 6);
    entry.writeUInt32LE(images[i].length, 8);
    entry.writeUInt32LE(offset, 12);
    offset += images[i].length;
    return entry;
  });
  return Buffer.concat([header, ...entries, ...images]);
}
function icns(src) {
  const parts = [
    ["icp4", 16],
    ["icp5", 32],
    ["icp6", 64],
    ["ic07", 128],
    ["ic08", 256],
    ["ic09", 512],
    ["ic10", 1024],
  ].map(([type, size]) => {
    const data = pngAt(src, size);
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

const master = decodePng(readFileSync(srcPath));
console.log(`master: ${master.width}x${master.height} from ${srcPath}`);

const files = {
  "32x32.png": pngAt(master, 32),
  "128x128.png": pngAt(master, 128),
  "128x128@2x.png": pngAt(master, 256),
  "icon.png": pngAt(master, 512),
  "icon.ico": ico(master, [16, 32, 48, 64, 128, 256]),
  "icon.icns": icns(master),
};
for (const [name, data] of Object.entries(files)) {
  writeFileSync(join(outDir, name), data);
  console.log(`icons/${name} (${data.length} bytes)`);
}

// 前端品牌图同步同一份 256px 图标。
const assetsDir = join(root, "src", "assets");
mkdirSync(assetsDir, { recursive: true });
writeFileSync(join(assetsDir, "app-icon.png"), files["128x128@2x.png"]);
console.log("src/assets/app-icon.png (synced)");
