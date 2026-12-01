import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, Download, Flag as FlagIcon, Loader2, RefreshCw, Sparkles, Star } from 'lucide-react'
import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { api, fetchAllPhotos, thumbUrl, thumbUrlById } from '@/api/client'
import type { Photo } from '@/api/types'
import { editPhotos, guestBlocked } from '@/lib/actions'
import { canNow } from '@/lib/auth'
import { qk } from '@/lib/cache'
import { errorText } from '@/lib/errors'
import { buildPhotosQuery, DEFAULT_FILTER } from '@/lib/filter'
import { useToasts } from '@/stores/toasts'
import { ExportDialog } from './ExportDialog'
import { Modal } from './Modal'

const STORY_COUNTS = [9, 18, 24] as const

interface Props {
  open: boolean
  onOpenChange: (open: boolean) => void
  sessionId: number
}

/** AI story cull dialog: pick a balanced highlight set (9 / 18 / 24), pick all (P), or export directly. */
export function StoryCullDialog({ open, onOpenChange, sessionId }: Props) {
  const { t } = useTranslation()
  const qc = useQueryClient()
  const [count, setCount] = useState<(typeof STORY_COUNTS)[number]>(9)
  const [picking, setPicking] = useState(false)
  const [exportOpen, setExportOpen] = useState(false)

  const storyQ = useQuery({
    queryKey: ['storyCull', sessionId, count],
    queryFn: () => api.storyCull(sessionId, count),
    enabled: open && sessionId > 0,
    staleTime: 60_000,
  })

  // Load the session's full photo list so thumbnails, file names, flags, and undo snapshots are always available.
  const allQuery = useMemo(() => buildPhotosQuery(sessionId, DEFAULT_FILTER), [sessionId])
  const allPhotosQ = useQuery({
    queryKey: qk.photos(sessionId, allQuery),
    queryFn: ({ signal }) => fetchAllPhotos(allQuery, signal),
    enabled: open && sessionId > 0,
    staleTime: 30_000,
  })

  const photoMap = useMemo(() => {
    const map = new Map<number, Photo>()
    for (const p of allPhotosQ.data?.photos ?? []) map.set(p.id, p)
    return map
  }, [allPhotosQ.data])

  const photoIds = useMemo(() => storyQ.data?.photo_ids ?? [], [storyQ.data])
  const storyPhotos = useMemo(
    () => photoIds.map((id) => photoMap.get(id)).filter((p): p is Photo => p !== undefined),
    [photoIds, photoMap],
  )
  const allPicked = photoIds.length > 0 && storyPhotos.length === photoIds.length && storyPhotos.every((p) => p.flag === 1)
  const canRate = canNow('rate')

  const pickAll = async () => {
    if (!photoIds.length || picking) return
    if (guestBlocked()) return
    setPicking(true)
    try {
      await editPhotos(qc, photoIds, { flag: 1 }, t('history.storyCullPick'))
      useToasts.getState().push('success', t('storyCull.pickedToast', { n: photoIds.length }), 2400)
    } finally {
      setPicking(false)
    }
  }

  return (
    <>
      <Modal
        open={open}
        onOpenChange={onOpenChange}
        title={t('storyCull.title')}
        description={t('storyCull.desc')}
        width="max-w-2xl"
        footer={
          <>
            <button type="button" className="btn" onClick={() => onOpenChange(false)}>
              {t('common.close')}
            </button>
            {canRate && (
              <button
                type="button"
                className="btn"
                disabled={photoIds.length === 0 || picking || storyQ.isFetching || allPicked}
                onClick={() => void pickAll()}
                data-testid="story-cull-pick-all"
              >
                {picking ? <Loader2 size={14} className="animate-spin" /> : allPicked ? <Check size={14} className="text-success" /> : <FlagIcon size={14} className="text-success" />}
                {allPicked ? t('storyCull.alreadyPicked') : t('storyCull.pickAll')}
              </button>
            )}
            <button
              type="button"
              className="btn btn-primary"
              disabled={photoIds.length === 0 || storyQ.isFetching}
              onClick={() => setExportOpen(true)}
              data-testid="story-cull-export"
            >
              <Download size={14} />
              {t('storyCull.exportNow')}
            </button>
          </>
        }
      >
        <div className="flex flex-col gap-3" data-testid="story-cull-dialog">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-1.5" role="group" aria-label={t('storyCull.countLabel')}>
              <span className="text-xs text-muted">{t('storyCull.countLabel')}</span>
              {STORY_COUNTS.map((n) => (
                <button
                  key={n}
                  type="button"
                  className="chip tnum"
                  aria-pressed={count === n}
                  onClick={() => setCount(n)}
                  data-testid={`story-cull-count-${n}`}
                >
                  {t('storyCull.countOption', { n })}
                </button>
              ))}
            </div>
            <button
              type="button"
              className="btn !h-7 px-2 text-xs"
              disabled={storyQ.isFetching}
              onClick={() => void storyQ.refetch()}
              data-testid="story-cull-regenerate"
            >
              {storyQ.isFetching ? <Loader2 size={12} className="animate-spin" /> : <RefreshCw size={12} />}
              {t('storyCull.regenerate')}
            </button>
          </div>

          {storyQ.data && !storyQ.isFetching && (
            <div className="flex items-center gap-2 rounded-control border border-ai/35 bg-ai/10 px-3 py-2 text-xs text-fg" data-testid="story-cull-summary">
              <Sparkles size={14} className="shrink-0 text-ai" aria-hidden="true" />
              <span className="font-medium">
                {t('storyCull.summary', {
                  count: storyQ.data.photo_ids.length,
                  scenes: storyQ.data.covered_scenes,
                  people: storyQ.data.covered_people,
                })}
              </span>
            </div>
          )}

          {storyQ.isPending || storyQ.isFetching ? (
            <div className="flex h-52 items-center justify-center gap-2 text-muted" data-testid="story-cull-loading">
              <Loader2 size={18} className="animate-spin text-ai" />
              {t('storyCull.loading')}
            </div>
          ) : storyQ.isError ? (
            <div className="py-10 text-center text-sm text-danger">{errorText(storyQ.error)}</div>
          ) : photoIds.length === 0 ? (
            <div className="py-10 text-center text-sm text-muted" data-testid="story-cull-empty">
              {t('storyCull.empty')}
            </div>
          ) : (
            <div className="grid max-h-[44vh] grid-cols-3 gap-2 overflow-y-auto pr-1 sm:grid-cols-4 md:grid-cols-5" data-testid="story-cull-grid">
              {photoIds.map((id, idx) => {
                const photo = photoMap.get(id)
                const src = photo ? thumbUrl(photo, 256) : thumbUrlById(id, 256)
                return (
                  <div
                    key={id}
                    className="relative aspect-square overflow-hidden rounded-control border border-line bg-bg"
                    title={photo?.file_name}
                    data-testid="story-cull-item"
                    data-photo={id}
                  >
                    <img src={src} alt={photo?.file_name ?? ''} loading="lazy" draggable={false} className="h-full w-full object-cover" />
                    <span className="tnum pointer-events-none absolute bottom-1 left-1 rounded bg-black/70 px-1 text-[10px] leading-4 text-white">
                      #{idx + 1}
                    </span>
                    {photo?.flag === 1 && (
                      <span className="pointer-events-none absolute top-1 left-1 rounded bg-black/65 p-0.5 text-media-success" aria-label={t('flag.picked')}>
                        <FlagIcon size={11} fill="currentColor" />
                      </span>
                    )}
                    {photo?.ai_rating != null && (
                      <span className="tnum pointer-events-none absolute top-1 right-1 inline-flex items-center gap-0.5 rounded bg-black/75 px-1 text-[10px] leading-4 text-media-ai">
                        <Star size={9} fill="currentColor" />
                        {photo.ai_rating.toFixed(1)}
                      </span>
                    )}
                  </div>
                )
              })}
            </div>
          )}
        </div>
      </Modal>
      <ExportDialog
        open={exportOpen}
        onOpenChange={setExportOpen}
        selectedIds={photoIds}
        allIds={photoIds}
        photos={storyPhotos}
      />
    </>
  )
}
