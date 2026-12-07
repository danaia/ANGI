import assert from 'node:assert/strict'
import test from 'node:test'
import register from '../apps/agent/profiles/pi-lookup-guard.mjs'

process.env.AGX_SWARM_ROLE = 'builder'
process.env.AGX_SWARM_RUN = '/test-run'

test('equivalent lookups steer after the third result and pause after the seventh', async () => {
  const hooks = new Map()
  const entries = []
  let paused = 0
  let reports = 0
  const pi = {
    on: (name, handler) => hooks.set(name, handler),
    appendEntry: (customType, data) => entries.push({ type: 'custom', customType, data }),
  }
  const ctx = { abort: () => paused++, ui: { notify() {} }, sessionManager: { getBranch: () => entries } }
  const bash = (command, text) => hooks.get('tool_result')({ toolName: 'bash', input: { command }, content: [{ type: 'text', text }] })
  const lookup = index => bash(`grep -n 'App\\|Session' src/main.rs | head -n ${index + 2}`, '57:use app::{App, session_action};')
  register(pi, async () => { reports++; return 'queued' })

  for (let index = 0; index < 3; index++) lookup(index)
  assert.equal(entries.length, 1)
  assert.match(hooks.get('context')({ messages: [] }).messages[0].content, /one targeted lookup/)
  // A compacted request may contain none of the original tool messages.
  hooks.get('session_start')({}, ctx)
  assert.match(hooks.get('context')({ messages: [] }).messages[0].content, /repeated source lookups/i)
  for (let index = 0; index < 7; index++) lookup(index)
  await hooks.get('turn_end')({}, ctx)
  await hooks.get('turn_end')({}, ctx)
  assert.equal(reports, 1)
  assert.equal(paused, 1)

  hooks.get('before_agent_start')()
  for (let index = 0; index < 7; index++) {
    lookup(index)
    bash('cargo check -p angi', 'Finished dev profile')
  }
  await hooks.get('turn_end')({}, ctx)
  assert.equal(paused, 1)
  hooks.get('tool_result')({ toolName: 'edit', content: [], input: {} })
  assert.equal(hooks.get('context')({ messages: [] }), undefined)
})

test('distinct tester lookups yield once when the inspection budget is exhausted', async () => {
  process.env.AGX_SWARM_ROLE = 'tester'
  const hooks = new Map()
  let paused = false
  register({ on: (name, handler) => hooks.set(name, handler), appendEntry() {} }, async reason => {
    assert.equal(reason, 'inspection')
    return 'queued'
  })
  for (let index = 0; index < 24; index++) {
    hooks.get('tool_result')({ toolName: 'read', input: { path: `src/file${index}` },
      content: [{ type: 'text', text: `file ${index}` }] })
    if (index === 11) assert.match(hooks.get('context')({ messages: [] }).messages[0].content, /evidence is pending/)
  }
  await hooks.get('turn_end')({}, { abort() { paused = true }, ui: { notify() {} } })
  assert.equal(paused, true)
})
