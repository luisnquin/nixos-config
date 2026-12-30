export type Step = { id: string; words: string; isFailed: boolean }

export type Turn = { first: string | null; current: { id: string; words: string } | null }

export type Job = { id: string; words: string; since: number }

declare module 'claude-code' {
  interface PluginState {
    'chat-clean': {
      isRaw: boolean
      turnNow: Turn | null
      jobs: Job[]
      background: string
      firstOf: StateFamily<string>
      steps: StateFamily<Step[]>
      isUnfolded: StateFamily<boolean>
      sentAt: StateFamily<string>
    }
  }
}
