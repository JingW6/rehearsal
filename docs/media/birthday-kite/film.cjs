// The Birthday Kite. An illustrated example based on the recorded delivery comparison.
const { createCanvas } = require('@napi-rs/canvas'),
  { spawn } = require('node:child_process'),
  { once } = require('node:events')
const art = require('./home.cjs')
const { verified, heading } = require('./comparison.cjs')
const { data: d } = verified()
const { print, promise, late, desk, birthday, ending, out, smooth, sat } = art
const { sin, cos, abs, min, max, floor, round } = Math
const film = ['render', 'reference'].includes(process.argv[2])
const W = 1920,
  H = (W * 9) / 16,
  canvas = createCanvas(W, H),
  g = canvas.getContext('2d')
g.scale(W / 1440, W / 1440)
g.imageSmoothingEnabled = false
// Rehearsal, web/src/styles/tokens.css, light and dark.
const paper = '#f4f2f5',
  surface = '#ffffff',
  ink = '#1b1620',
  ink2 = '#5a5261',
  rule = '#dcd6df',
  accent = '#8a2f6b',
  wash = '#f6e9f1'
const night = '#141116',
  C = '#efeaf1',
  pink = '#e08bc0',
  ice = '#aba3b1'

function box(x, y, w, h, c, b = 0, stroke = '', sw = 2) {
  g.beginPath()
  if (b) g.roundRect(x, y, w, h, b)
  else g.rect(x, y, w, h)
  g.fillStyle = c
  g.fill()
  if (stroke) {
    g.lineWidth = sw
    g.strokeStyle = stroke
    g.stroke()
  }
}
function txt(s, x, y, z = 56, color = C, a = 'left', weight = 610, font = 'Archivo', spacing = -0.033) {
  g.font = weight + ' ' + z + 'px ' + font
  g.textAlign = a
  g.letterSpacing = z * spacing + 'px'
  g.fillStyle = color
  const width = g.measureText(s).width
  if (width > 1352) throw Error('Overset caption ' + s)
  g.fillText(s, x, y)
  return width
}
function tag(s, x, y, z = 26, c = ice, a = 'left') {
  return txt(s, x, y, z, c, a, 500, 'Mono', 0.045)
}
function emphasis(s, x, y, z = 68, c = pink, a = 'left') {
  return txt(s, x, y, z, c, a, 600, 'Plex', -0.036)
}
function at(v, fn, dx = 0, dy = 0) {
  if (v <= 0) return
  g.save()
  g.globalAlpha *= sat(v)
  g.translate(dx, dy)
  fn()
  g.restore()
}
function pop(t, start, fn, delay = 0.43, dist = 18) {
  const n = out((t - start) / delay)
  at(n, fn, 0, (1 - n) * dist)
}
function retime(t, b, l) {
  return smooth((t - b) / l)
}
function scrim(x, y, X, Y, stops) {
  const grad = g.createLinearGradient(x, y, X, Y)
  for (let [a, c] of stops) grad.addColorStop(a, c)
  box(0, 0, 1440, 810, grad)
}
function bitmap(img = print()) {
  g.imageSmoothingEnabled = false
  g.drawImage(img, 0, 0, 1440, 810)
}
function left() {
  scrim(0, 0, 1040, 0, [
    [0, '#141116fc'],
    [0.31, '#141116f6'],
    [0.58, '#141116e0'],
    [0.81, '#14111661'],
    [1, '#14111600'],
  ])
}
function stamp(x, y, z = 1, light = false) {
  const rows = [
    '.....aaa',
    '....aaaa',
    '...aa..a',
    '..aa....',
    'aaa.....',
    '..bb....',
    '...bb..b',
    '....bbbb',
    '.....bbb',
  ]
  rows.forEach((s, j) =>
    [...s].forEach((c, i) => {
      if (c !== '.')
        box(x + i * z, y + j * z, z, z, light ? (c === 'a' ? accent : '#b85b94') : c === 'a' ? pink : paper)
    }),
  )
}
function brand(x = 83, y = 86, light = false) {
  stamp(x, y - 34, 4, light)
  txt('Rehearsal', x + 48, y, 39, light ? ink : C, 'left', 650)
}
function pointer(x, y) {
  let row = [
    'x',
    'xx',
    'xwx',
    'xwwx',
    'xwwwx',
    'xwwwwx',
    'xwwwwwx',
    'xwwwwwwx',
    'xwwwwwwwx',
    'xwwwwwwwwx',
    'xwwwwwxxxxx',
    'xwwxwwx',
    'xwx.xwwx',
    'xx..xwwx',
    '.....xx',
  ]
  row.forEach((s, j) =>
    [...s].forEach((c, i) => {
      if (c !== '.') box(x + i * 4, y + j * 4, 4, 4, c === 'x' ? ink : C)
    }),
  )
}
function brief(t) {
  bitmap(promise(t))
  scrim(0, 0, 822, 0, [
    [0, '#141116f7'],
    [0.52, '#141116dc'],
    [0.81, '#141116a6'],
    [1, '#14111600'],
  ])
  const move = smooth((t - 3.8) / 0.2)
  at(
    1 - move,
    () => {
      txt('I promised my', 68, 315, 78)
      txt('daughter a kite', 68, 404, 78)
      pop(t, 0.92, () => emphasis('for her birthday.', 66, 501, 72), 0.52, 15)
    },
    0,
    move * -8,
  )
}
function after(t) {
  bitmap(late(t))
  scrim(0, 0, 0, 510, [
    [0, '#141116ca'],
    [0.59, '#14111695'],
    [1, '#14111600'],
  ])
  pop(t, 0.01, () => txt('It arrived', 720, 154, 79, C, 'center'), 0.39)
  pop(t, 0.8, () => emphasis('after her birthday.', 720, 264, 89, wash, 'center'), 0.44)
}
function backwards(t) {
  const v = smooth((t - 0.02) / 1.09)
  bitmap(late(1.22 * (1 - v)))
  box(0, 0, 1440, 810, '#141116db')
  brand(82, 102)
  const st = out(t / 0.35)
  for (let j = 0; j < 2; j++) {
    const x = round(730 + j * 85 - 52 * v)
    at(st, () => {
      g.fillStyle = j === 1 ? pink : C
      g.beginPath()
      g.moveTo(x - 79, 198)
      g.lineTo(x, 142)
      g.lineTo(x, 254)
      g.fill()
    })
  }
  pop(t, 0.36, () => txt('That was a simulation.', 720, 405, 88, C, 'center'), 0.4)
  pop(t, 1.29, () => emphasis('I still had two weeks.', 720, 521, 83, pink, 'center'), 0.59)
}
function prompt(t) {
  bitmap(desk(t + 0.26))
  left()
  brand(79, 111)
  pop(t, -0.1, () => txt('Should I order now', 78, 302, 68))
  pop(t, 0.86, () => emphasis('or wait a week?', 75, 396, 74), 0.46)
  const press = retime(t, 3.72, 0.1) - retime(t, 3.93, 0.17)
  pop(t, 1.8, () => {
    box(77, 505 + press * 4, 431, 98, press > 0.5 ? wash : accent, 12, pink, 2)
    txt('Compare choices', 292, 569 + press * 4, 43, press > 0.5 ? ink : surface, 'center', 635)
  })
  const c = out((t - 2.91) / 0.89)
  at(c, () => pointer(round(586 - 151 * c), round(711 - 139 * c + press * 4)))
}
// One parcel per late run. The same scale and reveal apply to both choices.
function parcels(x, y, n, largest, t) {
  const cols = largest <= 30 ? 15 : largest <= 60 ? 20 : largest <= 100 ? 25 : Math.ceil(largest / 6)
  const size = Math.min(28, Math.floor(434 / cols), Math.floor(108 / Math.max(1, Math.ceil(largest / cols))))
  const rows = Math.ceil(n / cols)
  for (let j = 0; j < n; j++) {
    const k = out((t - 0.64 - (0.75 * j) / Math.max(1, n - 1)) / 0.19)
    const a = x + (j % cols) * size,
      b = y + (Math.floor(j / cols) - rows / 2) * size
    at(
      k,
      () => {
        box(a, b, size * 0.8, size * 0.8, accent, 1)
        box(a + size * 0.3, b, size * 0.2, size * 0.33, wash)
        if (size >= 16) box(a + size * 0.1, b + size * 0.56, size * 0.25, size * 0.1, wash)
      },
      0,
      -(1 - k) * 7,
    )
  }
}
function results(t) {
  box(0, 0, 1440, 810, paper)
  brand(84, 86, true)
  tag('DELIVERY SIMULATION', 1350, 84, 24, ink2, 'right')
  box(84, 118, 1272, 2, rule)
  txt(heading(d), 720, 207, 62, ink, 'center')
  txt('Arrival times are assumed. Rehearsal made no pick.', 720, 267, 36, ink2, 'center', 500, 'Plex', -0.012)
  const largest = Math.max(...d.choices.map((q) => q.late))
  const p = out((t - 0.33) / 0.36)
  d.choices.forEach(({ label, late }, i) => {
    const y = 391 + i * 164
    at(
      p,
      () => {
        box(84, y - 72, 1272, 144, surface, 14, rule)
        txt(label, 128, y + 18, 50, ink)
        parcels(483, y, late, largest, t)
        pop(
          t,
          0.72,
          () =>
            txt(late === 1 ? 'Late once' : 'Late ' + late + ' times', 1309, y + 18, 49, accent, 'right', 650),
          0.38,
          8,
        )
      },
      0,
      (1 - p) * 10,
    )
  })
  pop(t, 3.88, () => emphasis('I ordered that day.', 720, 739, 60, ink, 'center'), 0.46)
}
function risk(t) {
  box(0, 0, 1440, 810, night)
  const q = out(t / 0.42)
  at(
    q,
    () => {
      box(658, 174, 124, 120, pink, 6)
      box(658, 194, 124, 8, accent)
      box(705, 174, 30, 44, wash)
      box(674, 257, 35, 13, accent)
      // A clock on the parcel, independent of the number of runs.
      const x = 781,
        y = 277
      g.beginPath()
      g.arc(x, y, 40, 0, 2 * Math.PI)
      g.fillStyle = paper
      g.fill()
      g.strokeStyle = night
      g.lineWidth = 7
      g.stroke()
      const angle = -1.57 + 1.57 * out(t / 1.3)
      g.beginPath()
      g.moveTo(x, y - 24)
      g.lineTo(x, y)
      g.lineTo(x + 18 * cos(angle), y + 18 * sin(angle))
      g.stroke()
    },
    0,
    round(25 * (q - 1)),
  )
  pop(t, 0.17, () => txt('But it could still arrive', 720, 432, 78, C, 'center'), 0.42, 12)
  pop(t, 0.88, () => emphasis('too late.', 720, 556, 94, pink, 'center'), 0.53, 12)
}
function make(t) {
  bitmap(desk(t, true))
  left()
  pop(t, 0.05, () => txt('So I made', 76, 371, 87))
  pop(t, 0.85, () => emphasis('a spare.', 71, 486, 114), 0.52)
}
function choose(t) {
  bitmap(birthday(t))
  scrim(0, 0, 0, 390, [
    [0, '#141116ef'],
    [0.61, '#141116ab'],
    [1, '#14111600'],
  ])
  pop(t, -0.12, () => txt('On her birthday,', 720, 132, 70, C, 'center'), 0.5)
  pop(t, 1, () => emphasis('she had two kites.', 720, 235, 82, '#f6e9f1', 'center'), 0.44, 14)
}
function flight(t) {
  bitmap(ending(t))
  const h = 1 - smooth((t - 3.18) / 0.67)
  at(h, () => {
    scrim(180, 145, 550, 530, [
      [0, '#141116ce'],
      [0.45, '#141116b4'],
      [0.78, '#14111624'],
      [1, '#14111600'],
    ])
    pop(t, 0.45, () => txt('She picked', 73, 162, 79, C), 0.61, 20)
    pop(t, 1.3, () => emphasis('mine.', 68, 285, 126, pink), 0.62, 20)
  })
}
function close(t) {
  bitmap(ending(t + 4.8))
  const p = retime(t, 0, 0.44)
  at(p, () => box(0, 0, 1440, 810, '#141116db'))
  pop(
    t,
    0.21,
    () => {
      stamp(349, 234, 12)
      txt('Rehearsal', 484, 333, 124, C, 'left', 675)
    },
    0.59,
  )
  pop(t, 0.85, () => emphasis('See what could happen before you decide.', 720, 474, 58, pink, 'center'), 0.63)
}
const steps = [
  [0, brief],
  [4, after],
  [7.2, backwards],
  [10.85, prompt],
  [15.5, results],
  [21.8, risk],
  [24.9, make],
  [28.45, choose],
  [32.4, flight],
  [37.2, close],
]
function frame(t) {
  const i = steps.findLastIndex(([t0]) => t >= t0)
  const [start, paint] = steps[i]
  box(0, 0, 1440, 810, ink)
  paint(t - start)
  if (t > 7.02 && t < 7.38) at(0.33 * (1 - abs(7.2 - t) / 0.18), () => box(0, 0, 1440, 810, C))
  if (t > 10.62 && t < 11.08) at(0.28 * (1 - abs(10.85 - t) / 0.23), () => box(0, 0, 1440, 810, C))
  if (t > 28.17 && t < 28.73) at(0.68 * (1 - abs(28.45 - t) / 0.28), () => box(0, 0, 1440, 810, pink))
  if (t > 21.63 && t < 21.8) at(smooth((t - 21.63) / 0.17), () => box(0, 0, 1440, 810, night))
  return canvas
}
async function main() {
  await require('./fonts.cjs')()
  if (process.argv[2] === 'reference') {
    process.stdout.write(frame(19).data())
    return
  }
  if (!film) throw Error('Use npm run render to rebuild the film.')
  const out = spawn(
    'ffmpeg',
    [
      '-y',
      '-loglevel',
      'error',
      '-f',
      'rawvideo',
      '-s',
      '1920x1080',
      '-pix_fmt',
      'rgba',
      '-r',
      '30',
      '-i',
      'pipe:0',
      '-an',
      '-vf',
      'scale=out_color_matrix=bt709:out_range=tv,format=yuv420p',
      '-colorspace',
      'bt709',
      '-color_trc',
      'bt709',
      '-color_primaries',
      'bt709',
      '-c:v',
      'libx264',
      '-threads',
      '5',
      '-preset',
      'fast',
      '-crf',
      '18',
      '-metadata',
      'title=Rehearsal | The Birthday Kite',
      '-movflags',
      '+faststart',
      'build/silent.mp4',
    ],
    { stdio: ['pipe', 'inherit', 'inherit'] },
  )
  const done = once(out, 'exit')
  for (let n = 0; n < 1260; n++) {
    if (!out.stdin.write(frame(n / 30).data())) await once(out.stdin, 'drain')
    if (n % 180 === 0) console.log(n / 30)
  }
  out.stdin.end()
  if ((await done)[0] !== 0) throw Error('ffmpeg')
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
