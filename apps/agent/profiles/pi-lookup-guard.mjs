import { execFile } from 'node:child_process'
import { createHash } from 'node:crypto'

const checkpoint = 'angi-repeated-lookup'
const pauseAt = 7
const inspectionsBeforeWarning = 12
const inspectionsBeforePause = 24

export function lookupEvidence(event) {
  const output = event.content.filter(item => item.type === 'text').map(item => item.text).join('\n')
  if (event.toolName === 'read') {
    return event.isError || !output.trim() ? [] : [JSON.stringify(['read', event.input.path, output])]
  }
  if (event.toolName !== 'bash') return null
  const command = event.input.command
  // Compare numbered search results across equivalent pipelines. Skip commands
  // that could build, test, write files, or depend on a substitution.
  if (!command || /[\n`$<>]/.test(command)) return null
  const tokens = command.match(/(?:'[^']*'|"(?:\\.|[^"\\])*"|\\.|[^|;&"'\\])+|&&|\|\||[|;&]/g)
  if (!tokens || tokens.join('') !== command || tokens.includes('&')) return null
  const commands = tokens.filter(token => !['&&', '||', ';', '|'].includes(token)).map(part => part.trim()).filter(Boolean)
  if (!commands.every(part => /^(cd|rg|grep|head|tail|echo|printf)\s/.test(part) ||
      /^sed -n '\d+(?:,\d+)?p' [\w./ -]+$/.test(part))) return null
  if (!commands.some(part => /^(rg|grep)\s/.test(part))) return []
  const directory = commands.find(part => part.startsWith('cd ')) ?? ''
  const lines = output.split('\n').filter(line => /^(?:[^:\s]+:)?\d+:\s*\S/.test(line))
  return [...new Set(lines.slice(0, 24).map(line => `${directory}\n${line.trim()}`))]
}

function reportPause(reason) {
  return new Promise(resolve => {
    execFile('/usr/bin/python3', ['/usr/libexec/agx-agent/pi_lookup_guard.py', reason],
      { timeout: 2500 }, (error, stdout) => resolve(error ? '' : stdout.trim()))
  })
}

export default function angiLookupGuard(pi, report = reportPause) {
  const role = process.env.AGX_SWARM_ROLE
  if (!['builder', 'tester'].includes(role) || !process.env.AGX_SWARM_RUN) return
  const next = role === 'builder' ? 'Make the smallest relevant edit and run its focused check.' :
    'Run the handed-off check once. If evidence is pending, report what is missing and end the turn.'
  const recent = []
  let note = false
  let shouldPause = ''
  let inspections = 0

  const restore = (_event, ctx) => {
    const saved = ctx.sessionManager.getBranch().findLast(entry => entry.type === 'custom' && entry.customType === checkpoint)?.data
    note = saved === true ? 'repeated' : saved
    recent.length = 0
    shouldPause = ''
    inspections = 0
  }
  pi.on('session_start', restore)
  pi.on('session_tree', restore)
  pi.on('before_agent_start', () => {
    recent.length = 0
    shouldPause = ''
    inspections = 0
  })
  pi.on('context', event => {
    if (!note) return
    const warning = note === 'repeated' ? 'Repeated source lookups returned the same evidence. Recover it with one targeted lookup if it was compacted away.' :
      'The source inspection budget is nearly exhausted. Use the confirmed entry points.'
    return { messages: [{ role: 'system', content: `${warning} ${next} Report any specific blocker.`, timestamp: 0 }, ...event.messages] }
  })
  pi.on('tool_result', event => {
    const observed = lookupEvidence(event)
    if (observed === null) {
      recent.length = 0
      if (!event.isError && (['edit', 'write'].includes(event.toolName) ||
          (event.toolName === 'bash' && /(?:^|&&\s*)(?:agent check|angi-build|cargo (?:build|check|test))\s/.test(event.input.command ?? '')))) {
        shouldPause = ''
        inspections = 0
        if (note) {
          note = false
          pi.appendEntry(checkpoint, false)
        }
      }
      return
    }
    inspections++
    const evidence = observed.map(value => createHash('sha256').update(value).digest('hex'))
    recent.push(new Set(evidence))
    if (recent.length > 24) recent.shift()
    const count = Math.max(0, ...evidence.map(match => recent.filter(call => call.has(match)).length))
    if (!note && (count >= 3 || inspections >= inspectionsBeforeWarning)) {
      note = count >= 3 ? 'repeated' : 'inspection'
      pi.appendEntry(checkpoint, note)
    }
    shouldPause ||= count >= pauseAt ? 'repeated' : inspections >= inspectionsBeforePause ? 'inspection' : ''
  })
  pi.on('turn_end', async (_event, ctx) => {
    if (!shouldPause) return
    const reason = shouldPause
    shouldPause = ''
    const outcome = await report(reason)
    if (!outcome) return
    ctx.ui.notify(outcome === 'queued' ? 'ANGI paused source inspection and notified the orchestrator.' :
      'ANGI paused source inspection again. The agent is ready for a new instruction.', 'warning')
    ctx.abort()
  })
}
