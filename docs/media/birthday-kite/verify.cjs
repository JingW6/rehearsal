const fs = require('node:fs')
const assert = require('node:assert/strict')
const cmd = require('node:child_process').execFileSync
const { verified } = require('./comparison.cjs')
const audio = 'SHA256=67f23360a59ae4b7ff73088f889a4c7a7c0fbc63d262acf2c019d68b5ea67cb2'
const run = (command, args, input) => cmd(command, args, { input, maxBuffer: 16 * 1024 * 1024 })
const ff = (...args) => run('ffmpeg', ['-v', 'error', '-xerror', ...args])
const digest = (file, track) =>
  ff('-i', file, '-map', '0:' + track + ':0', '-c', 'copy', '-f', 'hash', '-hash', 'sha256', '-')
    .toString()
    .trim()
function resultsFrame(file) {
  // Render a fresh lossless reference from the checked data. Compare the decoded result
  // region by region so a stale denominator or a single stale digit cannot hide in the background.
  const rgba = run(process.execPath, ['film.cjs', 'reference'])
  const ref = run(
    'ffmpeg',
    [
      '-v',
      'error',
      '-f',
      'rawvideo',
      '-s',
      '1920x1080',
      '-pix_fmt',
      'rgba',
      '-i',
      'pipe:0',
      '-vf',
      'scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,extractplanes=y',
      '-f',
      'rawvideo',
      '-',
    ],
    rgba,
  )
  const actual = ff(
    '-ss',
    '19',
    '-i',
    file,
    '-frames:v',
    '1',
    '-vf',
    'extractplanes=y',
    '-f',
    'rawvideo',
    '-',
  )
  assert.equal(actual.length, 1920 * 1080)
  assert.equal(ref.length, actual.length)
  for (let y = 0; y < 1080; y += 24)
    for (let x = 0; x < 1920; x += 24) {
      let total = 0
      for (let j = 0; j < 24; j++)
        for (let i = 0; i < 24; i++) {
          const p = 1920 * (y + j) + x + i
          total += Math.abs(ref[p] - actual[p])
        }
      assert.ok(
        total / (24 * 24) < 5,
        'result frame differs from data at ' + x + ', ' + y + ' (' + (total / 576).toFixed(1) + ')',
      )
    }
}
function main() {
  process.chdir(__dirname)
  const { data, log } = verified()
  console.log('PASS  ' + data.job + ' · four choices · recommendation held back')
  console.log('PASS  data.json matches the app output, decision, Compare screen and individual runs')
  for (const q of data.choices) console.log('      ' + q.label + ' · ' + q.late + '/' + q.n + ' late')
  const file = process.argv[2] || 'film.mp4'
  const { streams, format } = JSON.parse(
    run('ffprobe', ['-v', 'error', '-of', 'json', '-show_streams', '-show_format', file]),
  )
  const [v, a] = streams
  assert.equal(streams.length, 2)
  assert.equal(v.codec_name, 'h264')
  assert.equal(v.pix_fmt, 'yuv420p')
  assert.equal(v.width, 1920)
  assert.equal(v.height, 1080)
  assert.equal(v.avg_frame_rate, '30/1')
  assert.equal(+v.nb_frames, 1260)
  assert.equal(+format.duration, 42)
  assert.equal(+v.duration, 42)
  assert.equal(a.codec_name, 'aac')
  assert.match(format.tags.comment, /Alexander Holm, CC BY 3.0/)
  assert.equal(digest(file, 'a'), audio)
  ff('-i', file, '-f', 'null', '-')
  resultsFrame(file)
  console.log('PASS  Results frame · 42.00 s · 1,260 frames · 1080p30 · original AAC')
  if (!log.commit) console.log('REVIEW ONLY  Saved development run. No capture commit recorded.')
}
try {
  main()
} catch (e) {
  console.error('FAIL  ' + e.message)
  process.exitCode = 1
}
