import { atom, read, update } from 'claude-code'
import type { EngineInterface, Register } from 'claude-code'

import type { Job, Step, Turn } from '../types'
import { elapsed, errorLine, stepWords } from './words'

const isRaw = atom({ plugin: 'chat-clean', key: 'isRaw' } as const, false)
const turnNow = atom({ plugin: 'chat-clean', key: 'turnNow' } as const, null as Turn | null)
const jobs = atom({ plugin: 'chat-clean', key: 'jobs' } as const, [] as Job[])
const background = atom({ plugin: 'chat-clean', key: 'background' } as const, '')

const firstOf = { plugin: 'chat-clean', key: 'firstOf' } as const
const steps = { plugin: 'chat-clean', key: 'steps' } as const
const isUnfolded = { plugin: 'chat-clean', key: 'isUnfolded' } as const
const sentAt = { plugin: 'chat-clean', key: 'sentAt' } as const

const NAME_WIDTH = 7
const REBUILT_CALLS = 400
const OWN_ROW = new Set(['Agent', 'Task', 'AskUserQuestion'])
const PERSON = new Set(['composer', 'bridge', 'sdk', 'scheduled-trigger'])

async function addStep($: EngineInterface, first: string, step: Step) {
  await $.state.set({ ...firstOf, id: step.id }, first)
  await update($, { ...steps, id: first }, list => [...(list ?? []), step])
}

async function rebuild($: EngineInterface) {
  const found: { first: string; step: Step }[] = []
  let first: string | null = null
  for (const m of await $.session.messages()) {
    if (m.role === 'user' && m.text.trim() !== '' && !m.toolResults?.length) first = null
    for (const u of m.toolUses) {
      if (u.tool === 'Poll') await $.state.set({ ...firstOf, id: u.tool_use_id }, '')
      if (OWN_ROW.has(u.tool) || u.tool === 'Poll') continue
      first ??= u.tool_use_id
      found.push({ first, step: { id: u.tool_use_id, words: stepWords(u.tool, u.input), isFailed: u.isError === true } })
    }
  }
  const kept = new Set(found.slice(-REBUILT_CALLS).map(f => f.first))
  for (const { first, step } of found)
    if (kept.has(first) && (await read($, { ...firstOf, id: step.id })) === undefined) await addStep($, first, step)
}

async function refreshBackground($: EngineInterface) {
  const running = await read($, jobs)
  if (running.length === 0 && (await read($, turnNow)) === null && (await read($, background)) === '') return
  const agents = (await $.agent.list()).filter(
    a => a.parentId === undefined && a.teammateId === undefined && ['running', 'pending', 'waiting'].includes(a.status),
  )
  const group = (noun: string, names: string[]) => (names.length ? [`${names.length} ${noun}${names.length > 1 ? 's' : ''}: ${names.join(', ')}`] : [])
  const parts = [...group('subagent', agents.map(a => a.description)), ...group('background job', running.map(j => j.words))]
  const since = Math.min(...agents.map(a => a.startTime), ...running.map(j => j.since))
  const line = parts.length ? [elapsed((await $.clock.now()) - since), ...parts].join(' · ') : ''
  if (line !== (await read($, background))) await update($, background, () => line)
}

