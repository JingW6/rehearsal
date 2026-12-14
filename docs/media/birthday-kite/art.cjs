// The Birthday Kite. Native 480 x 270 sprites and scenery. Edges lie on an integer grid.
const { createCanvas } = require('@napi-rs/canvas')
const W = 480,
  H = 270,
  round = Math.round,
  { sin, cos, sqrt, abs, floor, max, min, PI } = Math
const palette =
  '141116 1d1920 28222c 352e39 4a424f 665064 875d75 a86274 c97b71 e49162 f4ad70 f9ce9c fbe1c1 f4f2f5 6e2a54 8a2f6b b74575 d96b78 f2ad63 ffd074 fff1b0 372438 572f54 8a2f6b b85b94 e08bc0 f6e9f1 302538 493250 735673 9e839e c3aabd ded3df f6e9f1 eebdd0 d98db3 b66d98 8a4976 5f3457 442842 48344f 805d7a a57c98 dc9ab5 ffc18f 644560 433545 362533 604269 885c90 ae7dad cb98be e6b6ce f0cedc f4e3e9 f8df9c f0c47b d1bd79 a6b779 709771 527664 375360 393747 e95b87 d33e73 922358 ffa8c0 ffbf68 3577b4 549eda aedcf4 d1c797 b4bb90 8f9d83 6a817d 5c6577'
    .split(' ')
    .map((x) => parseInt('ff' + x.slice(4) + x.slice(2, 4) + x.slice(0, 2), 16))
const canvas = createCanvas(W, H),
  g = canvas.getContext('2d'),
  img = g.createImageData(W, H),
  pix = new Uint32Array(img.data.buffer)
let x0 = 0,
  y0 = 0,
  S = 1,
  seed = 89
