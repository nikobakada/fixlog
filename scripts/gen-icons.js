// 使用 Node 内置 zlib 生成符合 Tauri v2 规范的标准 8-bit RGBA PNG 应用图标
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

function crc32(buf) {
    let crc = 0xffffffff;
    for (let i = 0; i < buf.length; i++) {
        crc ^= buf[i];
        for (let j = 0; j < 8; j++) {
            crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
        }
    }
    return (crc ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
    const typeBuf = Buffer.from(type, 'ascii');
    const lenBuf = Buffer.alloc(4);
    lenBuf.writeUInt32BE(data.length, 0);
    const crcBuf = Buffer.alloc(4);
    const combined = Buffer.concat([typeBuf, data]);
    crcBuf.writeUInt32BE(crc32(combined), 0);
    return Buffer.concat([lenBuf, combined, crcBuf]);
}

function createIconPng(size) {
    const raw = Buffer.alloc(size * (size * 4 + 1));
    const pad = size * 0.08;
    const radius = size * 0.22;
    const cx = size / 2;
    const cy = size / 2;

    for (let y = 0; y < size; y++) {
        const rowOffset = y * (size * 4 + 1);
        raw[rowOffset] = 0; // Filter type 0
        for (let x = 0; x < size; x++) {
            const p = rowOffset + 1 + x * 4;
            // 圆角矩形判定
            const rx = Math.max(0, Math.abs(x - cx) - (size / 2 - pad - radius));
            const ry = Math.max(0, Math.abs(y - cy) - (size / 2 - pad - radius));
            const dist = Math.hypot(rx, ry);

            if (dist > radius) {
                raw[p] = 0; raw[p + 1] = 0; raw[p + 2] = 0; raw[p + 3] = 0;
                continue;
            }

            // 蓝紫渐变底色 (#1E40AF -> #4F46E5)
            const t = (x + y) / (2 * size);
            let r = Math.round(30 + t * (79 - 30));
            let g = Math.round(64 + t * (70 - 64));
            let b = Math.round(175 + t * (229 - 175));

            // 中心白色扳手/十字维保几何图形
            const nx = (x - cx) / (size * 0.5);
            const ny = (y - cy) / (size * 0.5);
            const diag1 = Math.abs(nx - ny);
            const diag2 = Math.abs(nx + ny);
            const dCenter = Math.hypot(nx, ny);

            const isShaft = diag1 < 0.14 && dCenter < 0.52;
            const isHead = Math.hypot(nx - 0.28, ny - 0.28) < 0.23 && Math.hypot(nx - 0.34, ny - 0.34) > 0.10;
            const isTail = Math.hypot(nx + 0.28, ny + 0.28) < 0.18;
            const isSpark = diag2 < 0.09 && dCenter < 0.32;

            if (isShaft || isHead || isTail || isSpark) {
                r = 255; g = 255; b = 255;
            }

            raw[p] = r;
            raw[p + 1] = g;
            raw[p + 2] = b;
            raw[p + 3] = 255;
        }
    }

    const ihdr = Buffer.alloc(13);
    ihdr.writeUInt32BE(size, 0);
    ihdr.writeUInt32BE(size, 4);
    ihdr[8] = 8;  // 8-bit
    ihdr[9] = 6;  // RGBA (color type 6)
    ihdr[10] = 0;
    ihdr[11] = 0;
    ihdr[12] = 0;

    const compressed = zlib.deflateSync(raw, { level: 9 });
    return Buffer.concat([
        Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
        pngChunk('IHDR', ihdr),
        pngChunk('IDAT', compressed),
        pngChunk('IEND', Buffer.alloc(0)),
    ]);
}

const outDir = path.join(__dirname, '..', 'android-app', 'src-tauri', 'icons');
fs.mkdirSync(outDir, { recursive: true });

const targets = [
    ['32x32.png', 32],
    ['128x128.png', 128],
    ['128x128@2x.png', 256],
    ['icon.png', 512],
];

for (const [name, sz] of targets) {
    fs.writeFileSync(path.join(outDir, name), createIconPng(sz));
}
console.log('Generated RGBA icons in', outDir);
