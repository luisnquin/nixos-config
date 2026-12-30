import { expect, mock, test } from 'claude-code/testing'

import { errorLine, stepWords } from '../hooks/words'

const VIEW = { columns: 100, rows: 40, isFullscreen: true }

test('step words never show a raw command, a path or an id', () => {
  expect(stepWords('Bash', { command: 'cd /tmp/x && make' })).toBe('Running a shell command')
  expect(stepWords('Bash', { command: 'x', description: 'Run the tests in /tmp/a438b492/run' })).toBe('Run the tests in run')
  expect(stepWords('Bash', { description: 'Read pkgs/default.nix' })).toBe('Read pkgs/default.nix')
  expect(stepWords('Read', { file_path: '/repo/src/app.py' })).toBe('Reading app.py')
  expect(stepWords('mcp__linear__get_issue', {})).toBe('Using linear get issue')
})

test('only an API error becomes an error line', () => {
  expect(errorLine('API Error: 529 {"type":"overloaded_error"}')).toContain('busy')
  expect(errorLine('API Error: something new\nmore')).toBe('API Error: something new')
  expect(errorLine('The API Error: 529 means the servers are busy')).toBeUndefined()
})

test('a turn folds into one line that opens, and raw hands the rows back', async ($, on) => {
  mock.clock(on, { now: Date.parse('2026-12-29T12:00:00Z') })
  mock.store(on)
  on('ui.render', () => ({ type: 'engine', ref: 0 }) as never)
  on('command.register', (_$, e) => ({ value: { command: e.name } }))
  on('session.start', (_$, e) => ({ cwd: e.cwd }))
  on('turn.start', (_$, e) => ({ turnId: e.turnId }))
  on('agent.list', () => ({ value: [] }))
  const uses = [
    { tool_use_id: 'a', tool: 'Read', input: { file_path: '/x/one.ts' }, text: 'ok' },
    { tool_use_id: 'b', tool: 'Bash', input: { command: 'false' }, text: 'no', isError: true },
    { tool_use_id: 'c', tool: 'Agent', input: { prompt: 'look' }, text: 'ok' },
  ]
  on('session.messages', () => ({
    value: [
      { role: 'user', text: 'go', toolUses: [] },
      { role: 'assistant', text: '', toolUses: uses },
    ] as never,
  }))
  await $.session.start({ cwd: '/x', surface: 'terminal', isInteractive: true } as never)

  const row = (id: string) =>
    $.ui.mount({
      plugin: 'chat-clean',
      surface: 'terminal',
      component: 'ToolUse',
      requestId: id,
      props: { tool_use_id: id, tool: 'Bash', input: {}, isRunning: false, isErrored: false, isInterrupted: false },
      viewport: VIEW,
    })
  const first = await row('a')
  expect((await first.find({ key: 'steps' }))?.text).toContain('2 steps this turn')
  expect(await (await row('b')).drawn()).toMatchObject({ props: { display: 'none' } })
  expect(await (await row('c')).drawn()).toMatchObject({ type: 'engine' })

  await first.press({ key: 'steps' })
  expect(await first.find({ type: 'Text', text: /Reading one.ts/ })).toBeDefined()
  expect(await first.find({ type: 'Text', text: /Running a shell command · failed/ })).toBeDefined()

  await $.command.run({ command: 'feed', args: 'raw', origin: { kind: 'composer' }, presentation: { isFullscreen: true, columns: 100 } })
  expect(await first.drawn()).toMatchObject({ type: 'engine' })
})
