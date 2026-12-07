import { readFileSync, renameSync, writeFileSync } from 'node:fs'
import { basename, isAbsolute, join, relative, resolve } from 'node:path'

const kind = 'angi-workflow-checkpoint'
const runCheck = /(?:^|&&\s*)agent check\s/
const short = (text, limit) => String(text ?? '').replace(/\s+/g, ' ').trim().slice(0, limit)

function textContent(content) {
  return typeof content === 'string' ? content : content?.filter(item => item.type === 'text').map(item => item.text).join('\n')
}

export default function angiWorkflowCheckpoint(pi) {
  const run = process.env.AGX_SWARM_RUN
  const role = process.env.AGX_SWARM_ROLE
  if (!run || !['builder', 'tester'].includes(role)) return
  let original = ''
  try { original = short(readFileSync(join(run, 'brief.txt'), 'utf8'), 700) } catch { /* A missing brief does not stop Pi. */ }
  const empty = () => ({ assignment: '', files: [], check: null, inspections: 0, firstEditMs: null, firstCheckMs: null, started: Date.now() })
  let state = empty()
  let continued = false

  function persist() {
    pi.appendEntry(kind, structuredClone(state))
    // Log only timings and counts for comparison across runs. The task text stays in the private Pi session.
    const metrics = join(run, `${role}-workflow.json`)
    try {
      writeFileSync(`${metrics}.${process.pid}`, JSON.stringify({ first_edit_ms: state.firstEditMs,
        first_check_ms: state.firstCheckMs, inspections_before_first_check: state.inspections }), { mode: 0o600 })
      renameSync(`${metrics}.${process.pid}`, metrics)
    } catch { /* Metrics must never delay or block a turn. */ }
  }

  function restore(_event, ctx) {
    const branch = ctx.sessionManager.getBranch()
    const entry = branch.findLast(item => item.type === 'custom' && item.customType === kind)
    state = entry ? structuredClone(entry.data) : empty()
    continued = Boolean(entry) || branch.some(item => item.type === 'compaction')
  }
  pi.on('session_start', restore)
  pi.on('session_tree', restore)
  pi.on('session_compact', () => { continued = true; persist() })
  pi.on('agent_settled', persist)

  pi.on('message_end', ({ message }) => {
    if (message.role !== 'user') return
    const text = short(textContent(message.content), 650)
    const peer = /^\[ANGI message \d+ from (\w+)\]/.exec(text)
    if (!text || (peer && !['orchestrator', 'builder', 'user'].includes(peer[1]))) return
    if (text.startsWith('Read ') && text.includes('-profile.md')) return
    state.assignment = text
    persist()
  })

  pi.on('tool_call', event => {
    if (event.toolName === 'bash' && runCheck.test(event.input?.command ?? '') && state.firstCheckMs === null) {
      state.firstCheckMs = Date.now() - state.started
      persist()
    }
  })

  pi.on('tool_result', (event, ctx) => {
    const command = event.input?.command ?? ''
    if (state.firstCheckMs === null && (event.toolName === 'read' ||
        (event.toolName === 'bash' && /(?:^|&&\s*)(?:rg|grep|sed -n|find|ls)\s/.test(command)))) state.inspections++
    if (!event.isError && ['edit', 'write'].includes(event.toolName) && typeof event.input?.path === 'string') {
      const path = relative(ctx.cwd, resolve(ctx.cwd, event.input.path))
      if (!path || path.startsWith('..') || isAbsolute(path)) return
      state.files = [...state.files.filter(item => item !== path), short(path, 160)].slice(-4)
      state.check = null
      state.firstEditMs ??= Date.now() - state.started
      persist()
    }
    if (event.toolName !== 'bash' || !runCheck.test(command)) return
    state.firstCheckMs ??= Date.now() - state.started
    const line = textContent(event.content)?.split('\n').findLast(value => value.startsWith('{"exit":'))
    try {
      const result = JSON.parse(line)
      if (Number.isInteger(result.exit) && /^[a-f0-9]{64}$/.test(result.revision) &&
          /^(\d+)-(builder|tester)-(build|test)\.log$/.test(result.log)) {
        state.check = `${result.exit === 0 ? 'Passed' : `Exit ${result.exit}`} at ${result.revision.slice(0, 12)} (${basename(result.log)})`
      }
    } catch { /* An incomplete result is not evidence. */ }
    persist()
  })

  pi.on('context', event => {
    if (!continued || !(original || state.assignment || state.files.length || state.check)) return
    const content = ['ANGI continuation record. Reconcile this information with newer instructions and the current checkout.',
      original && `Original brief: ${original}`, state.assignment && `Latest assignment or refinement: ${state.assignment}`,
      state.files.length && `Last confirmed edits: ${state.files.join(', ')}`, state.check && `Last recorded check: ${state.check}`,
      state.check ? 'Use the recorded evidence if the revision still matches. Continue with the remaining acceptance step.' :
        'Resume from the confirmed edits and run the next focused check. Ask for a specific missing decision if blocked.'].filter(Boolean).join('\n')
    return { messages: [{ role: 'system', content, timestamp: 0 }, ...event.messages] }
  })
}
