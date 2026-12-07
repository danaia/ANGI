import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import register from '../apps/agent/profiles/pi-workflow-checkpoint.mjs'

test('compactions and resume retain the latest assignment, edits and check evidence', t => {
  const root = mkdtempSync(join(tmpdir(), 'angi-pi-workflow-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  process.env.AGX_SWARM_ROLE = 'builder'
  process.env.AGX_SWARM_RUN = root
  writeFileSync(join(root, 'brief.txt'), 'Open the monitor from the header.')

  const entries = []
  const context = { cwd: root, sessionManager: { getBranch: () => entries } }
  function hooksForSession() {
    const hooks = new Map()
    register({ on: (name, fn) => hooks.set(name, fn),
      appendEntry: (customType, data) => entries.push({ type: 'custom', customType, data }) })
    hooks.get('session_start')({}, context)
    return hooks
  }
  const hooks = hooksForSession()
  hooks.get('message_end')({ message: { role: 'user', content: '[ANGI message 2 from orchestrator] Use a single click.' } })
  hooks.get('tool_result')({ toolName: 'read', input: { path: 'app.slint' }, content: [] }, context)
  hooks.get('tool_result')({ toolName: 'edit', input: { path: 'app.slint' } }, context)
  const input = { command: 'agent check build -- angi-build gui-check' }
  hooks.get('tool_call')({ toolName: 'bash', input })
  const result = { exit: 0, revision: 'e'.repeat(64), log: '123-builder-build.log' }
  hooks.get('tool_result')({ toolName: 'bash', input, content: [{type: 'text', text: JSON.stringify(result)}] }, context)
  for (let i = 0; i < 10; i++) hooks.get('session_compact')()

  const resumed = hooksForSession()
  const note = resumed.get('context')({ messages: [] }).messages[0].content
  assert.match(note, /Open the monitor/)
  assert.match(note, /Use a single click/)
  assert.match(note, /app\.slint/)
  assert.match(note, /123-builder-build\.log/)
  const metrics = JSON.parse(readFileSync(join(root, 'builder-workflow.json'), 'utf8'))
  assert.equal(metrics.inspections_before_first_check, 1)
  assert.ok(metrics.first_edit_ms >= 0 && metrics.first_check_ms >= metrics.first_edit_ms)
})
