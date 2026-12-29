// AES-256-GCM for the page. Browsers have it, but only for pages that came over HTTPS. One from a computer in the same network
// doesn't, so there is a slower one here for that. See `src/cipher.rs` for what a sealed part is.
"use strict";

const soft = (() => {
  const SBOX = new Uint8Array(256);
  const T = [0, 1, 2, 3].map(() => new Uint32Array(256));
  {
    let p = 1, q = 1;
    do {
      p = p ^ (p << 1) ^ (p & 0x80 ? 0x11b : 0);
      p &= 0xff;
      q ^= q << 1; q ^= q << 2; q ^= q << 4; q &= 0xff;
      if (q & 0x80) q ^= 0x09;
      const x = q ^ (q << 1 | q >> 7) ^ (q << 2 | q >> 6) ^ (q << 3 | q >> 5) ^ (q << 4 | q >> 4);
      SBOX[p] = (x ^ 0x63) & 0xff;
    } while (p !== 1);
    SBOX[0] = 0x63;
    for (let i = 0; i < 256; i++) {
      const s = SBOX[i], s2 = (s << 1 ^ (s & 0x80 ? 0x11b : 0)) & 0xff, s3 = s2 ^ s;
      const t = (s2 << 24 | s << 16 | s << 8 | s3) >>> 0;
      T[0][i] = t;
      T[1][i] = (t >>> 8 | t << 24) >>> 0;
      T[2][i] = (t >>> 16 | t << 16) >>> 0;
      T[3][i] = (t >>> 24 | t << 8) >>> 0;
    }
  }
  const word = (b, i) => (b[i] << 24 | b[i + 1] << 16 | b[i + 2] << 8 | b[i + 3]) >>> 0;
  const sub = (w) => (SBOX[w >>> 24] << 24 | SBOX[w >>> 16 & 255] << 16 | SBOX[w >>> 8 & 255] << 8 | SBOX[w & 255]) >>> 0;

  function expand(key) {
    const w = new Uint32Array(60);
    for (let i = 0; i < 8; i++) w[i] = word(key, i * 4);
    let round = 1;
    for (let i = 8; i < 60; i++) {
      let t = w[i - 1];
      if (i % 8 === 0) {
        t = sub((t << 8 | t >>> 24) >>> 0) ^ round << 24;
        round <<= 1;
      } else if (i % 8 === 4) {
        t = sub(t);
      }
      w[i] = w[i - 8] ^ t;
    }
    return w;
  }

  function block(w, a, b, c, d, out) {
    const [T0, T1, T2, T3] = T;
    a ^= w[0]; b ^= w[1]; c ^= w[2]; d ^= w[3];
    let k = 4;
    for (let round = 1; round < 14; round++, k += 4) {
      const e = T0[a >>> 24] ^ T1[b >>> 16 & 255] ^ T2[c >>> 8 & 255] ^ T3[d & 255] ^ w[k];
      const f = T0[b >>> 24] ^ T1[c >>> 16 & 255] ^ T2[d >>> 8 & 255] ^ T3[a & 255] ^ w[k + 1];
      const g = T0[c >>> 24] ^ T1[d >>> 16 & 255] ^ T2[a >>> 8 & 255] ^ T3[b & 255] ^ w[k + 2];
      const h = T0[d >>> 24] ^ T1[a >>> 16 & 255] ^ T2[b >>> 8 & 255] ^ T3[c & 255] ^ w[k + 3];
      a = e; b = f; c = g; d = h;
    }
    const last = (p, q, r, s, key) =>
      (SBOX[p >>> 24] << 24 | SBOX[q >>> 16 & 255] << 16 | SBOX[r >>> 8 & 255] << 8 | SBOX[s & 255]) ^ key;
    out[0] = last(a, b, c, d, w[56]);
    out[1] = last(b, c, d, a, w[57]);
    out[2] = last(c, d, a, b, w[58]);
    out[3] = last(d, a, b, c, w[59]);
  }

  // Multiples of the key for the checksum, for each half byte, and what falls out at the end
  const REST = [0x0000, 0x1c20, 0x3840, 0x2460, 0x7080, 0x6ca0, 0x48c0, 0x54e0,
    0xe100, 0xfd20, 0xd940, 0xc560, 0x9180, 0x8da0, 0xa9c0, 0xb5e0];

  function table(h) {
    const m = new Uint32Array(64);
    let [a, b, c, d] = h;
    for (let i = 8; i > 0; i >>= 1) {
      m.set([a, b, c, d], i * 4);
      const low = d & 1;
      d = (d >>> 1 | c << 31) >>> 0;
      c = (c >>> 1 | b << 31) >>> 0;
      b = (b >>> 1 | a << 31) >>> 0;
      a = (a >>> 1 ^ (low ? 0xe1000000 : 0)) >>> 0;
    }
    for (let i = 2; i < 16; i <<= 1) {
      for (let j = 1; j < i; j++) {
        for (let k = 0; k < 4; k++) m[(i + j) * 4 + k] = m[i * 4 + k] ^ m[j * 4 + k];
      }
    }
    return m;
  }

  function hash(m, state, data) {
    let [a, b, c, d] = state;
    const last = new Uint8Array(16);
    for (let at = 0; at < data.length; at += 16) {
      let from = data, i = at;
      if (at + 16 > data.length) {
        last.fill(0);
        last.set(data.subarray(at));
        from = last;
        i = 0;
      }
      a ^= word(from, i); b ^= word(from, i + 4); c ^= word(from, i + 8); d ^= word(from, i + 12);
      let e = 0, f = 0, g = 0, h = 0;
      for (let n = 0; n < 32; n++) {
        const w = n < 8 ? d : n < 16 ? c : n < 24 ? b : a;
        const half = (w >>> (n % 8) * 4 & 15) * 4;
        if (n > 0) {
          const rest = REST[h & 15];
          h = h >>> 4 | g << 28;
          g = g >>> 4 | f << 28;
          f = f >>> 4 | e << 28;
          e = e >>> 4 ^ rest << 16;
        }
        e ^= m[half]; f ^= m[half + 1]; g ^= m[half + 2]; h ^= m[half + 3];
      }
      a = e; b = f; c = g; d = h;
    }
    state.set([a, b, c, d]);
  }

  function counter(w, nonce, data) {
    const out = new Uint8Array(data.length);
    const [a, b, c] = [word(nonce, 0), word(nonce, 4), word(nonce, 8)];
    const key = new Int32Array(4);
    for (let at = 0, n = 2; at < data.length; at += 16, n++) {
      block(w, a, b, c, n, key);
      const most = Math.min(16, data.length - at);
      for (let i = 0; i < most; i++) out[at + i] = data[at + i] ^ key[i >> 2] >>> 24 - (i & 3) * 8;
    }
    return out;
  }

  function tag(w, nonce, aad, sealed) {
    const h = new Int32Array(4), first = new Int32Array(4), state = new Uint32Array(4);
    block(w, 0, 0, 0, 0, h);
    const m = table(new Uint32Array(h));
    hash(m, state, aad);
    hash(m, state, sealed);
    const lengths = new DataView(new ArrayBuffer(16));
    lengths.setBigUint64(0, BigInt(aad.length) * 8n);
    lengths.setBigUint64(8, BigInt(sealed.length) * 8n);
    hash(m, state, new Uint8Array(lengths.buffer));
    block(w, word(nonce, 0), word(nonce, 4), word(nonce, 8), 1, first);
    const out = new DataView(new ArrayBuffer(16));
    for (let i = 0; i < 4; i++) out.setUint32(i * 4, (state[i] ^ first[i]) >>> 0);
    return new Uint8Array(out.buffer);
  }

  return {
    seal(key, nonce, aad, data) {
      const w = expand(key), sealed = counter(w, nonce, data), whole = new Uint8Array(data.length + 16);
      whole.set(sealed);
      whole.set(tag(w, nonce, aad, sealed), data.length);
      return whole;
    },
    open(key, nonce, aad, whole) {
      if (whole.length < 16) throw new Error("too short");
      const w = expand(key), sealed = whole.subarray(0, whole.length - 16), there = whole.subarray(whole.length - 16);
      const right = tag(w, nonce, aad, sealed);
      let wrong = 0;
      for (let i = 0; i < 16; i++) wrong |= right[i] ^ there[i];
      if (wrong) throw new Error("it was changed");
      return counter(w, nonce, sealed);
    },
  };
})();

