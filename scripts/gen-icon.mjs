import fs from "node:fs";
import zlib from "node:zlib";
import path from "node:path";

const size = 512;
const pixels = Buffer.alloc(size * (1 + size * 4));

let offset = 0;
for (let y = 0; y < size; y++) {
  pixels[offset++] = 0; // PNG filter type None
  for (let x = 0; x < size; x++) {
    const nx = (x - size / 2) / (size / 2);
    const ny = (y - size / 2) / (size / 2);
    const d = Math.pow(Math.pow(Math.abs(nx), 5) + Math.pow(Math.abs(ny), 5), 0.2);

    if (d > 0.92) {
      pixels[offset++] = 0;
      pixels[offset++] = 0;
      pixels[offset++] = 0;
      pixels[offset++] = 0;
      continue;
    }

    const t = (x + y) / (2 * size);
    let r = Math.floor(14 + 14 * t);
    let g = Math.floor(20 + 24 * t);
    let b = Math.floor(32 + 34 * t);

    const inChevron =
      (Math.abs(y - 256 - (x - 150)) < 22 && x >= 145 && x <= 250 && y >= 256) ||
      (Math.abs(256 - y - (x - 150)) < 22 && x >= 145 && x <= 250 && y <= 256);
    const inBar = x >= 275 && x <= 370 && y >= 315 && y <= 347;

    if (inChevron) {
      r = 56;
      g = 189;
      b = 248;
    } else if (inBar) {
      r = 226;
      g = 232;
      b = 240;
    }

    if (d > 0.87) {
      r = Math.min(255, r + 26);
      g = Math.min(255, g + 34);
      b = Math.min(255, b + 46);
    }

    pixels[offset++] = r;
    pixels[offset++] = g;
    pixels[offset++] = b;
    pixels[offset++] = 255;
  }
}

const crcTable = new Uint32Array(256);
for (let n = 0; n < 256; n++) {
  let c = n;
  for (let k = 0; k < 8; k++) {
    c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  }
  crcTable[n] = c >>> 0;
}

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = crcTable[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const typeBuf = Buffer.from(type, "ascii");
  const lenBuf = Buffer.alloc(4);
  lenBuf.writeUInt32BE(data.length, 0);
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(Buffer.concat([typeBuf, data])), 0);
  return Buffer.concat([lenBuf, typeBuf, data, crcBuf]);
}

const ihdr = Buffer.alloc(13);
ihdr.writeUInt32BE(size, 0);
ihdr.writeUInt32BE(size, 4);
ihdr[8] = 8; // bit depth
ihdr[9] = 6; // RGBA
ihdr[10] = 0;
ihdr[11] = 0;
ihdr[12] = 0;

const png = Buffer.concat([
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
  chunk("IHDR", ihdr),
  chunk("IDAT", zlib.deflateSync(pixels, { level: 9 })),
  chunk("IEND", Buffer.alloc(0)),
]);

const outPath = path.resolve("src-tauri/icons/source.png");
fs.mkdirSync(path.dirname(outPath), { recursive: true });
fs.writeFileSync(outPath, png);
console.log("Generated", outPath);
