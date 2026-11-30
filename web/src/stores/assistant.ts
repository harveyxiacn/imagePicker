import { create } from 'zustand'
import { assistantReducer, initialAssistantState, type AssistantAction, type AssistantState } from '@/lib/assistant'

const STORAGE_PREFIX = 'imagepicker.assistant.s.'

function loadSession(sessionId: number): AssistantState {
  try {
    const raw = sessionStorage.getItem(`${STORAGE_PREFIX}${sessionId}`)
    if (!raw) return initialAssistantState
    const parsed = JSON.parse(raw) as Partial<AssistantState>
    if (Array.isArray(parsed.items)) {
      const seq = typeof parsed.seq === 'number' ? parsed.seq : parsed.items.length
      return { items: parsed.items, planning: false, seq }
    }
  } catch {
    // ignore storage errors (SSR / restricted environments)
  }
  return initialAssistantState
}

function saveSession(sessionId: number | null, state: AssistantState) {
  if (sessionId === null) return
  try {
    sessionStorage.setItem(`${STORAGE_PREFIX}${sessionId}`, JSON.stringify({ items: state.items.slice(-60), seq: state.seq }))
  } catch {
    // ignore quota / storage errors
  }
}

interface AssistantStore extends AssistantState {
  open: boolean
  sessionId: number | null
  setOpen: (b: boolean) => void
  toggle: () => void
  bindSession: (sessionId: number) => void
  dispatch: (a: AssistantAction) => void
}

/** Drawer visibility + per-session transcript persisted in sessionStorage. */
export const useAssistant = create<AssistantStore>((set) => ({
  ...initialAssistantState,
  open: false,
  sessionId: null,
  setOpen: (open) => set({ open }),
  toggle: () => set((s) => ({ open: !s.open })),
  bindSession: (sessionId) =>
    set((s) => {
      if (s.sessionId === sessionId) return s
      return { ...loadSession(sessionId), sessionId }
    }),
  dispatch: (a) =>
    set((s) => {
      const next = assistantReducer(s, a)
      saveSession(s.sessionId, next)
      return next
    }),
}))