export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    const saved = await $.store.get('isRaw')
    await update($, isRaw, () => saved === true)
    await $.command.register({ name: 'feed', description: "Switch the chat between clean and Claude Code's own look", argumentHint: 'clean | raw', immediate: true })
    await rebuild($)
    $.clock.every(1000, () => refreshBackground($))
    return next(e)
  })

  on('command.run', { command: 'feed' }, async ($, e) => {
    const look = e.args.trim()
    if (look !== '' && look !== 'clean' && look !== 'raw') return { text: 'Usage: /feed [clean | raw]' }
    const raw = await update($, isRaw, was => (look === '' ? !was : look === 'raw'))
    await $.store.set('isRaw', raw)
    return { text: `Chat view: ${raw ? 'raw' : 'clean'}` }
  })

  on('turn.start', async ($, e, next) => {
    if (e.agentId === undefined) await update($, turnNow, () => ({ first: null, current: null }))
    return next(e)
  })

  on('turn.complete', async ($, e, next) => {
    if (e.agentId === undefined) await update($, turnNow, () => null)
    return next(e)
  })

  on('classic.Stop', async ($, e, next) => {
    const now = await $.clock.now()
    const listed = (e.background_tasks ?? []).filter(t => !/agent|teammate/i.test(t.type))
    await update($, jobs, old =>
      listed.map(t => ({ id: t.id, words: stepWords('Bash', t), since: old.find(j => j.id === t.id)?.since ?? now })),
    )
    await refreshBackground($)
    return next(e)
  })

  on('session.append', async ($, e, next) => {
    if (e.agentId !== undefined) return next(e)
    if (e.door === 'prompt' && !e.message.isMeta) {
      const d = new Date(await $.clock.now())
      await $.state.set({ ...sentAt, id: e.uuid }, [d.getHours(), d.getMinutes()].map(n => String(n).padStart(2, '0')).join(':'))
    }
    for (const b of e.message.content) {
      if (b.type === 'tool_use' && b.name === 'Poll') await $.state.set({ ...firstOf, id: String(b.id) }, '')
      else if (b.type === 'tool_use' && !OWN_ROW.has(String(b.name))) {
        const id = String(b.id)
        const words = stepWords(String(b.name), b.input)
        const current = b.name === 'REPL' ? null : { id, words }
        const turn = await update($, turnNow, t => t && { first: t.first ?? id, current })
        await addStep($, turn?.first ?? id, { id, words, isFailed: false })
      }
      if (b.type === 'tool_result') {
        const id = String(b.tool_use_id)
        await update($, turnNow, t => (t?.current?.id === id ? { ...t, current: null } : t))
        const first = b.is_error === true ? await read($, { ...firstOf, id }) : undefined
        if (first !== undefined) await update($, { ...steps, id: first }, list => (list ?? []).map(s => (s.id === id ? { ...s, isFailed: true } : s)))
      }
      if (b.type === 'text' && e.message.type !== 'assistant') {
        const ended = [...String(b.text).matchAll(/<task-id>([^<]+)<\/task-id>/g)].map(m => m[1])
        if (ended.length) await update($, jobs, list => list.filter(j => !ended.includes(j.id)))
      }
    }
    return next(e)
  })

  on('ui.render', { component: ['ToolUse', 'ToolGroup'] }, async ($, e, next) => {
    if (e.props.isExpanded || (await read($, isRaw))) return next(e)
    const ids = e.component === 'ToolUse' ? [e.props.tool_use_id] : e.props.calls.map(c => c.tool_use_id ?? '')
    const firsts = await Promise.all(ids.map(id => read($, { ...firstOf, id })))
    if (firsts.includes(undefined)) return next(e)
    const { Box, Button, Text } = $.ui.resolve(e)
    const first = ids.find((id, i) => id === firsts[i])
    if (first === undefined) return <Box display="none" />
    const list = (await read($, { ...steps, id: first })) ?? []
    const isOpen = (await read($, { ...isUnfolded, id: first })) === true
    return (
      <Box flexDirection="column" paddingLeft={NAME_WIDTH}>
        <Button key="steps" plain dimColor onPress={() => update($, { ...isUnfolded, id: first }, was => was !== true)}>
          {`${isOpen ? '⌄' : '›'} ${list.length} step${list.length === 1 ? '' : 's'} this turn`}
        </Button>
        {isOpen &&
          list.map(s => (
            <Text key={s.id} dimColor={!s.isFailed} color={s.isFailed ? 'error' : undefined} wrap="truncate-end">
              {`  ${s.words}${s.isFailed ? ' · failed' : ''}`}
            </Text>
          ))}
      </Box>
    )
  })

  on('ui.render', { component: 'ToolResult' }, async ($, e, next) => {
    if (e.props.isExpanded || (await read($, isRaw)) || (await read($, { ...firstOf, id: e.props.tool_use_id })) === undefined) return next(e)
    const { Box } = $.ui.resolve(e)
    return <Box display="none" />
  })

  on('ui.render', { component: ['TurnDuration', 'ToolProgress'] }, async ($, e, next) => {
    if ((e.component === 'TurnDuration' && e.props.isExpanded) || (await read($, isRaw))) return next(e)
    const { Box } = $.ui.resolve(e)
    return <Box display="none" />
  })

  on('ui.render', { component: 'Spinner' }, async ($, e, next) => {
    const words = (await read($, turnNow))?.current?.words
    if (words === undefined || e.props.message !== null || (await read($, isRaw))) return next(e)
    return next({ ...e, props: { ...e.props, message: words } })
  })

  on('ui.render', { component: 'AssistantMessage' }, async ($, e, next) => {
    if (await read($, isRaw)) return next(e)
    const { Box, Markdown, Text } = $.ui.resolve(e)
    const error = errorLine(e.props.text)
    return (
      <Box flexDirection="row" marginTop={e.props.isFirstOfReply ? 1 : 0}>
        <Box width={NAME_WIDTH} flexShrink={0}>
          <Text color={error ? 'error' : 'claude'}>{error ? 'error' : e.props.isFirstOfReply ? 'claude' : ''}</Text>
        </Box>
        <Box flexGrow={1} flexShrink={1}>
          {error ? <Text wrap="truncate-end">{error}</Text> : <Markdown text={e.props.text} />}
        </Box>
      </Box>
    )
  })

  on('ui.render', { component: 'UserMessage' }, async ($, e, next) => {
    if (e.props.isExpanded || !PERSON.has(e.props.origin.kind) || (await read($, isRaw))) return next(e)
    const { Box, Text } = $.ui.resolve(e)
    const time = await read($, { ...sentAt, id: e.requestId })
    return (
      <Box flexDirection="row" marginTop={1}>
        <Box width={NAME_WIDTH} flexShrink={0}>
          <Text color="suggestion">you</Text>
        </Box>
        <Box flexGrow={1} flexShrink={1}>
          <Text color="suggestion">{e.props.text}</Text>
        </Box>
        {time && (
          <Box flexShrink={0} paddingLeft={2}>
            <Text dimColor>{time}</Text>
          </Box>
        )}
      </Box>
    )
  })

  on('ui.render', { component: 'AbovePrompt' }, async ($, e, next) => {
    const line = await read($, background)
    if (line === '' || e.props.hasSurvey || (await read($, isRaw))) return next(e)
    const { Box, Text } = $.ui.resolve(e)
    return (
      <Box flexDirection="row" gap={1} paddingLeft={NAME_WIDTH}>
        <Text color="claude">●</Text>
        <Text dimColor wrap="truncate-end">
          {line}
        </Text>
      </Box>
    )
  })
}
