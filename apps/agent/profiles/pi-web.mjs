import { execFile } from 'node:child_process'
import { Type } from 'typebox'

export default function (pi) {
  for (const [name, description, field] of [
    ['web_search', 'Search the web for current information, news, and weather. Returns titles, snippets, and source links.', 'query'],
    ['web_read', 'Read the text of a web page at a search result URL.', 'url'],
  ]) {
    pi.registerTool({
      name,
      label: name === 'web_search' ? 'Search the web' : 'Read web page',
      description,
      parameters: Type.Object({ [field]: Type.String({ description: field === 'query' ? 'Search terms' : 'HTTP or HTTPS URL' }) }),
      async execute(_id, params, signal) {
        return await new Promise(resolve => {
          execFile('/usr/bin/python3', ['/usr/libexec/agx-agent/web_lookup.py', name === 'web_search' ? 'search' : 'read', params[field]],
            { timeout: 20000, maxBuffer: 100000, signal }, (error, stdout, stderr) => {
              resolve({ content: [{ type: 'text', text: stdout.trim() || stderr.trim() || error?.message || 'No result.' }], details: {}, isError: !!error })
            })
        })
      },
    })
  }
}
