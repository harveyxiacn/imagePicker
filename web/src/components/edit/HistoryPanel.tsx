import { useQueryClient } from '@tanstack/react-query'
import { Pencil, X } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { redo, undo } from '@/lib/actions'
import { useHistory, type HistoryEntry } from '@/lib/history'
import { useEdit } from '@/stores/edit'

function matchesPhoto(e: HistoryEntry, photoId: number | null): boolean {
  if (photoId === null) return true
  if (e.edits?.some((x) => x.photoId === photoId)) return true
  if (e.changes.some((x) => x.id === photoId)) return true
  return false
}

/** History list (▸ 历史): click an entry to revert to the state after it (repeated undo / redo). Shared by the desktop panel and the phone sheet. */
export function HistoryList({ photoOnly = false }: { photoOnly?: boolean }) {
  const { t } = useTranslation()
  const qc = useQueryClient()
  const undoStack = useHistory((s) => s.undoStack)
  const redoStack = useHistory((s) => s.redoStack)
  const photoId = useEdit((s) => s.photoId)

  const revertTo = async (k: number) => {
    const n = undoStack.length - 1 - k
    for (let i = 0; i < n; i++) await undo(qc)
  }
  const redoTo = async (j: number) => {
    const n = redoStack.length - j
    for (let i = 0; i < n; i++) await redo(qc)
  }

  const visibleRedo = redoStack
    .map((e, j) => ({ e, j }))
    .filter(({ e }) => !photoOnly || matchesPhoto(e, photoId))
  const visibleUndo = [...undoStack]
    .map((e, k) => ({ e, k }))
    .reverse()
    .filter(({ e }) => !photoOnly || matchesPhoto(e, photoId))

  return (
    <ul className="min-h-0 flex-1 overflow-y-auto p-1">
      {visibleRedo.map(({ e, j }) => (
        <li key={`r${j}`}>
          <button className="flex w-full items-center gap-2 rounded px-2 py-1 text-left text-xs text-faint hover:bg-panel" onClick={() => void redoTo(j)}>
            {e.edits ? <Pencil size={11} /> : <span className="w-[11px]" />}
            <span className="flex-1 truncate italic">{e.label}</span>
          </button>
        </li>
      ))}
      {visibleUndo.length === 0 && visibleRedo.length === 0 && <li className="px-2 py-3 text-center text-xs text-muted">{t('edit.historyEmpty')}</li>}
      {visibleUndo.map(({ e, k }, i) => {
        const current = i === 0 && k === undoStack.length - 1
        return (
          <li key={`u${k}`}>
            <button
              className={`flex w-full items-center gap-2 rounded px-2 py-1 text-left text-xs hover:bg-panel ${current ? 'bg-accent/15 font-medium' : ''}`}
              onClick={() => void revertTo(k)}
              aria-current={current}
              data-testid="history-item"
            >
              {e.edits ? <Pencil size={11} className="text-accent-text" /> : <span className="w-[11px]" />}
              <span className="flex-1 truncate">{e.label}</span>
            </button>
          </li>
        )
      })}
    </ul>
  )
}

/**
 * Desktop history panel. Escape closes it through the edit shortcuts (`edit.close`, see useEditShortcuts); it is a
 * side panel, not a popover, so it takes no focus and stays open while the user works.
 */
export function HistoryPanel() {
  const { t } = useTranslation()
  const close = useEdit((s) => s.setHistoryOpen)
  const [photoOnly, setPhotoOnly] = useState(true)
  return (
    <div className="anim-pop absolute top-2 right-[328px] z-(--z-sticky) flex max-h-[70%] w-72 flex-col rounded-card border border-line bg-elevated shadow-[var(--shadow)]" role="region" aria-label={t('edit.history')} data-testid="history-panel">
      <div className="flex items-center gap-1.5 border-b border-line px-3 py-2">
        <span className="flex-1 font-semibold">{t('edit.history')}</span>
        <div className="flex rounded-control border border-line p-0.5 text-[11px]" role="group">
          <button
            type="button"
            className={`rounded px-1.5 py-0.5 ${photoOnly ? 'bg-accent text-accent-fg' : 'text-muted hover:text-fg'}`}
            onClick={() => setPhotoOnly(true)}
            data-testid="history-filter-photo"
          >
            {t('edit.historyThisPhoto')}
          </button>
          <button
            type="button"
            className={`rounded px-1.5 py-0.5 ${!photoOnly ? 'bg-accent text-accent-fg' : 'text-muted hover:text-fg'}`}
            onClick={() => setPhotoOnly(false)}
            data-testid="history-filter-all"
          >
            {t('edit.historyAll')}
          </button>
        </div>
        <button className="btn btn-ghost btn-icon !h-6 !w-6" aria-label={t('common.close')} onClick={() => close(false)}>
          <X size={14} />
        </button>
      </div>
      <HistoryList photoOnly={photoOnly} />
    </div>
  )
}
