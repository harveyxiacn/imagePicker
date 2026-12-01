import { QueryClient } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { api } from '@/api/client'
import type { EditStack } from '@/api/types'
import { useEdit } from '@/stores/edit'
import { useToasts } from '@/stores/toasts'
import { undo } from './actions'
import { getAdjust, setCrop, emptyStack } from './edit'
import { matchReferenceApply } from './editActions'
import { useHistory } from './history'

beforeEach(() => {
  useHistory.getState().clear()
  useToasts.setState({ toasts: [] })
})

afterEach(() => {
  vi.restoreAllMocks()
})

describe('matchReferenceApply', () => {
  it('merges returned adjust into the current edit stack and pushes an undo entry', async () => {
    const qc = new QueryClient()
    const initial: EditStack = setCrop(emptyStack(), { rect: [0.1, 0.1, 0.8, 0.8] })
    useEdit.getState().load(10, initial)

    const putSpy = vi.spyOn(api, 'putEdits').mockResolvedValue({
      photo_id: 10,
      stack: initial,
      updated_at: Date.now(),
      thumb_version: 'v2',
    })
    const matchSpy = vi.spyOn(api, 'matchReference').mockResolvedValue({
      adjust: { exposure: 0.4, contrast: 15, temp: 350, source: 'match_reference' },
    })

    const ok = await matchReferenceApply(qc, 22, 0.8, 'Match ref #22')
    expect(ok).toBe(true)
    expect(matchSpy).toHaveBeenCalledWith(10, { reference_photo_id: 22, strength: 0.8 })

    const stack = useEdit.getState().stack
    const adj = getAdjust(stack)
    expect(adj.exposure).toBe(0.4)
    expect(adj.contrast).toBe(15)
    expect(adj.temp).toBe(350)
    expect(adj.source).toBe('match_reference')
    // Preserves existing non-global ops such as crop
    expect(stack.ops.some((o) => o.type === 'crop')).toBe(true)

    const hist = useHistory.getState().undoStack
    expect(hist).toHaveLength(1)
    expect(hist[0].label).toBe('Match ref #22')
    expect(hist[0].edits?.[0].before).toEqual(initial)

    expect(useEdit.getState().autoApplied?.mode).toBe('match_reference')
    expect(useEdit.getState().flash).toEqual(['exposure', 'contrast', 'temp'])

    await undo(qc)
    expect(useEdit.getState().stack).toEqual(initial)
    expect(putSpy).toHaveBeenCalled()
  })

  it('pushes an error toast and leaves stack unchanged when matchReference fails', async () => {
    const qc = new QueryClient()
    const initial = emptyStack()
    useEdit.getState().load(10, initial)

    vi.spyOn(api, 'matchReference').mockRejectedValue(new Error('network error'))
    const ok = await matchReferenceApply(qc, 22, 1, 'Match ref #22')

    expect(ok).toBe(false)
    expect(useEdit.getState().stack).toEqual(initial)
    expect(useHistory.getState().undoStack).toHaveLength(0)
    expect(useToasts.getState().toasts).toHaveLength(1)
    expect(useToasts.getState().toasts[0].kind).toBe('error')
  })
})
