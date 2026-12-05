import { appendFile, mkdir } from 'node:fs/promises'
import { join } from 'node:path'

const builder = 'angi-builder'
const modelId = 'qwen/qwen4-35b-a3b'
const prefix = /^\s*"?\[builder-low\](?:\s|$)/

export default async function angiBuilderReasoning() {
  const debug = new Map()

  return {
    'chat.message': async ({ sessionID }, { message, parts }) => {
      if (message.agent !== builder || message.model?.providerID !== 'lmstudio' ||
          message.model?.modelID !== modelId) return
      const text = parts.find(part => part.type === 'text' && !part.synthetic)?.text ?? ''
      if (prefix.test(text)) {
        debug.set(sessionID, { id: message.id, logged: false })
      } else {
        debug.delete(sessionID)
      }
    },

    'chat.params': async ({ sessionID, agent, model, message }, { options }) => {
      if (agent !== builder || model.providerID !== 'lmstudio' || model.id !== modelId) return

      const turn = debug.get(sessionID)
      const low = turn !== undefined && turn.id === message.id
      options.reasoningEffort = low ? 'low' : 'none'
      if (!low || turn.logged || !process.env.XDG_STATE_HOME) return
      turn.logged = true

      const directory = join(process.env.XDG_STATE_HOME, 'angi-swarm')
      try {
        await mkdir(directory, { recursive: true, mode: 0o700 })
        await appendFile(join(directory, 'builder-reasoning-escalations.jsonl'), JSON.stringify({
          at: new Date().toISOString(),
          session: sessionID,
          message: message.id,
          effort: 'low',
        }) + '\n', { mode: 0o600 })
      } catch (error) {
        turn.logged = false
        process.stderr.write(`ANGI could not record the builder reasoning override: ${error.message}\n`)
      }
    },
  }
}
