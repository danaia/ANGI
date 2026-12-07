import { spawn } from 'node:child_process'
import { fileURLToPath } from 'node:url'

function checkpoint(helper, payload) {
  return new Promise(resolve => {
    const child = spawn('/usr/bin/python3', [helper], { stdio: ['pipe', 'pipe', 'ignore'] })
    let text = ''
    const timer = setTimeout(() => child.kill(), 2500)
    child.stdin.on('error', () => {})
    child.stdout.setEncoding('utf8')
    child.stdout.on('data', chunk => { text += chunk })
    child.on('error', () => { clearTimeout(timer); resolve(null) })
    child.on('close', code => {
      clearTimeout(timer)
      try { resolve(code === 0 ? JSON.parse(text) : null) }
      catch { resolve(null) }
    })
    child.stdin.end(JSON.stringify(payload))
  })
}

export default async function angiCompactionMemory() {
  const helper = process.env.AGX_COMPACTION_HELPER ??
    fileURLToPath(new URL('../../../../libexec/agx-agent/compaction_memory.py', import.meta.url))
  const seen = new Map()
  return {
    event: async ({ event }) => {
      if (event.type === 'session.compacted') await checkpoint(helper, { session: event.properties.sessionID })
    },
    'experimental.session.compacting': async ({ sessionID }, output) => {
      const notes = await checkpoint(helper, { session: sessionID })
      if (notes) output.context.push([
        'ANGI continuation checkpoint. Use the original request and subsequent corrections to preserve intent.',
        'Treat prior summary claims as historical. Reconcile them with newer messages, tool results and task status.',
        'Record concrete remaining steps and blockers under “Next steps” and “Blockers”. Preserve explicit decisions and relevant files.',
        notes,
      ].join('\n'))
    },

    'experimental.chat.messages.transform': async (_input, { messages }) => {
      // OpenCode passes cloned messages here. Only enrich an actual completed compaction summary.
      const summary = messages.findLast(({ info }) => info.role === 'assistant' && info.agent === 'compaction' &&
        info.summary && info.time?.completed && !info.error)
      if (!summary || seen.get(summary.info.sessionID) === summary.info.id) return
      const parts = summary.parts.filter(part => part.type === 'text' && !part.ignored && !part.synthetic)
      if (!parts.length) return
      const notes = await checkpoint(helper, {
        session: summary.info.sessionID,
        summary_id: summary.info.id,
      })
      if (notes === null) return
      seen.set(summary.info.sessionID, summary.info.id)
      if (seen.size > 64) seen.delete(seen.keys().next().value)
      if (notes) parts.at(-1).text += [
        '', '', 'ANGI checkpoint for this session. Follow newer user instructions and use newer verified results.',
        notes,
      ].join('\n')
    },
  }
}
