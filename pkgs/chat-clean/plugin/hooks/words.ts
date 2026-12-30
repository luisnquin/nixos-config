const text = (v: unknown) => (typeof v === 'string' ? v.trim() : '')
const baseName = (path: string) => path.replace(/\/+$/, '').split('/').pop() ?? path

export const firstLine = (s: string) => (s.split('\n').find(l => l.trim() !== '') ?? '').trim()

export function plain(s: string): string {
  return firstLine(s)
    .replace(/\b[A-Za-z_][A-Za-z0-9_]*=\S+/g, ' ')
    .replace(/(?<![\w:\/.~-])(?:~|\.{0,2})\/[^\s'"`]+/g, baseName)
    .replace(/\b[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}\b|\b[0-9a-f]{12,}\b/gi, ' ')
    .replace(/\s+/g, ' ')
    .trim()
}

export function stepWords(tool: string, input: unknown): string {
  const i = (input ?? {}) as Record<string, unknown>
  const file = baseName(text(i.file_path) || text(i.notebook_path))
  const said = plain(text(i.description))
  if (said) return said
  switch (tool) {
    case 'Bash':
      return 'Running a shell command'
    case 'REPL':
      return 'Running a script'
    case 'Read':
      return `Reading ${file || 'a file'}`
    case 'Edit':
    case 'Write':
    case 'NotebookEdit':
      return `Editing ${file || 'a file'}`
    case 'Grep':
    case 'Glob':
      return 'Searching the code'
    case 'WebSearch':
      return `Searching the web for ${plain(text(i.query))}`
    case 'WebFetch':
      return `Opening ${/^\w+:\/\/(?:www\.)?([^/:?#]+)/.exec(text(i.url))?.[1] ?? 'a web page'}`
    case 'Skill':
      return `Loading the ${text(i.skill)} skill`
  }
  const mcp = /^mcp__(.+?)__(.+)$/.exec(tool)
  return `Using ${mcp ? `${mcp[1]} ${mcp[2]}`.replace(/_/g, ' ') : tool}`
}

export function elapsed(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000))
  const m = Math.floor(s / 60)
  if (m === 0) return `${s}s`
  return m < 60 ? `${m}m ${s % 60}s` : `${Math.floor(m / 60)}h ${m % 60}m`
}

const ERRORS: [RegExp, string][] = [
  [/safeguards|usage policy|\/legal\/aup/i, "The model's safeguards stopped this reply · esc esc to edit your message, or /model to switch"],
  [/529|overloaded/i, "Claude's servers are busy · send again in a moment"],
  [/prompt is too long|context length|too many tokens/i, 'This chat is too long for the model · run /compact'],
  [/401|403|authentication|login|api key|oauth/i, 'Login needed · run /login'],
  [/credit|billing/i, 'Billing problem on the account'],
  [/connection|econn|enotfound|fetch failed|network|socket|timed out|timeout/i, 'Connection lost · send again to retry'],
  [/\b5\d\d\b|server_error/i, "Server error on Claude's side · send again to retry"],
]

export function errorLine(s: string): string | undefined {
  const t = s.trim()
  if (!/^(API Error|Request timed out|Connection error|Claude AI usage limit|Credit balance|Invalid API key|Please run \/login|Prompt is too long)/i.test(t)) return undefined
  return ERRORS.find(([pattern]) => pattern.test(t))?.[1] ?? firstLine(t)
}