function rng() {
  seed = (seed * 16807) % 2147483647
  return seed / 2147483647
}
function set(n) {
  seed = n
}
function origin(x = 0, y = 0, s = 1) {
  x0 = round(x)
  y0 = round(y)
  S = s
}
function r(x, y, w, h, c) {
  x = round(x * S) + x0
  y = round(y * S) + y0
  const right = min(W, x + round(w * S)),
    bottom = min(H, y + round(h * S))
  x = max(x, 0)
  if (x >= right || y >= bottom) return
  const color = palette[c]
  for (let i = max(y, 0); i < bottom; i++) pix.fill(color, i * W + x, i * W + right)
}
function line(x, y, X, Y, c, w = 1) {
  const d = max(1, abs(round(X - x)), abs(round(Y - y)))
  for (let k = 0; k <= d; k++) r(x + ((X - x) * k) / d, y + ((Y - y) * k) / d, w, w, c)
}
function path(c, w, ...v) {
  for (let j = 2; j < v.length; j += 2) line(v[j - 2], v[j - 1], v[j], v[j + 1], c, w)
}
function oval(x, y, w, h, c) {
  for (let i = -h; i <= h; i++) {
    let n = round(w * sqrt(1 - (i / (h + 0.1)) ** 2))
    r(x - n, y + i, 2 * n + 1, 1, c)
  }
}
function poly(c, ...p) {
  let a = 999,
    b = -999
  for (let j = 1; j < p.length; j += 2) {
    a = min(a, p[j])
    b = max(b, p[j])
  }
  for (let y = Math.ceil(a); y < b; y++) {
    let xx = []
    for (let i = 0; i < p.length; i += 2) {
      const j = (i + 2) % p.length,
        A = p[i + 1],
        B = p[j + 1]
      if ((A <= y && y < B) || (B <= y && y < A)) xx.push(round(p[i] + ((p[j] - p[i]) * (y - A)) / (B - A)))
    }
    xx.sort((a, b) => a - b)
    for (let k = 0; k < xx.length; k += 2) r(xx[k], y, xx[k + 1] - xx[k], 1, c)
  }
}
function stamp(x, y, a, p) {
  for (let j = 0; j < a.length; j++)
    for (let i = 0; i < a[j].length; i++) {
      let k = a[j][i]
      if (k !== '.') r(x + i, y + j, 1, 1, p[k])
    }
}
function star(x, y, c, u = 2) {
  r(x - u, y, 1 + u * 2, 1, c)
  r(x, y - u, 1, u * 2 + 1, c)
}
const skip = (i, top) => Math.max(0, Math.min(1, i / top))
function lamp(x, y, m = 1, on = true, style = 0) {
  if (m === 0) {
    r(x - 1, y, 3, 4, on ? 17 : 14)
    r(x, y, 1, 3, on ? 20 : 35)
    r(x, y + 4, 1, 1, 3)
    return
  }
  const colors = on ? (style ? [8, 10, 19, 20, 13] : [15, 17, 18, 19, 20]) : [3, 4, 5, 6, 41]
  const [a, b, c, d, e] = colors
  const w = m * 3,
    h = 4 * m
  oval(x, y, w, h, a)
  oval(x, y, w - 1, h - 1, b)
  r(x - m, y - h + 1, 2 * m + 1, 2 * h - 1, c)
  r(x - m, y - h + 2, 2 * m, 2 * h - 4, d)
  r(x - m + 1, y - h + 2, m, 2 * h - 4, e)
  if (m >= 2) {
    for (let i = -h + 3; i < h - 1; i += 3) {
      r(x - w + 1, y + i, 2 * w - 1, 1, b)
      r(x - m * 2, y + i, 3 * m, 1, c)
    }
  }
  r(x - 2 * m, y - h, 4 * m + 1, m, 3)
  r(x - 2 * m, y + h - m + 1, 4 * m + 1, m, 3)
  r(x, y + h + 1, 1, m * 2, on ? 18 : 5)
}
function crate(x, y, w = 22, h = 17, paper = false) {
  r(x, y, w, h, 47)
  r(x + 1, y + 1, w - 2, h - 2, paper ? 10 : 8)
  r(x + w - 6, y + 1, 5, h - 2, paper ? 8 : 7)
  r(x + 1, y + 1, w - 2, 1, 11)
  if (paper) {
    r(x + round(w * 0.34), y + 1, 4, round(h * 0.45), 11)
    r(x + 2, y + h - 7, 7, 5, 12)
    r(x + 3, y + h - 5, 4, 1, 5)
  } else {
    for (let k = 4; k < h - 2; k += 4) r(x + 1, y + k, w - 2, 1, 5)
    line(x + 2, y + h - 3, x + w - 7, y + 2, 10, 2)
    r(x + 1, y + 1, 2, h - 2, 9)
    r(x + w - 7, y + 1, 2, h - 2, 9)
  }
}
function cat(x, y, t, act = 'idle', fur = 0, sz = 1) {
  // Parent and kitten. Pin the paws, animate ears, tail and expression.
  origin(x, y, sz)
  const out = 0,
    A = fur ? 45 : 8,
    B = fur ? 30 : 10,
    C = fur ? 31 : 11,
    D = fur ? 13 : 12,
    bib = fur ? 64 : 23,
    edge = fur ? 63 : 24
  const wave = round(3 * sin(t * 4)),
    tail = round(4 * sin(t * 3.8))
  path(out, 5, 11, -6, 19, -8, 22, -14, 21 + tail, -18)
  path(A, 3, 12, -5, 20, -7, 23, -13, 22 + tail, -17)
  r(22 + tail, -17, 3, 3, D)
  const bob = (act === 'leap' ? round(-7 * max(0, sin(t * 5))) : 0) + round(sin(t * 3) * 0.64)
  y0 += bob * sz
  oval(0, -9, 14, 10, out)
  oval(0, -10, 13, 10, A)
  oval(-1, -10, 12, 9, B)
  oval(0, -7, 8, 6, D)
  r(-11, -12, 22, 4, bib)
  r(-7, -10, 5, 6, edge)
  oval(1, -11, 3, 3, out)
  oval(1, -11, 2, 2, 19)
  r(0, -10, 3, 1, 9)
  for (let f of [-1, 1]) {
    oval(8 * f, -2, 5, 3, out)
    oval(8 * f, -2, 4, 2, D)
    if (act === 'make') continue
    let v = act === 'leap' ? wave + 4 : act === 'write' ? round(sin(t * 12 + f)) : 0
    oval(f * 12, -9 - v, 3, 4, out)
    oval(f * 12, -9 - v, 2, 3, C)
    r(f * 12 - 1, -9 - v, 3, 2, D)
  }
  // ears and cheeks
  poly(out, -16, -21, -16, -41, -13, -41, -5, -34, 5, -34, 13, -41, 16, -41, 16, -21)
  for (let f of [-1, 1]) {
    poly(B, 14 * f, -39, 6 * f, -32, 15 * f, -26)
    poly(35, 13 * f, -36, 9 * f, -31, 14 * f, -28)
  }
  oval(0, -24, 18, 12, out)
  oval(0, -25, 17, 11, A)
  oval(-1, -25, 16, 10, B)
  oval(-7, -21, 9, 6, D)
  oval(7, -21, 9, 6, D)
  oval(0, -20, 11, 6, D)
  r(-2, -27, 5, 8, D)
  r(-1, -29, 3, 3, D)
  for (let i = -1; i <= 1; i++) r(i * 5 - 1, -35 + abs(i), 3, 4 - abs(i), A)
  if (fur) {
    const bow = -34
    path(out, 3, -15, bow - 5, -5, bow + 4, -5, bow - 5, -15, bow + 4, -15, bow - 5)
    poly(64, -15, bow - 4, -5, bow + 5, -4, bow - 4, -15, bow + 5)
    r(-9, bow - 1, 2, 4, 66)
    r(-14, bow - 2, 2, 2, 66)
  }
  const blink = (t + 0.52 + fur) % 3.1 < 0.15
  for (let f of [-1, 1]) {
    const cx = f * 8
    if (act === 'leap') {
      path(out, 2, cx - 3, -23, cx, -26, cx + 2, -23)
    } else if (blink) {
      r(cx - 3, -23, 6, 1, out)
    } else {
      oval(cx, -24, 2, 3, out)
      r(cx - 1, -26, 2, 2, 13)
      if (act === 'sad') line(cx - 2, -29 - f, cx + 2, -29 + f, 5)
    }
    r(f * 12 - 2, -21, 4, 2, 43)
    line(f * 14, -20, f * 19, -21, 47)
    line(f * 13, -18, f * 18, -17, 47)
  }
  r(-1, -22, 3, 2, 6)
  r(0, -20, 1, 2, 0)
  if (act === 'sad') oval(0, -17, 1, 2, 47)
  else path(47, 1, -3, -19, -2, -18, 0, -19, 2, -18, 3, -19)
  origin()
}
function van(x, y, t, alt = 0, sz = 1, rolling = true) {
  origin(x, y, sz)
  const a = alt ? 37 : 21,
    b = alt ? 15 : 23,
    c = alt ? 17 : 24,
    d = alt ? 10 : 25
  oval(0, 0, 44, 3, 1)
  for (let k of [-26, 27]) {
    oval(k, -6, 7, 7, 0)
    oval(k, -6, 5, 5, 2)
    oval(k, -6, 3, 3, 30)
    r(k - 1, -7, 3, 3, 4)
    r(k + round(3 * sin(rolling ? t * 19 : 0)), -6 + round(3 * cos(rolling ? t * 19 : 0)), 1, 1, 12)
  }
  const shake = rolling ? round(sin(t * 19) * 0.57) : 0
  y0 += shake * sz
  r(-40, -15, 82, 7, 0)
  r(-41, -10, 85, 2, 5)
  r(-41, -35, 54, 24, 2)
  r(-40, -34, 52, 21, 11)
  r(-38, -32, 48, 18, 12)
  r(-41, -35, 54, 2, 13)
  r(-41, -17, 54, 3, c)
  r(-41, -14, 54, 3, a)
  r(-41, -13, 52, 1, b)
  for (let k = -36; k < 10; k += 7) r(k, -31, 1, 12, 33)
  r(-36, -26, 12, 2, b)
  r(-32, -22, 10, 1, c)
  // Express lantern seal.
  poly(68, -14, -32, -9, -27, -14, -20, -19, -27)
  poly(27, -14, -32, -9, -27, -14, -20)
  r(-7, -26, 10, 2, b)
  r(-7, -22, 6, 1, c)
  poly(a, 13, -31, 31, -31, 37, -20, 42, -18, 42, -10, 13, -10)
  poly(c, 14, -29, 30, -29, 36, -19, 41, -17, 41, -12, 14, -12)
  poly(1, 16, -28, 29, -28, 34, -19, 16, -19)
  poly(28, 17, -27, 28, -27, 32, -20, 17, -20)
  line(25, -27, 29, -21, 30, 1)
  r(14, -31, 18, 2, d)
  r(15, -17, 24, 3, b)
  r(17, -17, 5, 1, 12)
  r(38, -16, 4, 3, 20)
  r(38, -11, 6, 2, 12)
  r(-42, -16, 2, 3, 16)
  r(18, -27, 2, 4, 11)
  r(23, -27, 2, 4, 11)
  r(18, -25, 7, 5, 10)
  r(23, -24, 1, 2, 1)
  r(21, -21, 4, 1, 12)
  if (rolling)
    for (let i = 0; i < 3; i++) {
      const f = (t * 3 + i / 3) % 1
      oval(-42 - 18 * f, -6 - f * 6, 1 + round(2 * f), 1 + round(f), i % 2 ? 32 : 30)
    }
  origin()
}
function print() {
  g.putImageData(img, 0, 0)
  return canvas
}
module.exports = {
  r,
  line,
  path,
  poly,
  oval,
  cat,
  stamp,
  crate,
  origin,
  lamp,
  star,
  van,
  print,
  set,
  rng,
  palette,
  pix,
}
