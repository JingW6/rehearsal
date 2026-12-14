// These two choices place an order. Ask and hold are present in the job but do not place one.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const orders = [
  ['delivery/place_now', 'Order today'],
  ['delivery/place_next_week', 'Wait a week'],
]
const names = [...orders.map((a) => a[0]), 'delivery/ask_supplier', 'delivery/hold'].sort()
const question = 'delivery/received_by-v1'
const read = (dir, file) => JSON.parse(fs.readFileSync(path.join(dir, file), 'utf8'))
const hash = (file) => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex')
function project({ job, shown: s }, card) {
  const v = card.situation
  assert.ok(job && s.job === job && job === v.job, 'job does not match the situation')
  assert.equal(v.subject, 'po-201')
  assert.deepEqual(v.weights, { [question + '/yes']: 1 })
  assert.equal(v.state, 'shown')
  assert.equal(v.taken, null)
  assert.equal(v.verdict.shown, 'held_back')
  assert.ok(v.verdict.choice == null, 'the app made a pick')
  assert.equal(s.state, 'done')
  assert.equal(s.partial, false)
  assert.equal(s.anchor, null)
  assert.deepEqual(s.lead, { question, outcome: 'yes' })
  assert.equal(s.runs.failed, 0)
  assert.equal(s.runs.asked, s.runs.done)
  for (const a of [s.choices, card.choices]) assert.deepEqual(a.map((q) => q.choice).sort(), names)
  const n = s.runs.per_choice
  assert.ok(Number.isSafeInteger(n) && n > 0)
  const choices = orders.map(([choice, label]) => {
    const a = s.choices.find((q) => q.choice === choice)
    const b = card.choices.find((q) => q.choice === choice)
    assert.equal(a.asked, n)
    assert.equal(a.done, n)
    assert.equal(a.failed, 0)
    assert.equal(a.seeds_done.length, n)
    assert.equal(new Set(a.seeds_done).size, n)
    const [q, ...rest] = a.questions.filter((q) => q.template === question)
    assert.ok(q && !rest.length)
    for (const key of ['void', 'failed', 'not_yet']) assert.equal(q[key], 0)
    const { yes, no } = q.raw
    assert.ok(yes >= 0 && no >= 0 && yes <= 1 && no <= 1)
    assert.deepEqual(q.raw, q.shares)
    assert.deepEqual(q.raw, b.questions[question])
    for (const x of [a, b]) {
      assert.equal(x.lead.raw, yes)
      assert.equal(x.lead.share, yes)
    }
    const late = Math.round(no * n)
    assert.ok(
      Math.abs(no * n - late) < 1e-8 && Math.abs(yes * n - (n - late)) < 1e-8,
      'inexact arrival counts',
    )
    return { choice, label, n, late }
  })
  return { job, subject: v.subject, question, verdict: v.verdict.shown, choices }
}
function compare(data, output, card) {
  assert.deepEqual(data, project(output, card))
  return data
}
const heading = (d) => 'Rehearsal tried each choice ' + d.choices[0].n + ' times.'

function verified() {
  const evidence = path.join(__dirname, 'evidence')
  const output = read(evidence, 'app-output.json')
  const card = read(evidence, 'card.json')
  const screen = read(evidence, 'compare.json')
  const data = compare(read(__dirname, 'data.json'), output, card)
  const log = read(evidence, 'capture.json')
  assert.equal(log.job, data.job)
  // The three exports must describe the same completed job and its actual recommendation.
  assert.equal(screen.id, card.situation.id)
  assert.equal(screen.job, data.job)
  assert.equal(screen.subject, data.subject)
  assert.equal(screen.verdict.shown, data.verdict)
  assert.ok(screen.verdict.choice == null && screen.open)
  assert.equal(screen.progress.partial, false)
  assert.equal(screen.progress.state, 'done')
  assert.deepEqual(screen.shown.choices, output.shown.choices)
  assert.match(screen.questionText[question], /within 14 days/i)
  assert.ok(screen.basis.classes.includes('assumed'))

  // Count the original individual answers independently of the displayed percentages.
  const answers = read(evidence, 'base-answers.json')
  const bySeed = new Map(answers.map((a) => [a.seed, a.received]))
  assert.equal(bySeed.size, answers.length)
  for (const row of data.choices) {
    const seeds = output.shown.choices.find((c) => c.choice === row.choice).seeds_done
    const runs = seeds.map((seed) => bySeed.get(seed))
    assert.ok(
      runs.every((answer) => answer === 'yes' || answer === 'no'),
      'missing or invalid answer',
    )
    assert.equal(runs.filter((answer) => answer === 'no').length, row.late)
  }

  const files = ['compare.json', 'app-output.json', 'card.json', 'quoted.csv', 'base-answers.json']
  for (const f of files)
    assert.equal(hash(path.join(evidence, f)), log.sha256[f], f + ' differs from the capture')
  assert.match(fs.readFileSync(path.join(evidence, 'quoted.csv'), 'utf8'), /^po-201,kestrel,[^,\n]+,5\s*$/m)
  // Check the exact model files used by the two depicted choices, independently of other options.
  for (const f of [
    'behaviours/lead_time',
    'questions/received_by',
    'choices/place_now',
    'choices/place_next_week',
  ]) {
    const relative = 'packs/delivery/' + f + '.yaml'
    assert.equal(
      hash(path.join(__dirname, '../../..', relative)),
      log.sha256[relative],
      relative + ' differs from the captured model',
    )
  }
  return { data, log }
}
module.exports = { project, compare, verified, heading }
