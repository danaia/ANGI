import { execFile } from 'node:child_process'
import { createHash } from 'node:crypto'

const checkpoint = 'angi-repeated-lookup'
const pauseAt = 7
const warning = 'ANGI detected repeated source lookups returning the same evidence. Use the confirmed result, or recover it with one targeted lookup if it was compacted away. Make the smallest relevant edit and run its focused check, or report the specific decision that blocks you.'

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

function reportPause() {
  return new Promise(resolve => {
    execFile('/usr/bin/python3', ['/usr/libexec/agx-agent/pi_lookup_guard.py'],
      { timeout: 2500 }, (error, stdout) => resolve(error ? '' : stdout.trim()))
  })
}

export default function angiLookupGuard(pi, report = reportPause) {
  if (process.env.AGX_SWARM_ROLE !== 'builder' || !process.env.AGX_SWARM_RUN) return
  const recent = []
  let note = false
  let shouldPause = false

  const restore = (_event, ctx) => {
    note = ctx.sessionManager.getBranch().findLast(entry => entry.type === 'custom' && entry.customType === checkpoint)?.data === true
    recent.length = 0
    shouldPause = false
  }
  pi.on('session_start', restore)
  pi.on('session_tree', restore)
  pi.on('before_agent_start', () => {
    recent.length = 0
    shouldPause = false
  })
  pi.on('context', event => {
    if (note) return { messages: [{ role: 'system', content: warning, timestamp: 0 }, ...event.messages] }
  })
  pi.on('tool_result', event => {
    const observed = lookupEvidence(event)
    if (observed === null) {
      recent.length = 0
      shouldPause = false
      if (note && !event.isError && ['edit', 'write'].includes(event.toolName)) {
        note = false
        pi.appendEntry(checkpoint, false)
      }
      return
    }
    const evidence = observed.map(value => createHash('sha256').update(value).digest('hex'))
    recent.push(new Set(evidence))
    if (recent.length > 24) recent.shift()
    const count = Math.max(0, ...evidence.map(match => recent.filter(call => call.has(match)).length))
    if (count >= 3 && !note) {
      note = true
      pi.appendEntry(checkpoint, true)
    }
    shouldPause ||= count >= pauseAt
  })
  pi.on('turn_end', async (_event, ctx) => {
    if (!shouldPause) return
    shouldPause = false
    const outcome = await report()
    if (!outcome) return
    ctx.ui.notify(outcome === 'queued' ? 'ANGI paused repeated source lookups and notified the orchestrator.' :
      'ANGI paused repeated source lookups again. The builder is ready for a new instruction.', 'warning')
    ctx.abort()
  })
}
