// A minimal ZIP writer (stored, no compression): PNGs are already compressed.

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c >>> 0;
  }
  return table;
})();

export function crc32(bytes) {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) c = CRC_TABLE[(c ^ bytes[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

const encoder = new TextEncoder();

/**
 * Builds a ZIP archive from `[name, bytes or text]` entries. Times are fixed at
 * 1 January 2025, so the same files always give the same archive.
 */
export function zip(entries) {
  const files = entries.map(([name, data]) => {
    const bytes = typeof data === "string" ? encoder.encode(data) : data;
    return { name: encoder.encode(name), bytes, crc: crc32(bytes) };
  });
  const TIME = 0;
  const DATE = ((2025 - 1980) << 9) | (1 << 5) | 1;
  let size = 22;
  for (const f of files) size += 30 + f.name.length + f.bytes.length + 46 + f.name.length;
  if (size > 0xffffffff || files.length > 0xffff) throw new Error("archive too large");
  const out = new Uint8Array(size);
  const view = new DataView(out.buffer);
  let at = 0;
  const u16 = (v) => { view.setUint16(at, v, true); at += 2; };
  const u32 = (v) => { view.setUint32(at, v, true); at += 4; };
  const offsets = [];
  for (const f of files) {
    offsets.push(at);
    u32(0x04034b50); u16(20); u16(0x0800); u16(0); u16(TIME); u16(DATE);
    u32(f.crc); u32(f.bytes.length); u32(f.bytes.length); u16(f.name.length); u16(0);
    out.set(f.name, at); at += f.name.length;
    out.set(f.bytes, at); at += f.bytes.length;
  }
  const central = at;
  files.forEach((f, i) => {
    u32(0x02014b50); u16(20); u16(20); u16(0x0800); u16(0); u16(TIME); u16(DATE);
    u32(f.crc); u32(f.bytes.length); u32(f.bytes.length); u16(f.name.length);
    u16(0); u16(0); u16(0); u16(0); u32(0); u32(offsets[i]);
    out.set(f.name, at); at += f.name.length;
  });
  const centralSize = at - central;
  u32(0x06054b50); u16(0); u16(0); u16(files.length); u16(files.length);
  u32(centralSize); u32(central); u16(0);
  return out;
}
