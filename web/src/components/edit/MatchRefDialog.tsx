import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, Loader2, Palette, Search } from 'lucide-react'
import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { fetchAllPhotos, thumbUrl } from '@/api/client'
import type { Photo } from '@/api/types'
import { qk } from '@/lib/cache'
import { matchReferenceApply } from '@/lib/editActions'
import { errorText } from '@/lib/errors'
import { buildPhotosQuery, DEFAULT_FILTER } from '@/lib/filter'
import { useToasts } from '@/stores/toasts'
import { Modal } from '../Modal'

interface Props {
  open: boolean
  onOpenChange: (open: boolean) => void
  sessionId: number
  photoId: number
}

/** Modal to pick a reference photo from the session and transfer its color/tone style ("Style DNA"). */
export function MatchRefDialog({ open, onOpenChange, sessionId, photoId }: Props) {
  const { t } = useTranslation()
  const qc = useQueryClient()
  const [selectedId, setSelectedId] = useState<number | null>(null)
  const [strength, setStrength] = useState(100)
  const [query, setQuery] = useState('')
  const [applying, setApplying] = useState(false)

  const listQuery = useMemo(() => buildPhotosQuery(sessionId, DEFAULT_FILTER), [sessionId])
  const photosQ = useQuery({
    queryKey: qk.photos(sessionId, listQuery),
    queryFn: ({ signal }) => fetchAllPhotos(listQuery, signal),
    enabled: open && sessionId > 0,
    staleTime: 30_000,
  })

  const candidates = useMemo(() => {
    const q = query.trim().toLowerCase()
    return (photosQ.data?.photos ?? []).filter((p) => {
      if (p.id === photoId) return false
      if (!q) return true
      return p.file_name.toLowerCase().includes(q)
    })
  }, [photosQ.data, photoId, query])

  const selectedPhoto: Photo | undefined = useMemo(
    () => (photosQ.data?.photos ?? []).find((p) => p.id === selectedId),
    [photosQ.data, selectedId],
  )

  const apply = async () => {
    if (selectedId === null || applying) return
    setApplying(true)
    try {
      const name = selectedPhoto?.file_name ?? `#${selectedId}`
      const ok = await matchReferenceApply(qc, selectedId, strength / 100, t('history.matchRef', { name }))
      if (ok) {
        useToasts.getState().push('success', t('edit.matchRefApplied', { name }), 2400)
      }
      onOpenChange(false)
    } finally {
      setApplying(false)
    }
  }

  return (
    <Modal
      open={open}
      onOpenChange={onOpenChange}
      title={t('edit.matchRefTitle')}
      description={t('edit.matchRefDesc')}
      width="max-w-2xl"
      footer={
        <>
          <button type="button" className="btn" onClick={() => onOpenChange(false)} disabled={applying}>
            {t('common.cancel')}
          </button>
          <button
            type="button"
            className="btn btn-primary"
            disabled={selectedId === null || applying}
            onClick={() => void apply()}
            data-testid="match-ref-apply"
          >
            {applying ? <Loader2 size={14} className="animate-spin" /> : <Palette size={14} />}
            {t('edit.matchRefApply')}
          </button>
        </>
      }
    >
      <div className="flex flex-col gap-3" data-testid="match-ref-dialog">
        <div className="relative">
          <Search size={14} className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-muted" aria-hidden="true" />
          <input
            type="search"
            className="field w-full pl-8"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t('edit.matchRefSearch')}
            aria-label={t('edit.matchRefSearch')}
            data-testid="match-ref-search"
          />
        </div>

        {photosQ.isPending ? (
          <div className="flex h-48 items-center justify-center gap-2 text-muted">
            <Loader2 size={18} className="animate-spin" />
            {t('library.loading')}
          </div>
        ) : photosQ.isError ? (
          <div className="py-8 text-center text-sm text-danger">{errorText(photosQ.error)}</div>
        ) : candidates.length === 0 ? (
          <div className="py-10 text-center text-sm text-muted" data-testid="match-ref-empty">
            {t('edit.matchRefEmpty')}
          </div>
        ) : (
          <div className="grid max-h-[42vh] grid-cols-3 gap-2 overflow-y-auto pr-1 sm:grid-cols-4" data-testid="match-ref-grid">
            {candidates.map((p) => {
              const selected = p.id === selectedId
              return (
                <button
                  key={p.id}
                  type="button"
                  aria-pressed={selected}
                  aria-label={p.file_name}
                  title={p.file_name}
                  onClick={() => setSelectedId(p.id)}
                  data-testid="match-ref-item"
                  data-photo={p.id}
                  className={`group relative aspect-square overflow-hidden rounded-control border bg-bg text-left transition-all ${
                    selected ? 'border-accent ring-2 ring-accent' : 'border-line hover:border-faint'
                  }`}
                >
                  {p.thumb_ready ? (
                    <img
                      src={thumbUrl(p, 256)}
                      alt=""
                      loading="lazy"
                      draggable={false}
                      className="h-full w-full object-cover transition-transform group-hover:scale-105"
                    />
                  ) : (
                    <div className="skeleton h-full w-full" />
                  )}
                  {selected && (
                    <span className="absolute top-1.5 right-1.5 flex h-5 w-5 items-center justify-center rounded-full bg-accent text-accent-fg shadow">
                      <Check size={12} strokeWidth={3} />
                    </span>
                  )}
                  <span className="pointer-events-none absolute right-0 bottom-0 left-0 truncate bg-black/70 px-1.5 py-0.5 text-[11px] text-white">
                    {p.file_name}
                  </span>
                </button>
              )
            })}
          </div>
        )}

        <div className="flex items-center gap-3 rounded-control border border-line bg-bg px-3 py-2">
          <label htmlFor="match-ref-strength" className="shrink-0 text-xs font-medium text-muted">
            {t('edit.matchRefStrength')}
          </label>
          <input
            id="match-ref-strength"
            type="range"
            min={0}
            max={100}
            step={1}
            value={strength}
            onChange={(e) => setStrength(Number(e.target.value))}
            aria-label={t('edit.matchRefStrength')}
            className="lr-slider flex-1"
            data-testid="match-ref-strength"
          />
          <span className="tnum w-10 text-right text-xs font-semibold text-fg" data-testid="match-ref-strength-value">
            {strength}%
          </span>
        </div>
      </div>
    </Modal>
  )
}
