const A = require('./art.cjs')
const { r, line, path, oval, poly, stamp, crate, origin, cat, van, star, print, pix, palette, set, rng } = A
const { round, sin, cos, abs, min, max, floor, sqrt } = Math
const sat = (x) => min(1, max(0, x)),
  out = (x) => 1 - (1 - sat(x)) ** 3,
  smooth = (x) => sat(x) ** 2 * (3 - 2 * sat(x))
function sky(t, evening = false) {
  const cols = evening
    ? [3, 39, 38, 41, 36, 35, 43, 44, 10, 11, 12]
    : [48, 49, 50, 50, 51, 51, 52, 52, 53, 53, 54]
  for (let i = 0; i < 11; i++) r(0, i * 17, 480, 17, cols[i])
  const x = evening ? 405 : 384,
    y = evening ? 96 : 61
  oval(x, y, 32, 32, evening ? 43 : 52)
  oval(x, y, 26, 26, evening ? 44 : 53)
  oval(x, y, 22, 22, evening ? 20 : 13)
  set(197)
  for (let j = 0; j < 15; j++) {
    const x = round((82 + j * 175 + 650 - (2 + (j % 4)) * t) % 650) - 100,
      y = round(59 + rng() * 100)
    const c = evening ? 42 : 53,
      d = evening ? 34 : 54
    const w = 6 + round(rng() * 15)
    for (let i = 0; i < 6; i++) {
      const f = round(0.5 * w + rng() * w * 0.44)
      oval(x + i * w * 0.82, y, round(f * 1.16), round((1 - 0.17 * abs(i - 3)) * f), c)
      oval(x + i * w * 0.82 - 1, y - 2, round(f * 1.08), round((1 - 0.17 * abs(i - 3)) * f), d)
    }
    r(x - w * 2, y, w * 8, 3, d)
    r(x - w, y + 3, 6 * w, 2, c)
  }
  for (let k = 0; k < 4; k++) {
    const xx = round((262 + t * 12 + 14 * k) % 510),
      yy = round(87 - 1.7 * t + sin(t * 0.69 + k) * 5 + k * 1.5)
    const w = round(sin(t * 4 + k) * 2)
    path(28, 1, xx - 3, yy - w, xx, yy, xx + 3, yy - w)
  }
}
function cottage(x, y, t, evening) {
  r(x - 17, y - 22, 34, 23, evening ? 6 : 11)
  r(x - 16, y - 20, 23, 21, evening ? 41 : 12)
  r(x + 6, y - 35, 6, 17, 7)
  r(x + 6, y - 35, 7, 2, 8)
  for (let i = 0; i < 6; i++) {
    const k = (i * 4 + t * 7) % 24
    oval(x + 9 + k * 0.54, y - 36 - k, 1 + floor(k / 7), 1 + floor(k / 9), evening ? 42 : 53)
  }
  poly(7, x - 22, y - 20, x - 9, y - 37, x + 9, y - 37, x + 22, y - 20)
  poly(8, x - 22, y - 20, x - 9, y - 37, x + 10, y - 20)
  path(10, 1, x - 22, y - 20, x - 9, y - 37, x + 8, y - 20)
  for (let j = 0; j < 2; j++) {
    r(x - 13 + j * 18, y - 17, 8, 9, 6)
    r(x - 12 + j * 18, y - 16, 6, 7, evening ? 19 : 50)
    r(x - 10 + j * 18, y - 16, 1, 7, 6)
    r(x - 12 + j * 18, y - 14, 6, 1, 6)
  }
  r(x - 4, y - 12, 7, 12, 6)
  r(x - 2, y - 7, 1, 1, 11)
}
function tree(x, y, s, night) {
  r(x - 2, y - s, 5, s, 5)
  line(x, y - 9, x + s * 0.42, y - s, 6, 2)
  for (let k = 0; k < 8; k++) {
    let cx = x + round(s * 0.5 * sin(k * 2.41)),
      cy = y - s + round(s * 0.51 * cos(k * 2.41)),
      rad = round(0.45 * s)
    oval(cx, cy, rad, rad, night ? 21 : 60)
    oval(cx - 1, cy - 2, rad - 2, rad - 2, night ? 27 : 59)
    oval(cx - 3, cy - 4, round(rad * 0.51), round(rad * 0.51), night ? 45 : 58)
  }
}
function landscape(t, evening = false, flowers = true) {
  sky(t, evening)
  for (let i = 0; i < 3; i++) {
    const seed = round(t * (0.4 + i * 0.28))
    for (let j = 0; j < 480; j++) {
      let u = j + seed,
        h = round(
          138 + 11 * i + 10 * sin(u * 0.025 + i * 5) + 4 * sin(u * 0.064 + i * 4) + 1.5 * cos(0.28 * u),
        )
      r(j, h, 1, 73, evening ? [41, 28, 27][i] : [71, 72, 73][i])
    }
  }
  r(0, 161, 480, 47, evening ? 28 : 69)
  set(553)
  for (let j = 0; j < 184; j++) {
    let x = round(rng() * 480),
      y = 161 + round(rng() * 32)
    r(x + 3 * sin(t + y * 2), y, round(4 + rng() * 10), 1, evening ? (j % 3 ? 29 : 42) : j % 4 ? 70 : 53)
  }
  for (let k = 0; k < 4; k++) {
    const x = round(36 + k * 138 - t * 2),
      y = round(167 + sin(k) * 3 + sin(t * 1.9) / 1.9)
    poly(12, x, y, x + 4, y - 10, x + 4, y)
    r(x - 1, y, 10, 2, 7)
  }
  for (let i = 0; i < 480; i++) {
    let j = round(180 + 10 * sin(i * 0.017 + 3) + 2 * cos(i * 0.061))
    r(i, j, 1, 270 - j, evening ? 21 : 58)
    r(i, j, 1, 3, evening ? 45 : 57)
    let v = round(212 + 5 * sin(i * 0.018))
    r(i, v, 1, 270 - v, evening ? 2 : 59)
  }
  for (let i = 0; i < 12; i++) tree(5 + i * 9, 184, 15 + (i % 3) * 4, evening)
  cottage(52, 181, t, evening)
  cottage(93, 185, t + 0.87, evening)
  tree(10, 195, 28, evening)
  tree(466, 191, 33, evening)
  tree(440, 186, 18, evening)
  set(774)
  for (let i = 0; i < 220; i++) {
    const x = round(rng() * 480),
      y = round(197 + rng() * 71)
    r(x, y, rng() * 4 + 1, 1, evening ? 3 : y < 210 ? 57 : 58)
  }
  if (flowers) garden(t, evening)
}
function garden(t, dark = false) {
  set(972)
  for (let i = 0; i < 125; i++) {
    let x = round(rng() * 480),
      y = round(228 + rng() * 48)
    if (x > 93 && x < 400 && y < 259) continue
    const l = 4 + round(rng() * 8),
      dx = round(2 * sin(t * 3 + i))
    line(x, y, x + dx, y - l, dark ? 5 : 61)
    r(x - 2, y - 4, 4, 1, dark ? 5 : 60)
    if (i % 3) continue
    const c = dark ? 42 : [12, 19, 66, 33][i % 4]
    r(x + dx - 2, y - l, 5, 2, c)
    r(x + dx - 1, y - l - 1, 3, 4, c)
    r(x + dx, y - l, 1, 1, 18)
  }
}
function heart(x, y, k = 1, c = 64) {
  origin(x - 5 * k, y - 4 * k, k)
  stamp(
    0,
    0,
    [
      '.ooo..ooo.',
      'ooo.oooooo',
      'oooooooooo',
      'oooooooooo',
      '.oooooooo.',
      '..oooooo..',
      '...oooo...',
      '....oo....',
    ],
    { o: c },
  )
  origin()
}
function kite(x, y, t, k = 1, red = false, trail = true, fly = false) {
  x = round(x)
  y = round(y)
  const bright = red ? 63 : 69,
    shade = red ? 65 : 48,
    tone = red ? 64 : 68
  if (trail) {
    let a = x,
      b = y + 26 * k
    for (let i = 1; i < 43; i++) {
      let xx = x + round((fly ? -1.15 * i : 0) * k + sin(i * 0.21 + t * 3) * i * k * 0.15)
      let yy = y + 26 * k + round((fly ? 0.71 : 1) * i * k)
      line(a, b, xx, yy, 47, k)
      a = xx
      b = yy
      if (i % 10 === 0) {
        poly(
          tone,
          xx - 4 * k,
          yy - 2 * k,
          xx + 4 * k,
          yy + 3 * k,
          xx + 4 * k,
          yy - 2 * k,
          xx - 4 * k,
          yy + 3 * k,
        )
        r(xx - k, yy - k, 2 * k, 2 * k, 19)
      }
    }
  }
  origin(x, y, k)
  poly(2, 0, -21, 21, -4, 0, 28, -21, -4)
  poly(bright, 0, -19, 19, -4, 0, 25, -19, -4)
  poly(tone, 0, -19, 19, -4, 0, 1)
  poly(shade, -19, -4, 0, 0, 0, 25)
  poly(tone, 19, -4, 0, 0, 0, 25)
  line(0, -19, 0, 25, red ? 16 : 49)
  line(-19, -4, 19, -4, red ? 66 : 70)
  if (red) {
    for (let i = 0; i < 6; i++) {
      r(-16 + i * 3, -4 + round(i * 4.5), 2, 1, 11)
      r(15 - i * 3, -4 + round(i * 4.5), 2, 1, 11)
    }
    r(8, -9, 5, 6, 11)
    r(8, -7, 5, 1, 8)
    r(10, -9, 1, 6, 8)
  } else {
    poly(13, -10, -6, -5, -7, 0, -15, 5, -7, 10, -6, 7, -1, 8, 5, 0, 2, -8, 5, -7, -1)
    poly(19, -6, -5, -2, -6, 0, -11, 2, -6, 6, -5, 4, -2, 4, 2, 0, 0, -4, 2, -4, -2)
  }
  origin()
  if (red) heart(x, y - 2 * k, k * 2, 12)
}
function party(x, y, t, s = 2) {
  const dy = round(sin(t * 3) * 0.64)
  origin(x, y + dy * s, s)
  poly(3, -3, -36, 5, -52, 13, -36)
  poly(18, -2, -36, 5, -50, 12, -36)
  r(0, -38, 11, 2, 16)
  r(3, -43, 6, 2, 15)
  oval(5, -51, 2, 2, 63)
  origin()
}
function daughter(x, y, t, act, hat = false, sz = 2) {
  cat(x, y, t, act, 1, sz)
  if (hat) party(x, y - (act === 'leap' ? round(7 * max(0, sin(t * 5))) * sz : 0), t, sz)
}
function balloon(x, y, t, col = 64, k = 1) {
  x = round(x + sin(t * 2) * 4)
  y = round(y + sin(t * 3) * 3)
  line(x, y + 8 * k, x + sin(t) * 6, y + 44 * k, 4)
  oval(x, y, k * 9, 12 * k, 4)
  oval(x, y - 1, k * 9 - 1, 12 * k - 1, col)
  oval(x - 4 * k, y - 5 * k, 2 * k, 3 * k, 13)
  r(x - k, y + 12 * k, k * 2, k, col)
}
function shadow(x, y, s = 2, dark = false) {
  oval(x, y, s * 18, s * 3, dark ? 1 : 60)
  oval(x, y, s * 13, s * 2, dark ? 0 : 61)
}
function promise(t) {
  landscape(t)
  shadow(279, 226, 3)
  shadow(395, 233)
  cat(279, 226, t, 'idle', 0, 3)
  daughter(395, 233, t + 0.5, 'idle')
  // A single thought bubble with the wished-for kite.
  for (let i = 0; i < 2; i++) {
    const a = round(383 - i * 11),
      b = round(138 - i * 11 + sin(2 * t) * 2)
    oval(a, b, 4 + i * 2, 4 + i * 2, 27)
    oval(a, b, 3 + i * 2, 3 + i * 2, 13)
  }
  const dy = round(2 * sin(t * 2))
  oval(369, 79 + dy, 54, 43, 27)
  oval(369, 79 + dy, 52, 41, 13)
  kite(369, 66 + dy, t, 1, false, false)
  line(369, 92 + dy, 358, 108 + dy, 29)
  star(391, 55 + dy, 19, 3)
  star(347, 81 + dy, 18, 2)
  if (t > 1.52) heart(342, 146 - round(6 * sin(t * 3)), 1, 64)
  return print()
}
function late(t) {
  landscape(t, true, false)
  r(0, 206, 480, 64, 45)
  r(0, 206, 480, 3, 42)
  r(0, 210, 480, 2, 4)
  for (let x = 0; x < 480; x += 53) r(x, 258, 26, 3, 30)
  const k = out(t / 1.15),
    x = -92 + 302 * k
  van(x, 231, t, 0, 2, t < 1.15)
  const a = out((t - 0.86) / 0.37)
  if (a > 0) {
    const y = round(206 - 17 * (1 - a) - 11 * sin(Math.PI * a))
    crate(292, y - 5, 46, 39, true)
    poly(68, 316, y + 1, 328, y + 12, 316, y + 29, 304, y + 12)
    star(316, y + 12, 12, 4)
  }
  shadow(390, 235, 3, true)
  cat(390, 235, t, 'sad', 0, 3)
  return print()
}
function ending(t) {
  landscape(t)
  shadow(154, 223, 3)
  cat(154, 223, t, 'idle', 0, 3)
  const k = smooth((t - 1) / 2)
  const x = round(240 + 24 * k),
    y = round(231 + sin(t * 4) * 1)
  const X = round(348 + 42 * k + 11 * cos(t * 1.67)),
    Y = round(96 - k * 35 + 6 * sin(2 * t))
  const jump = round(7 * max(0, sin(t * 5))) * 2,
    X0 = x + 24,
    Y0 = y - 23 - jump
  for (let i = 0; i < 70; i++) {
    const point = (a) => [X0 + (X - X0) * a, Y0 + (Y - Y0) * a + sin(Math.PI * a) * (12 + 3 * cos(t * 1.3))]
    line(...point(i / 70), ...point((i + 1) / 70), 4)
  }
  kite(X, Y, t, 2, true, true, true)
  shadow(x, y)
  daughter(x, y, t, 'leap', true)
  r(x + 16, y - 29 - jump, 11, 14, 47)
  r(x + 17, y - 27 - jump, 9, 8, 11)
  r(x + 17, y - 24 - jump, 9, 1, 8)
  if (t > 0.4) heart(215, 123 + round(4 * cos(t * 2)), 2)
  return print()
}
module.exports = {
  ...A,
  sky,
  kite,
  heart,
  cottage,
  landscape,
  garden,
  party,
  daughter,
  balloon,
  shadow,
  promise,
  late,
  ending,
  sat,
  out,
  smooth,
}
