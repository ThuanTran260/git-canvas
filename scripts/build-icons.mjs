import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT_DIR = path.resolve(__dirname, '..');

const ICO_SIZES = [16, 24, 32, 48, 64, 128, 256];

const BG_COLOR = hexToLinearRgb('#0d1117');
const BORDER_COLOR = hexToLinearRgb('#30363d');

// 3x3 GitHub emerald contribution cells matching public/favicon.svg
const CELL_GRID = [
  { cx: 16, cy: 16, color: hexToLinearRgb('#161b22') },
  { cx: 32, cy: 16, color: hexToLinearRgb('#216e39') },
  { cx: 48, cy: 16, color: hexToLinearRgb('#30a14e') },
  { cx: 16, cy: 32, color: hexToLinearRgb('#216e39') },
  { cx: 32, cy: 32, color: hexToLinearRgb('#40c463') },
  { cx: 48, cy: 32, color: hexToLinearRgb('#56d364') },
  { cx: 16, cy: 48, color: hexToLinearRgb('#30a14e') },
  { cx: 32, cy: 48, color: hexToLinearRgb('#56d364') },
  { cx: 48, cy: 48, color: hexToLinearRgb('#40c463') },
];

function srgbToLinear(c) {
  return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
}

function linearToSrgb(c) {
  const clamped = Math.max(0, Math.min(1, c));
  return clamped <= 0.0031308
    ? clamped * 12.92
    : 1.055 * Math.pow(clamped, 1 / 2.4) - 0.055;
}

function hexToLinearRgb(hex) {
  const clean = hex.replace('#', '');
  const r = parseInt(clean.slice(0, 2), 16) / 255;
  const g = parseInt(clean.slice(2, 4), 16) / 255;
  const b = parseInt(clean.slice(4, 6), 16) / 255;
  return [srgbToLinear(r), srgbToLinear(g), srgbToLinear(b)];
}

function clamp01(v) {
  return v < 0 ? 0 : v > 1 ? 1 : v;
}

/**
 * Exact Euclidean Signed Distance Function for a rounded rectangle.
 * Negative inside, zero on boundary, positive outside.
 */
function sdRoundedRect(x, y, cx, cy, hw, hh, r) {
  const qx = Math.abs(x - cx) - (hw - r);
  const qy = Math.abs(y - cy) - (hh - r);
  const ox = Math.max(qx, 0);
  const oy = Math.max(qy, 0);
  return Math.hypot(ox, oy) + Math.min(Math.max(qx, qy), 0) - r;
}

function sdfCoverage(dist, aa) {
  return clamp01(0.5 - dist / aa);
}

function blendOver(dstR, dstG, dstB, dstA, srcColor, srcAlpha) {
  const inv = 1 - srcAlpha;
  return [
    srcColor[0] * srcAlpha + dstR * inv,
    srcColor[1] * srcAlpha + dstG * inv,
    srcColor[2] * srcAlpha + dstB * inv,
    srcAlpha + dstA * inv,
  ];
}

/**
 * Renders the app icon into a top-down RGBA buffer using SDF rounded rectangles
 * and supersampled anti-aliasing (4x4 for size <= 32, 2x2 for size > 32).
 */
