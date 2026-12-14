const test = require('node:test')
const check = require('node:assert/strict')
const fs = require('node:fs')
const { project, compare, heading } = require('./comparison.cjs')
const output = require('./evidence/app-output.json')
const card = require('./evidence/card.json')
const base = require('./evidence/base-answers.json')
const data = () => project(output, card)
test('counts from the saved job match individual primary runs in the original store', () => {
  const result = data()
  for (const row of result.choices) {
    const src = output.shown.choices.find((c) => c.choice === row.choice)
    const answers = base.filter((a) => src.seeds_done.includes(a.seed))
    check.equal(answers.length, row.n)
    check.equal(answers.filter((a) => a.received === 'no').length, row.late)
  }
  check.ok(heading(result).includes(String(output.shown.runs.per_choice)))
})
test('edited count, denominator, order, label or verdict fails against the unchanged job', () => {
  for (const change of [
    (d) => d.choices[0].late++,
    (d) => d.choices[1].n++,
    (d) => d.choices.reverse(),
    (d) => (d.choices[1].label = 'Buy later'),
    (d) => (d.verdict = 'recommended'),
  ]) {
    const d = data()
    change(d)
    check.throws(() => compare(d, output, card))
  }
})
test('changed or incomplete app output, different job or a pick fails', () => {
  for (const change of [
    (a) => (a.shown.choices[0].questions[0].raw.yes = 0),
    (a) => (a.shown.partial = true),
    (a) => a.shown.choices.pop(),
    (a) => (a.shown.choices[0].failed = 1),
    (a) => a.shown.runs.per_choice++,
    (_, c) => (c.situation.job += 'x'),
    (_, c) => (c.situation.verdict.shown = 'recommended'),
    (_, c) => (c.situation.verdict.choice = 'delivery/place_now'),
    (_, c) => (c.choices[0].lead.raw = 0),
  ]) {
    const a = structuredClone(output),
      c = structuredClone(card)
    change(a, c)
    check.throws(() => compare(data(), a, c))
  }
})
test('the edit keeps the reveal, the app label, the caveat and no price language', () => {
  const src = fs.readFileSync(__dirname + '/film.cjs', 'utf8')
  for (const line of [
    'That was a simulation.',
    'Compare choices',
    'Arrival times are assumed. Rehearsal made no pick.',
  ])
    check.ok(src.includes(line), line)
  check.doesNotMatch(src, /Try both|Trying both|sale|price|saving|discount|probability|80 times|SerifFilm/i)
})
