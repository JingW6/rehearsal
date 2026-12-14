const A = require('./summer.cjs')
const {
  r,
  oval,
  line,
  path,
  poly,
  cat,
  stamp,
  star,
  kite,
  daughter,
  balloon,
  landscape,
  shadow,
  print,
  origin,
  heart,
  set,
  rng,
  smooth,
  out,
} = A
const { sin, cos, round, min, max, floor } = Math
function room(t, dark) {
  landscape(t, dark)
  r(0, 0, 220, 243, 4)
  r(447, 0, 33, 243, 5)
  set(77)
  for (let i = 0; i < 2; i++) {
    const x0 = i * 90 + 29
    for (let j = 0; j < 4; j++) {
      let x = x0,
        y = 52 + j * 51
      while (x < x0 + 79) {
        const v = round(rng() * 7) + 3,
          h = round(rng() * 17) + 16,
          c = [38, 7, 45, 22, 6][floor(rng() * 5)]
        r(x, y - h, v, h, c)
        r(x + 1, y - h + 4, v - 2, 1, 10)
        r(x + 1, y - h + 7, v - 2, 1, 10)
        r(x + 1, y - 6, v - 2, 1, 9)
        x += v + 2
      }
      r(x0 - 5, y, 94, 6, 3)
      r(x0 - 5, y, 94, 1, 7)
    }
  }
  for (let x of [214, 324, 445]) {
    r(x, 0, 9, 223, 4)
    r(x, 0, 2, 223, 9)
    r(x + 7, 0, 2, 223, 7)
  }
  r(207, 0, 249, 25, 3)
  r(211, 22, 245, 3, 6)
  r(214, 25, 242, 1, 9)
  r(212, 87, 239, 6, 4)
  r(212, 86, 239, 2, 10)
  r(210, 186, 257, 8, 4)
  r(209, 186, 259, 3, 9)
  r(210, 189, 260, 1, 10)
  r(212, 193, 247, 29, 5)
  for (let i = 0; i < 12; i++) r(214 + i * 21, 194, 2, 17, 4)
  if (dark) {
    for (let x = 222; x < 447; x += 1) {
      const v = (x - 222) / 225
      r(x, 27 + 4 * 27 * v * (1 - v), 1, 2, 2)
    }
    for (let i = 0; i < 11; i++) {
      const x = 230 + i * 21,
        v = (x - 222) / 225,
        y = round(28 + 4 * 27 * v * (1 - v))
      r(x, y, 1, 6, 2)
      oval(x, y + 7, 2, 3, i % 2 ? 19 : 18)
      r(x, y + 5, 1, 3, 12)
    }
  }
  r(0, 206, 480, 64, 7)
  r(0, 206, 480, 36, 9)
  r(0, 206, 480, 2, 11)
  r(0, 215, 480, 1, 8)
  r(0, 226, 480, 1, 8)
  r(0, 241, 480, 2, 11)
  for (let i = 0; i < 54; i++) r(rng() * 480, 208 + rng() * 48, 3 + rng() * 27, 1, [8, 7, 10][i % 3])
  r(0, 257, 480, 13, 4)
  r(0, 258, 480, 2, 5)
}
function desk(t, making = false) {
  room(t, making)
  cat(362, 212, t, making ? 'make' : 'write', 0, 3)
  if (!making) {
    oval(313, 225, 71, 5, 6)
    poly(3, 246, 167, 333, 167, 349, 220, 262, 220)
    poly(45, 248, 168, 331, 168, 346, 218, 263, 218)
    line(249, 168, 331, 168, 31)
    r(263, 220, 132, 4, 3)
    r(265, 220, 129, 1, 31)
    // the fork mark
    path(35, 2, 293, 192, 302, 184, 306, 184, 306, 187)
    path(25, 2, 293, 192, 302, 200, 306, 200, 306, 197)
    oval(429, 231, 20, 3, 7)
    oval(411, 216, 7, 7, 12)
    oval(411, 216, 4, 4, 9)
    r(415, 205, 24, 24, 23)
    r(416, 205, 5, 23, 25)
    r(433, 206, 6, 23, 22)
    oval(427, 205, 12, 3, 12)
    oval(427, 205, 10, 2, 5)
    for (let i = 0; i < 14; i++) r(425 + 2 * sin(i * 0.5 + t * 4), 199 - i, 1, 1, 11)
  } else {
    // Workbench with thread spool, paper scraps, scissors and a glue brush.
    r(218, 222, 75, 5, 7)
    r(222, 217, 71, 6, 11)
    r(225, 214, 64, 4, 12)
    r(215, 207, 67, 9, 64)
    r(215, 209, 67, 2, 63)
    r(215, 213, 67, 2, 65)
    r(250, 229, 35, 2, 11)
    r(245, 234, 29, 2, 12)
    oval(441, 230, 18, 4, 7)
    r(431, 198, 16, 31, 11)
    r(427, 201, 24, 25, 16)
    for (let y = 206; y < 227; y += 4) r(428, y, 22, 2, 63)
    r(424, 199, 30, 5, 11)
    r(424, 225, 30, 6, 11)
    r(424, 228, 30, 3, 8)
    line(450, 218, 461, 189, 2)
    r(459, 188, 3, 4, 31)
    path(3, 2, 290, 240, 303, 229, 312, 221)
    path(4, 2, 285, 227, 304, 230, 316, 235)
    for (let y of [226, 239]) {
      oval(286, y, 6, 4, 21)
      oval(286, y, 3, 2, 25)
    }
    const v = smooth((t - 0.9) / 1.16),
      h = round(230 - 37 * v)
    oval(365, 235, 38, 3, 7)
    // A small kite rises out of the workbench, held between two paws.
    kite(365, h, t, 2, true, false)
    for (let s of [-1, 1]) {
      const xx = round(365 + s * (43 - 11 * v)),
        yy = round(h - 3 + 2 * sin(13 * t + s))
      oval(xx, yy, 9, 8, 1)
      oval(xx, yy, 8, 7, 10)
      oval(xx, yy - 1, 6, 5, 12)
      r(xx, yy + 2, 1, 3, 11)
    }
    if (t > 1.6)
      for (let i = 0; i < 6; i++) {
        let x = round(366 + 55 * cos(i * 1.83)),
          y = round(186 + 30 * sin(i * 1.83))
        if (sin(t * 6 + i) > 0.4) star(x, y, 20, (i % 2) + 1)
      }
  }
  return print()
}
function candles(x, y, t) {
  oval(x, y, 24, 5, 47)
  oval(x, y - 2, 22, 4, 12)
  r(x - 18, y - 16, 36, 14, 43)
  r(x - 18, y - 11, 36, 3, 12)
  oval(x, y - 16, 18, 4, 13)
  for (let j = -1; j < 2; j++) {
    const a = x + j * 9
    r(a - 1, y - 26, 3, 10, j ? 64 : 69)
    oval(a, y - 29 + round(sin(t * 8 + j) * 0.5), 2, 3, 18)
    r(a - 1, y - 30, 2, 3, 20)
  }
}
function birthday(t) {
  landscape(t + 0.7)
  for (let x = 0; x < 480; x++) {
    const u = x / 480
    const y = (x < 240 ? 1 : -1) * sin(u * 2 * Math.PI) * 28
    r(x, y + 3, 1, 1, 3)
    if (x % 21 === 9) poly([64, 18, 23, 12][floor(x / 21) % 4], x - 6, y + 4, x + 7, y + 4, x + 1, y + 15)
  }
  balloon(23, 106, t, 66, 2)
  balloon(65, 121, t + 0.9, 19, 1)
  balloon(456, 119, t + 0.5, 69, 2)
  balloon(426, 133, t + 1, 63, 1)
  shadow(239, 224, 2)
  daughter(239, 224, t, 'idle', true)
  // Store and handmade kites have the same silhouette but different materials.
  oval(128, 242, 42, 5, 60)
  oval(352, 242, 42, 5, 60)
  kite(128, 185, t, 2, false, false)
  kite(352, 185, t, 2, true, false)
  if (t > 1.3) {
    const f = smooth((t - 1.3) / 0.62)
    for (let i = 0; i < 8; i++) {
      const u = i * 0.785,
        j = 1 + round(sin(i * 2 + t * 5))
      if (j > 0) star(round(352 + (52 + 3 * f) * cos(u)), round(185 + (55 + 2 * f) * sin(u)), 12, j)
    }
  }
  candles(240, 253, t)
  return print()
}
module.exports = { ...A, room, desk, birthday, candles }