function renderIconRgba(size) {
  const ssaa = size <= 32 ? 4 : 2;
  const invSamples = 1 / (ssaa * ssaa);
  const pxUnit = 64 / size;
  const aa = Math.max(0.08, 0.75 * (pxUnit / ssaa));
  const borderHalf = Math.max(1.0, 0.5 * pxUnit);

  const rgba = Buffer.alloc(size * size * 4);

  for (let py = 0; py < size; py++) {
    for (let px = 0; px < size; px++) {
      let accR = 0;
      let accG = 0;
      let accB = 0;
      let accA = 0;

      for (let sy = 0; sy < ssaa; sy++) {
        const y = (py + (sy + 0.5) / ssaa) * pxUnit;
        for (let sx = 0; sx < ssaa; sx++) {
          const x = (px + (sx + 0.5) / ssaa) * pxUnit;

          const dOuterBase = sdRoundedRect(x, y, 32, 32, 30, 30, 14);
          const covBorderOuter = sdfCoverage(dOuterBase - borderHalf, aa);
          const covInterior = sdfCoverage(dOuterBase + borderHalf, aa);

          let r = 0;
          let g = 0;
          let b = 0;
          let a = 0;

          if (covBorderOuter > 0) {
            [r, g, b, a] = blendOver(r, g, b, a, BORDER_COLOR, covBorderOuter);
            if (covInterior > 0) {
              [r, g, b, a] = blendOver(r, g, b, a, BG_COLOR, covInterior);
            }

            if (x > 8 && x < 56 && y > 8 && y < 56) {
              for (let i = 0; i < CELL_GRID.length; i++) {
                const cell = CELL_GRID[i];
                if (Math.abs(x - cell.cx) > 7.5 || Math.abs(y - cell.cy) > 7.5) {
                  continue;
                }
                const dCell = sdRoundedRect(x, y, cell.cx, cell.cy, 6, 6, 3);
                const covCell = sdfCoverage(dCell, aa);
                if (covCell > 0) {
                  [r, g, b, a] = blendOver(r, g, b, a, cell.color, covCell);
                }
              }
            }
          }

          accR += r;
          accG += g;
          accB += b;
          accA += a;
        }
      }

      const avgR = accR * invSamples;
      const avgG = accG * invSamples;
      const avgB = accB * invSamples;
      const avgA = accA * invSamples;

      const idx = (py * size + px) * 4;
      if (avgA > 0) {
        const invA = 1 / avgA;
        rgba[idx] = Math.round(linearToSrgb(avgR * invA) * 255);
        rgba[idx + 1] = Math.round(linearToSrgb(avgG * invA) * 255);
        rgba[idx + 2] = Math.round(linearToSrgb(avgB * invA) * 255);
        rgba[idx + 3] = Math.round(clamp01(avgA) * 255);
      } else {
        rgba[idx] = 0;
        rgba[idx + 1] = 0;
        rgba[idx + 2] = 0;
        rgba[idx + 3] = 0;
      }
    }
  }

  return rgba;
}

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) {
      c = (c & 1) !== 0 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function makePngChunk(type, data) {
  const typeBuf = Buffer.from(type, 'ascii');
  const lenBuf = Buffer.allocUnsafe(4);
  lenBuf.writeUInt32BE(data.length, 0);

  const crcInput = Buffer.concat([typeBuf, data]);
  const crcBuf = Buffer.allocUnsafe(4);
  crcBuf.writeUInt32BE(crc32(crcInput), 0);

  return Buffer.concat([lenBuf, crcInput, crcBuf]);
}

function encodePng(width, height, rgba) {
  const signature = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);

  const ihdr = Buffer.allocUnsafe(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  ihdr[10] = 0; // compression
  ihdr[11] = 0; // filter
  ihdr[12] = 0; // interlace

  const stride = width * 4;
  const raw = Buffer.allocUnsafe((stride + 1) * height);
  for (let y = 0; y < height; y++) {
    const rowOut = y * (stride + 1);
    raw[rowOut] = 0; // filter None
    rgba.copy(raw, rowOut + 1, y * stride, (y + 1) * stride);
  }

  const compressed = zlib.deflateSync(raw, { level: 9 });

  return Buffer.concat([
    signature,
    makePngChunk('IHDR', ihdr),
    makePngChunk('IDAT', compressed),
    makePngChunk('IEND', Buffer.alloc(0)),
  ]);
}

function encodeIcoBmpDib(size, rgba) {
  const andRowStride = Math.ceil(size / 32) * 4;
  const xorSize = size * size * 4;
  const andSize = andRowStride * size;
  const headerSize = 40;
  const buf = Buffer.alloc(headerSize + xorSize + andSize);

  buf.writeUInt32LE(headerSize, 0); // biSize
  buf.writeInt32LE(size, 4); // biWidth
  buf.writeInt32LE(size * 2, 8); // biHeight (XOR + AND)
  buf.writeUInt16LE(1, 12); // biPlanes
  buf.writeUInt16LE(32, 14); // biBitCount
  buf.writeUInt32LE(0, 16); // biCompression (BI_RGB)
  buf.writeUInt32LE(xorSize + andSize, 20); // biSizeImage

  const xorOffset = headerSize;
  const andOffset = headerSize + xorSize;

  for (let y = 0; y < size; y++) {
    const srcY = size - 1 - y; // bottom-up DIB
    for (let x = 0; x < size; x++) {
      const srcIdx = (srcY * size + x) * 4;
      const dstIdx = xorOffset + (y * size + x) * 4;
      const r = rgba[srcIdx];
      const g = rgba[srcIdx + 1];
      const b = rgba[srcIdx + 2];
      const a = rgba[srcIdx + 3];

      buf[dstIdx] = b;
      buf[dstIdx + 1] = g;
      buf[dstIdx + 2] = r;
      buf[dstIdx + 3] = a;

      if (a === 0) {
        const byteIdx = andOffset + y * andRowStride + (x >> 3);
        buf[byteIdx] |= 0x80 >> (x & 7);
      }
    }
  }

  return buf;
}

function encodeIco(frames) {
  const count = frames.length;
  const dirSize = 6 + count * 16;
  const header = Buffer.alloc(dirSize);

  header.writeUInt16LE(0, 0); // reserved
  header.writeUInt16LE(1, 2); // type = 1 (ICO)
  header.writeUInt16LE(count, 4);

  let offset = dirSize;
  const payloads = [];

  for (let i = 0; i < count; i++) {
    const { size, data } = frames[i];
    const entryOffset = 6 + i * 16;
    header[entryOffset] = size >= 256 ? 0 : size;
    header[entryOffset + 1] = size >= 256 ? 0 : size;
    header[entryOffset + 2] = 0; // color count
    header[entryOffset + 3] = 0; // reserved
    header.writeUInt16LE(1, entryOffset + 4); // planes
    header.writeUInt16LE(32, entryOffset + 6); // bpp
    header.writeUInt32LE(data.length, entryOffset + 8);
    header.writeUInt32LE(offset, entryOffset + 12);

    offset += data.length;
    payloads.push(data);
  }

  return Buffer.concat([header, ...payloads]);
}

function writeOut(relPath, buffer) {
  const fullPath = path.join(ROOT_DIR, relPath);
  fs.mkdirSync(path.dirname(fullPath), { recursive: true });
  fs.writeFileSync(fullPath, buffer);
  console.log(`[icons] wrote ${relPath} (${buffer.length} bytes)`);
}

function main() {
  const rendered = new Map();
  for (const size of [...ICO_SIZES, 192, 512]) {
    rendered.set(size, renderIconRgba(size));
  }

  const png192 = encodePng(192, 192, rendered.get(192));
  const png256 = encodePng(256, 256, rendered.get(256));
  const png512 = encodePng(512, 512, rendered.get(512));

  const icoFrames = ICO_SIZES.map((size) => ({
    size,
    data: size === 256 ? png256 : encodeIcoBmpDib(size, rendered.get(size)),
  }));
  const icoBuffer = encodeIco(icoFrames);

  writeOut('build/icon.ico', icoBuffer);
  writeOut('build/icon.png', png256);
  writeOut('public/favicon.ico', icoBuffer);
  writeOut('public/icon-192.png', png192);
  writeOut('public/icon-512.png', png512);
}

main();
