import { randomUUID } from 'node:crypto'
import { mkdir, readFile, rename, rm, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { setTimeout as pause } from 'node:timers/promises'

export default async function angiSwarmQuestion() {
  const run = process.env.AGX_SWARM_RUN
  const role = process.env.AGX_SWARM_ROLE
  if (!run || !['orchestrator', 'builder', 'tester'].includes(role)) return {}
  const folder = join(run, 'questions')
  return {
    tool: {
      ask_user: {
        description: 'Ask for a decision in the ANGI desktop when the answer is required to proceed.',
        args: {
          question: { type: 'string', description: 'The decision and why it is needed.' },
          options: { type: 'array', items: { type: 'string' }, description: 'Up to four concise options. Use an empty array for a written answer.' },
        },
        async execute({ question, options = [] }, { abort }) {
          if (typeof question !== 'string' || !question.trim() || question.length > 1400 ||
              !Array.isArray(options) || options.length > 4 ||
              options.some(value => typeof value !== 'string' || value.length > 64)) {
            return 'Ask one short question with up to four choices of 64 characters each.'
          }
          const choices = [...new Set(options.map(value => value.trim()).filter(Boolean))]
          const id = randomUUID()
          const request = join(folder, id + '.json')
          const reply = join(folder, id + '.reply.json')
          const temporary = request + '.tmp'
          await mkdir(folder, { recursive: true, mode: 0o700 })
          try {
            await writeFile(temporary, JSON.stringify({ id, role, pid: process.pid, question, options: choices }),
              { flag: 'wx', mode: 0o600 })
            await rename(temporary, request)
            while (!abort?.aborted) {
              try {
                const { answer } = JSON.parse(await readFile(reply, 'utf8'))
                return answer == null ? 'The user skipped this question.' : JSON.stringify({ answer })
              } catch (error) {
                if (error.code !== 'ENOENT') throw error
              }
              await pause(250, undefined, { signal: abort })
            }
            return 'The question was cancelled.'
          } catch (error) {
            if (abort?.aborted) return 'The question was cancelled.'
            throw error
          } finally {
            await Promise.all([request, reply, temporary].map(path => rm(path, { force: true })))
          }
        },
      },
    },
  }
}