class Cipher {
  constructor(key, isSoft) {
    this.key = key;
    this.isSoft = isSoft || !globalThis.crypto?.subtle;
  }

  static parse(text) {
    const plain = atob(text.replace(/-/g, "+").replace(/_/g, "/"));
    const key = Uint8Array.from(plain, (c) => c.charCodeAt(0));
    if (key.length !== 32) throw new Error("the key is wrong");
    return new Cipher(key);
  }

  static context(drop, number) {
    const name = new TextEncoder().encode(drop), out = new Uint8Array(name.length + 4);
    out.set(name);
    new DataView(out.buffer).setUint32(name.length, number);
    return out;
  }

  async subtle() {
    this.imported ??= crypto.subtle.importKey("raw", this.key, "AES-GCM", false, ["encrypt", "decrypt"]);
    return this.imported;
  }

  async seal(drop, number, data) {
    const iv = crypto.getRandomValues(new Uint8Array(12)), additionalData = Cipher.context(drop, number);
    const sealed = this.isSoft
      ? soft.seal(this.key, iv, additionalData, data)
      : new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData }, await this.subtle(), data));
    const whole = new Uint8Array(12 + sealed.length);
    whole.set(iv);
    whole.set(sealed, 12);
    return whole;
  }

  async open(drop, number, whole) {
    const iv = whole.subarray(0, 12), sealed = whole.subarray(12), additionalData = Cipher.context(drop, number);
    if (this.isSoft) return soft.open(this.key, iv, additionalData, sealed);
    return new Uint8Array(await crypto.subtle.decrypt({ name: "AES-GCM", iv, additionalData }, await this.subtle(), sealed));
  }
}
