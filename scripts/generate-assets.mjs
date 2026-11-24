import fs from 'node:fs'
import path from 'node:path'
import zlib from 'node:zlib'
import { fileURLToPath } from 'node:url'

// Precompute CRC32 table
const crcTable = new Uint32Array(256)
for (let n = 0; n < 256; n++) {
  let c = n
  for (let k = 0; k < 8; k++) {
    c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1
  }
  crcTable[n] = c
}

function crc32(buf) {
  let crc = -1
  for (let i = 0; i < buf.length; i++) {
    crc = crcTable[(crc ^ buf[i]) & 0xff] ^ (crc >>> 8)
  }
  return (crc ^ -1) >>> 0
}

function createPng(width, height, renderPixel) {
  // Row filter 0 (None) followed by width * 4 bytes RGBA
  const rawStride = 1 + width * 4
  const rawData = Buffer.alloc(rawStride * height)

  for (let y = 0; y < height; y++) {
    const rowOffset = y * rawStride
    rawData[rowOffset] = 0 // None filter
    for (let x = 0; x < width; x++) {
      const [r, g, b, a] = renderPixel(x, y, width, height)
      const pxOffset = rowOffset + 1 + x * 4
      rawData[pxOffset] = r
      rawData[pxOffset + 1] = g
      rawData[pxOffset + 2] = b
      rawData[pxOffset + 3] = a
    }
  }

  const deflated = zlib.deflateSync(rawData, { level: 9 })

  function chunk(type, data) {
    const typeBuf = Buffer.from(type, 'ascii')
    const lenBuf = Buffer.alloc(4)
    lenBuf.writeUInt32BE(data.length, 0)
    const crcBuf = Buffer.alloc(4)
    const combined = Buffer.concat([typeBuf, data])
    crcBuf.writeUInt32BE(crc32(combined), 0)
    return Buffer.concat([lenBuf, combined, crcBuf])
  }

  const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])
  const ihdr = Buffer.alloc(13)
  ihdr.writeUInt32BE(width, 0)
  ihdr.writeUInt32BE(height, 4)
  ihdr[8] = 8 // 8-bit depth
  ihdr[9] = 6 // RGBA
  ihdr[10] = 0 // Deflate
  ihdr[11] = 0 // Filter 0
  ihdr[12] = 0 // No interlace

  return Buffer.concat([
    sig,
    chunk('IHDR', ihdr),
    chunk('IDAT', deflated),
    chunk('IEND', Buffer.alloc(0))
  ])
}

// Render LuminaDock icon graphic: Translucent rounded glass tile with glowing diamond/dock prism
function renderLuminaIcon(x, y, w, h) {
  const cx = w / 2
  const cy = h / 2
  const minDim = Math.min(w, h)
  const radius = minDim * 0.42

  // Background subtle dark tone
  const dx = (x - cx) / radius
  const dy = (y - cy) / radius
  const dist = Math.sqrt(dx * dx + dy * dy)

  // Inner dock shape / rounded squircle
  const squircle = Math.pow(Math.abs(dx), 3.5) + Math.pow(Math.abs(dy), 3.5)

  if (squircle <= 1.0) {
    // Glass surface gradient: #3A4C76 to #7C9CFF
    const grad = (y / h) * 0.8 + 0.2
    const edge = 1.0 - squircle
    const alpha = Math.min(255, Math.round(240 * Math.min(1.0, edge * 8)))

    // Diamond prism highlight in center
    const pdx = Math.abs(x - cx) / (radius * 0.5)
    const pdy = Math.abs(y - cy) / (radius * 0.5)
    const prism = pdx + pdy

    if (prism <= 1.0) {
      // Vivid bright cyan/white center
      const pLight = 1.0 - prism
      const r = Math.round(180 + 75 * pLight)
      const g = Math.round(210 + 45 * pLight)
      const b = 255
      return [r, g, b, 255]
    }

    const r = Math.round(58 + (124 - 58) * grad)
    const g = Math.round(76 + (156 - 76) * grad)
    const b = Math.round(118 + (255 - 118) * grad)
    return [r, g, b, alpha]
  }

  // Soft glow outside squircle
  if (squircle <= 1.35) {
    const glow = 1.0 - (squircle - 1.0) / 0.35
    const a = Math.round(50 * glow * glow)
    return [124, 156, 255, a]
  }

  return [0, 0, 0, 0]
}

