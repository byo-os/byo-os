// Several files as one, without making them smaller. A browser may otherwise ask about each of them.
"use strict";

const CRC = Uint32Array.from({ length: 256 }, (_, n) => {
  for (let i = 0; i < 8; i++) n = n & 1 ? n >>> 1 ^ 0xedb88320 : n >>> 1;
  return n;
});

function crc(before, data) {
  let c = ~before;
  for (let i = 0; i < data.length; i++) c = CRC[(c ^ data[i]) & 255] ^ c >>> 8;
  return ~c >>> 0;
}

/** Old programs can't read larger ones. */
const LARGEST_ZIP = 0xf0000000;

function zip() {
  const pieces = [], entries = [];
  let at = 0;
  const now = new Date();
  const time = now.getHours() << 11 | now.getMinutes() << 5 | now.getSeconds() >> 1;
  const day = Math.max(0, now.getFullYear() - 1980) << 9 | now.getMonth() + 1 << 5 | now.getDate();
  const put = (piece, length) => { pieces.push(piece); at += length; };
  const head = (length, fields) => {
    const view = new DataView(new ArrayBuffer(length));
    let i = 0;
    for (const [size, value] of fields) {
      if (size === 4) view.setUint32(i, value, true); else view.setUint16(i, value, true);
      i += size;
    }
    return new Uint8Array(view.buffer);
  };
  const about = (e) => [[2, 20], [2, 0x800], [2, 0], [2, time], [2, day], [4, e.crc], [4, e.size], [4, e.size], [2, e.name.length]];
  return {
    /** `parts` are bytes, or blobs of which the checksum is known already. */
    add(name, parts, known) {
      const size = parts.reduce((sum, p) => sum + (p.size ?? p.length), 0);
      const sum = known ?? parts.reduce(crc, 0);
      const e = { name: new TextEncoder().encode(name), size, crc: sum, at };
      entries.push(e);
      put(head(30, [[4, 0x04034b50], ...about(e), [2, 0]]), 30);
      put(e.name, e.name.length);
      parts.forEach((p) => put(p, p.size ?? p.length));
    },
    end() {
      const begin = at;
      for (const e of entries) {
        put(head(46, [[4, 0x02014b50], [2, 20], ...about(e), [2, 0], [2, 0], [2, 0], [2, 0], [4, 0], [4, e.at]]), 46);
        put(e.name, e.name.length);
      }
      const size = at - begin;
      put(head(22, [[4, 0x06054b50], [2, 0], [2, 0], [2, entries.length], [2, entries.length], [4, size], [4, begin], [2, 0]]), 22);
      return new Blob(pieces, { type: "application/zip" });
    },
  };
}