// Splash screen: #1E2024 background with centered glowing LuminaDock logo
function renderSplash(x, y, w, h) {
  const cx = w / 2
  const cy = h / 2
  const distCenter = Math.sqrt(Math.pow(x - cx, 2) + Math.pow(y - cy, 2))

  // Logo in center (size 120x120)
  const logoSize = 100
  const lx = x - (cx - logoSize / 2)
  const ly = y - (cy - logoSize / 2)

  if (lx >= 0 && lx < logoSize && ly >= 0 && ly < logoSize) {
    const px = renderLuminaIcon(lx, ly, logoSize, logoSize)
    if (px[3] > 0) {
      // Alpha blend over #1E2024
      const a = px[3] / 255
      const bgR = 0x1e, bgG = 0x20, bgB = 0x24
      return [
        Math.round(px[0] * a + bgR * (1 - a)),
        Math.round(px[1] * a + bgG * (1 - a)),
        Math.round(px[2] * a + bgB * (1 - a)),
        255
      ]
    }
  }

  // Radial subtle background ambient glow around center
  const glow = Math.max(0, 1 - distCenter / 300)
  const r = Math.round(0x1e + 20 * glow)
  const g = Math.round(0x20 + 26 * glow)
  const b = Math.round(0x24 + 48 * glow)
  return [r, g, b, 255]
}

export function generateAllAssets(outputDirs) {
  const specs = [
    { name: 'Square44x44Logo.png', w: 44, h: 44, fn: renderLuminaIcon },
    { name: 'Square150x150Logo.png', w: 150, h: 150, fn: renderLuminaIcon },
    { name: 'Wide310x150Logo.png', w: 310, h: 150, fn: renderLuminaIcon },
    { name: 'StoreLogo.png', w: 50, h: 50, fn: renderLuminaIcon },
    { name: 'SplashScreen.png', w: 620, h: 300, fn: renderSplash },
  ]

  // Scale variants keep tiles and the Store logo sharp on high-DPI displays.
  // The unsuffixed files stay as the 100% fallback referenced by the manifest.
  for (const spec of specs.slice()) {
    if (spec.name === 'SplashScreen.png') continue
    for (const scale of [200, 400]) {
      specs.push({
        name: spec.name.replace('.png', `.scale-${scale}.png`),
        w: spec.w * scale / 100,
        h: spec.h * scale / 100,
        fn: spec.fn,
      })
    }
  }
  specs.push({ name: 'SplashScreen.scale-200.png', w: 1240, h: 600, fn: renderSplash })

  for (const dir of outputDirs) {
    fs.mkdirSync(dir, { recursive: true })
    for (const spec of specs) {
      const filePath = path.join(dir, spec.name)
      const pngBuffer = createPng(spec.w, spec.h, spec.fn)
      fs.writeFileSync(filePath, pngBuffer)
      console.log(`Generated ${path.relative(process.cwd(), filePath)} (${spec.w}x${spec.h})`)
    }
  }
}

export function writeStoreListingIcon(file) {
  fs.mkdirSync(path.dirname(file), { recursive: true })
  fs.writeFileSync(file, createPng(300, 300, renderLuminaIcon))
}

export function buildRuntimeIcons() {
  const sizes = [16, 24, 32, 48, 64, 128, 256]
  const entries = sizes.map(size => ({ size, png: createPng(size, size, renderLuminaIcon) }))
  const directory = Buffer.alloc(6 + entries.length * 16)
  directory.writeUInt16LE(1, 2)
  directory.writeUInt16LE(entries.length, 4)
  let offset = directory.length
  for (const [i, { size, png }] of entries.entries()) {
    const base = 6 + i * 16
    directory[base] = directory[base + 1] = size === 256 ? 0 : size
    directory.writeUInt16LE(1, base + 4)
    directory.writeUInt16LE(32, base + 6)
    directory.writeUInt32LE(png.length, base + 8)
    directory.writeUInt32LE(offset, base + 12)
    offset += png.length
  }
  return {
    tray: entries.find(entry => entry.size === 32).png,
    executable: Buffer.concat([directory, ...entries.map(entry => entry.png)]),
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
  const dirs = [
    path.join(root, 'resources', 'assets'),
    path.join(root, 'packaging', 'assets')
  ]
  generateAllAssets(dirs)
  const runtime = buildRuntimeIcons()
  fs.writeFileSync(path.join(root, 'resources', 'tray.png'), runtime.tray)
  fs.writeFileSync(path.join(root, 'resources', 'lumen.ico'), runtime.executable)
}
