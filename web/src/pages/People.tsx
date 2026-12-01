import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, ChevronLeft, Download, Eye, EyeOff, LayoutGrid, Loader2, Merge, Pencil, ScanFace, Sparkles, Star, Trophy, Users, X } from 'lucide-react'
import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, Navigate, useNavigate, useParams } from 'react-router-dom'
import { api, faceCropUrl, fetchAllPhotos, thumbUrl } from '@/api/client'
import { useMe, usePeople, usePeopleMergeSuggestions, useSession } from '@/api/queries'
import type { Person } from '@/api/types'
import { ExportDialog } from '@/components/ExportDialog'
import { FaceSearchDialog } from '@/components/FaceSearchDialog'
import { Modal } from '@/components/Modal'
import { HeaderControls } from '@/components/HeaderControls'
import { personLabel } from '@/lib/ai'
import { can } from '@/lib/auth'
import { buildBestSections, sectionsToFolders } from '@/lib/bestN'
import { qk } from '@/lib/cache'
import { applyProfilesToPhotos } from '@/lib/editActions'
import { useHistory } from '@/lib/history'
import { mergePeopleEntry, personPatchEntry, refreshPeople, type MergedPersonSnapshot } from '@/lib/structureUndo'
import { DEFAULT_PERSON_FILTER } from '@/lib/filter'
import { useToasts } from '@/stores/toasts'
import { useUi } from '@/stores/ui'
import { errorText } from '@/lib/errors'

function NameField({ person, onSave }: { person: Person; onSave: (name: string | null) => void }) {
  const { t } = useTranslation()
  const [editing, setEditing] = useState(false)
  const [value, setValue] = useState('')
  const commit = () => {
    setEditing(false)
    const v = value.trim()
    if ((v || null) !== person.name) onSave(v || null)
  }
  if (editing) {
    return (
      <input
        autoFocus
        className="field w-full"
        value={value}
        placeholder={t('face.namePlaceholder')}
        aria-label={t('people.rename')}
        onChange={(e) => setValue(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === 'Enter') commit()
          if (e.key === 'Escape') setEditing(false)
        }}
        data-testid="person-name-input"
      />
    )
  }
  return (
    <button
      className="group/name flex w-full items-center gap-1 rounded px-1 text-left hover:bg-panel"
      title={t('people.rename')}
      onClick={() => {
        setValue(person.name ?? '')
        setEditing(true)
      }}
      data-testid="person-name"
    >
      <span className={`truncate font-medium ${person.name ? '' : 'text-muted italic'}`}>{personLabel(person, t('person.unnamed'))}</span>
      <Pencil size={12} className="shrink-0 text-faint opacity-0 group-hover/name:opacity-100 [@media(hover:none)]:opacity-100" />
    </button>
  )
}

/** People page (doc 04 3.6): face cards with inline rename, multi-select merge, hide, click to filter the library. */
/** Guests never see people / face data (docs/api-contract-m6.md B). */
export function People() {
  const { sessionId } = useParams()
  const me = useMe()
  if (me.data && !can(me.data.role, 'people')) return <Navigate to={`/s/${sessionId}`} replace />
  return <PeopleInner />
}

function PeopleInner() {
  const { sessionId: raw } = useParams()
  const sessionId = Number(raw)
  const { t, i18n } = useTranslation()
  const qc = useQueryClient()
  const navigate = useNavigate()
  const session = useSession(sessionId)
  const people = usePeople(sessionId)
  const suggestionsQ = usePeopleMergeSuggestions(sessionId)
  const [selected, setSelected] = useState<ReadonlySet<number>>(new Set())
  const [showHidden, setShowHidden] = useState(false)
  const [mergeOpen, setMergeOpen] = useState(false)
  const [into, setInto] = useState<number | null>(null)
  const [dismissedPairs, setDismissedPairs] = useState<ReadonlySet<string>>(() => new Set())
  const [mergingPair, setMergingPair] = useState<string | null>(null)
  const [view, setView] = useState<'cards' | 'best'>('cards')
  const [bestN, setBestN] = useState(3)
  const [exportFolders, setExportFolders] = useState<Record<string, number[]> | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const push = useToasts((s) => s.push)

  const list = useMemo(() => (people.data ?? []).filter((p) => showHidden || !p.hidden), [people.data, showHidden])
  const hiddenCount = (people.data ?? []).filter((p) => p.hidden).length
  const chosen = list.filter((p) => selected.has(p.id))

  const pairKey = (a: number, b: number) => `${Math.min(a, b)}:${Math.max(a, b)}`
  const visibleSuggestions = useMemo(() => {
    const byId = new Map((people.data ?? []).map((p) => [p.id, p]))
    const seen = new Set<string>()
    const out: Array<{ key: string; a: Person; b: Person; similarity: number }> = []
    for (const s of suggestionsQ.data ?? []) {
      const a = byId.get(s.person_a)
      const b = byId.get(s.person_b)
      if (!a || !b || a.id === b.id) continue
      if (!showHidden && (a.hidden || b.hidden)) continue
      const key = pairKey(a.id, b.id)
      if (dismissedPairs.has(key) || seen.has(key)) continue
      seen.add(key)
      out.push({ key, a, b, similarity: s.similarity })
    }
    return out
  }, [people.data, suggestionsQ.data, dismissedPairs, showHidden])

  // "Best N per person" works on the selection, or on everyone shown when nothing is selected.
  const bestIds = useMemo(() => (chosen.length ? chosen : list).map((p) => p.id), [chosen, list])
  const best = useQuery({
    queryKey: qk.best(sessionId, bestIds, bestN),
    queryFn: () => api.bestPeople(sessionId, bestIds, bestN),
    enabled: view === 'best' && bestIds.length > 0,
    staleTime: 30_000,
  })
  const sections = useMemo(() => buildBestSections(list, best.data, bestIds, bestN), [list, best.data, bestIds, bestN])

  const refresh = () => void qc.invalidateQueries({ queryKey: qk.peopleAll })
  const fail = (err: unknown) => push('error', errorText(err))

  const patch = async (p: Person, body: { name?: string | null; hidden?: boolean }) => {
    // optimistic
    qc.setQueryData<{ people: Person[] }>(qk.people(sessionId), (old) =>
      old ? { people: old.people.map((x) => (x.id === p.id ? { ...x, ...body } : x)) } : old,
    )
    try {
      await api.patchPerson(p.id, body)
      refresh()
      const before: { name?: string | null; hidden?: boolean } = {}
      if ('name' in body) before.name = p.name
      if (body.hidden !== undefined) before.hidden = p.hidden
      const label = 'name' in body ? t('history.renamePerson') : body.hidden ? t('history.hidePerson') : t('history.unhidePerson')
      useHistory.getState().push(personPatchEntry({ label, api, personId: p.id, before, next: body, after: () => refreshPeople(qc) }))
    } catch (err) {
      fail(err)
      refresh()
    }
  }

  const openLibrary = (p: Person) => {
    useUi.getState().openWithFilter({ person: { ...DEFAULT_PERSON_FILTER, include: [p.id] } })
    navigate(`/s/${sessionId}`)
  }

  /** "View photos together": library filtered with persons AND. */
  const openTogether = () => {
    useUi.getState().openWithFilter({ person: { ...DEFAULT_PERSON_FILTER, include: chosen.map((p) => p.id), mode: 'all' } })
    navigate(`/s/${sessionId}`)
  }

  /** Export by person: best N of every chosen person into a sub-folder named after them. */
  const exportByPerson = async () => {
    setBusy('export')
    try {
      const ids = bestIds
      const resp = await qc.fetchQuery({ queryKey: qk.best(sessionId, ids, bestN), queryFn: () => api.bestPeople(sessionId, ids, bestN), staleTime: 30_000 })
      const folders = sectionsToFolders(buildBestSections(list, resp, ids, bestN))
      if (Object.keys(folders).length === 0) push('info', t('best.empty'), 2500)
      else setExportFolders(folders)
    } catch (err) {
      fail(err)
    } finally {
      setBusy(null)
    }
  }

  /** Apply the saved beauty profiles of the chosen people to every photo they appear in. */
  const applyProfiles = async () => {
    setBusy('profiles')
    try {
      const all = await fetchAllPhotos({ session_id: sessionId, persons: chosen.map((p) => p.id), person_mode: 'any', include_background: true })
      const ids = all.photos.map((p) => p.id)
      const n = await applyProfilesToPhotos(qc, ids, t('history.applyProfiles', { n: ids.length }))
      push(n > 0 ? 'success' : 'info', n > 0 ? t('beauty.profilesApplied', { n }) : t('beauty.profilesNone'), 3000)
    } catch (err) {
      fail(err)
    } finally {
      setBusy(null)
    }
  }

  const toggle = (id: number) =>
    setSelected((s) => {
      const n = new Set(s)
      if (n.has(id)) n.delete(id)
      else n.add(id)
      return n
    })

  const startMerge = () => {
    setInto([...chosen].sort((a, b) => b.photo_count - a.photo_count)[0]?.id ?? null)
    setMergeOpen(true)
  }

  const mergeTargets = async (targets: Person[], targetId: number): Promise<boolean> => {
    const merging = targets.filter((p) => p.id !== targetId)
    if (merging.length === 0) return false
    // Snapshot the people that are about to disappear so the merge can be undone (no entry if the faces cannot be read).
    const merged: MergedPersonSnapshot[] | null = await Promise.all(
      merging.map(async (p) => ({ id: p.id, name: p.name, hidden: p.hidden, faceIds: (await api.personFaces(p.id)).face_ids })),
    ).catch(() => null)
    try {
      await api.mergePeople(targets.map((p) => p.id), targetId)
      if (merged) {
        const intoNameBefore = targets.find((p) => p.id === targetId)?.name ?? null
        useHistory.getState().push(mergePeopleEntry({ label: t('history.mergePeople', { n: targets.length }), api, into: targetId, intoNameBefore, merged, after: () => refreshPeople(qc) }))
      }
      setSelected((prev) => {
        const next = new Set(prev)
        for (const p of merging) next.delete(p.id)
        return next
      })
      refresh()
      push('success', t('people.merged', { n: targets.length }), 2500)
      return true
    } catch (err) {
      fail(err)
      return false
    }
  }

  const doMerge = async () => {
    if (into === null) return
    setMergeOpen(false)
    if (await mergeTargets(chosen, into)) setSelected(new Set())
  }

  const acceptSuggestion = async (key: string, a: Person, b: Person) => {
    setMergingPair(key)
    try {
      // Prefer keeping a named person; otherwise keep the one with more photos.
      const target = a.name && !b.name ? a : !a.name && b.name ? b : b.photo_count > a.photo_count ? b : a
      if (await mergeTargets([a, b], target.id)) {
        setDismissedPairs((prev) => new Set(prev).add(key))
      }
    } finally {
      setMergingPair(null)
    }
  }

  const dismissSuggestion = (key: string) => setDismissedPairs((prev) => new Set(prev).add(key))

  return (
    <div className="flex h-full flex-col" data-testid="people-page">
      <header className="flex h-12 shrink-0 items-center gap-3 border-b border-line px-3">
        <Link to={`/s/${sessionId}`} className="btn btn-ghost" aria-label={session.data?.title ? `${t('common.back')}: ${session.data.title}` : t('common.back')}>
          <ChevronLeft size={16} />
          <span className="hidden max-w-48 truncate font-semibold sm:inline">{session.data?.title ?? '…'}</span>
        </Link>
        <h1 className="flex items-center gap-2 text-base font-semibold">
          <Users size={16} />
          {t('people.title')}
        </h1>
        <span className="tnum text-muted">{t('people.count', { n: list.length })}</span>
        <div className="ml-auto flex items-center gap-2">
          {hiddenCount > 0 && (
            <button className="btn" aria-pressed={showHidden} onClick={() => setShowHidden((v) => !v)}>
              {showHidden ? <Eye size={14} /> : <EyeOff size={14} />}
              {t('people.showHidden', { n: hiddenCount })}
            </button>
          )}
          <button className="btn" onClick={() => useUi.getState().setFaceSearchOpen(true)} data-testid="people-face-search">
            <span aria-hidden>📷</span> {t('faceSearch.button')}
          </button>
          <button className="btn btn-primary" disabled={chosen.length < 2} onClick={startMerge} data-testid="people-merge">
            <Merge size={14} />
            {t('people.merge', { n: chosen.length })}
          </button>
          <HeaderControls />
        </div>
      </header>

      <section className="flex shrink-0 flex-wrap items-center gap-2 border-b border-line px-3 py-1.5" aria-label={t('people.title')} data-testid="people-toolbar">
        <div className="flex rounded-control border border-line p-0.5" role="group" aria-label={t('people.view')}>
          {(['cards', 'best'] as const).map((v) => (
            <button
              key={v}
              aria-pressed={view === v}
              className={`flex h-6 items-center [@media(pointer:coarse)]:h-11 gap-1.5 rounded px-2 transition-colors ${view === v ? 'bg-accent text-accent-fg' : 'text-muted hover:text-fg'}`}
              onClick={() => setView(v)}
              data-testid={`people-view-${v}`}
            >
              {v === 'cards' ? <LayoutGrid size={13} /> : <Trophy size={13} />}
              {t(`people.view_${v}`)}
            </button>
          ))}
        </div>
        <label className="flex items-center gap-1.5">
          <span className="text-muted">{t('best.perPerson')}</span>
          <select className="field !px-1.5" value={bestN} onChange={(e) => setBestN(Number(e.target.value))} aria-label={t('best.count')} data-testid="best-n">
            {[1, 3, 5, 10].map((n) => (
              <option key={n} value={n}>
                {t('best.n', { n })}
              </option>
            ))}
          </select>
        </label>
        <span className="mx-1 h-4 border-l border-line" />
        <span className="tnum text-muted" data-testid="people-selected">
          {t('people.selected', { n: chosen.length })}
        </span>
        <button className="btn" disabled={chosen.length < 2} onClick={openTogether} title={chosen.length < 2 ? t('people.togetherNeedsTwo') : undefined} data-testid="people-together">
          <Users size={13} />
          {t('people.together')}
        </button>
        <button className="btn" disabled={busy !== null || list.length === 0} onClick={() => void exportByPerson()} data-testid="people-export">
          {busy === 'export' ? <Loader2 size={13} className="animate-spin" /> : <Download size={13} />}
          {t('people.exportByPerson')}
        </button>
        <button className="btn" disabled={busy !== null || chosen.length === 0} onClick={() => void applyProfiles()} data-testid="people-apply-profiles">
          {busy === 'profiles' ? <Loader2 size={13} className="animate-spin" /> : <ScanFace size={13} />}
          {t('beauty.applyProfilesToSelectedPeople')}
        </button>
      </section>

      <main className="min-h-0 flex-1 overflow-y-auto p-4">
        {!people.isPending && !people.isError && list.length > 0 && visibleSuggestions.length > 0 && (
          <section
            className="mb-4 rounded-card border border-ai/35 bg-ai/10 px-3 py-2.5"
            aria-label={t('people.mergeSuggestionsTitle', { n: visibleSuggestions.length })}
            data-testid="merge-suggestions-banner"
          >
            <div className="mb-2 flex items-center gap-1.5 text-xs font-semibold text-ai">
              <Sparkles size={14} aria-hidden="true" />
              <span>{t('people.mergeSuggestionsTitle', { n: visibleSuggestions.length })}</span>
            </div>
            <div className="flex flex-wrap gap-2">
              {visibleSuggestions.map(({ key, a, b, similarity }) => {
                const isBusy = mergingPair === key
                const pct = Math.round(similarity * 100)
                return (
                  <div
                    key={key}
                    className="flex flex-wrap items-center gap-2 rounded-control border border-line bg-panel px-2.5 py-1.5"
                    data-testid="merge-suggestion-item"
                  >
                    <div className="flex items-center gap-1.5">
                      <img src={faceCropUrl(a.cover_face_id, 128)} alt="" className="h-7 w-7 rounded-full object-cover" draggable={false} />
                      <span className="max-w-24 truncate text-xs font-medium text-fg">{personLabel(a, t('person.unnamed'))}</span>
                    </div>
                    <span className="tnum rounded-full border border-ai/30 bg-ai/10 px-1.5 py-0.5 text-[11px] font-medium text-ai" title={t('people.mergeSuggestionSim', { pct })}>
                      {pct}%
                    </span>
                    <div className="flex items-center gap-1.5">
                      <img src={faceCropUrl(b.cover_face_id, 128)} alt="" className="h-7 w-7 rounded-full object-cover" draggable={false} />
                      <span className="max-w-24 truncate text-xs font-medium text-fg">{personLabel(b, t('person.unnamed'))}</span>
                    </div>
                    <div className="flex items-center gap-1 pl-1">
                      <button
                        type="button"
                        className="btn btn-primary !h-7 px-2 text-xs"
                        disabled={mergingPair !== null}
                        onClick={() => void acceptSuggestion(key, a, b)}
                        data-testid="merge-suggestion-accept"
                      >
                        {isBusy ? <Loader2 size={12} className="animate-spin" /> : <Merge size={12} />}
                        {t('people.mergeSuggestionAccept')}
                      </button>
                      <button
                        type="button"
                        className="btn btn-ghost !h-7 px-2 text-xs text-muted"
                        disabled={isBusy}
                        onClick={() => dismissSuggestion(key)}
                        aria-label={`${t('people.mergeSuggestionDismiss')}: ${personLabel(a, t('person.unnamed'))} & ${personLabel(b, t('person.unnamed'))}`}
                        data-testid="merge-suggestion-dismiss"
                      >
                        <X size={12} />
                        {t('people.mergeSuggestionDismiss')}
                      </button>
                    </div>
                  </div>
                )
              })}
            </div>
          </section>
        )}
        {people.isPending ? (
          <div className="flex h-full items-center justify-center gap-2 text-muted">
            <Loader2 className="animate-spin" size={18} />
            {t('library.loading')}
          </div>
        ) : people.isError ? (
          <div className="flex h-full flex-col items-center justify-center gap-3 text-danger">
            {errorText(people.error)}
            <button className="btn" onClick={() => void people.refetch()}>
              {t('common.retry')}
            </button>
          </div>
        ) : list.length === 0 ? (
          <div className="flex h-full flex-col items-center justify-center gap-3 text-center text-muted" data-testid="people-empty">
            <Users size={36} className="text-faint" />
            <div>{t('people.empty')}</div>
            <Link to={`/s/${sessionId}`} className="btn">
              {t('people.goAnalyze')}
            </Link>
          </div>
        ) : view === 'best' ? (
          <div className="flex flex-col gap-6" data-testid="best-view">
            {best.isPending && (
              <div className="flex items-center justify-center gap-2 py-10 text-muted">
                <Loader2 className="animate-spin" size={18} />
                {t('library.loading')}
              </div>
            )}
            {best.isError && <div className="text-danger">{errorText(best.error)}</div>}
            {best.isSuccess && sections.length === 0 && <div className="py-10 text-center text-muted">{t('best.empty')}</div>}
            {sections.map((sec) => (
              <section key={sec.person.id} data-testid="best-section" aria-label={sec.person.name ?? String(sec.person.id)}>
                <div className="mb-2 flex items-center gap-3">
                  <img src={faceCropUrl(sec.person.cover_face_id, 128)} alt="" className="h-9 w-9 rounded-full object-cover" draggable={false} />
                  <div className="min-w-0">
                    <div className="truncate font-medium">{personLabel(sec.person, t('person.unnamed'))}</div>
                    <div className="tnum text-xs text-muted">{t('best.shown', { n: sec.photos.length, total: sec.person.photo_count })}</div>
                  </div>
                  <button className="btn btn-ghost ml-auto" onClick={() => openLibrary(sec.person)}>
                    {t('people.openLibrary')}
                  </button>
                </div>
                <div className="grid gap-2" style={{ gridTemplateColumns: 'repeat(auto-fill, minmax(140px, 1fr))' }}>
                  {sec.photos.map((ph, i) => (
                    <Link
                      key={ph.photoId}
                      to={`/s/${sessionId}/edit/${ph.photoId}`}
                      className="group relative block aspect-[4/3] overflow-hidden rounded-control border border-line bg-bg"
                      title={t('best.open')}
                      data-testid="best-photo"
                    >
                      <img src={thumbUrl({ id: ph.photoId, thumb_version: 'b' }, 256)} alt="" className="h-full w-full object-cover transition-transform group-hover:scale-105" loading="lazy" draggable={false} />
                      <span className="tnum absolute bottom-1 left-1 flex items-center gap-0.5 rounded bg-black/65 px-1 text-[11px] leading-4 text-white">
                        {i === 0 && <Star size={10} className="text-accent" fill="currentColor" />}
                        {Math.round(ph.score * 100)}
                      </span>
                    </Link>
                  ))}
                </div>
              </section>
            ))}
          </div>
        ) : (
          <div className="grid gap-4" style={{ gridTemplateColumns: 'repeat(auto-fill, minmax(150px, 1fr))' }} data-testid="people-grid">
            {list.map((p) => {
              const on = selected.has(p.id)
              return (
                <div
                  key={p.id}
                  className="group relative flex flex-col gap-2 rounded-card border bg-panel p-2"
                  style={{ borderColor: on ? 'var(--accent)' : 'var(--line)', opacity: p.hidden ? 0.55 : 1 }}
                  data-testid="person-card"
                >
                  <button className="relative block aspect-square w-full overflow-hidden rounded-control bg-bg" onClick={() => openLibrary(p)} title={t('people.openLibrary')} aria-label={`${t('people.openLibrary')}: ${p.name ?? p.id}`}>
                    <img src={faceCropUrl(p.cover_face_id, 256)} alt="" className="h-full w-full object-cover transition-transform group-hover:scale-105" draggable={false} />
                  </button>
                  <button
                    className="absolute top-3 left-3 flex h-6 w-6 items-center justify-center rounded border before:absolute before:-inset-1 before:content-[''] [@media(pointer:coarse)]:before:-inset-3  border-white/60 bg-black/55 text-white"
                    style={{ background: on ? 'var(--accent)' : undefined, color: on ? 'var(--accent-fg)' : undefined }}
                    aria-pressed={on}
                    aria-label={t('people.select')}
                    onClick={() => toggle(p.id)}
                    data-testid="person-select"
                  >
                    {on && <Check size={13} strokeWidth={3} />}
                  </button>
                  <button
                    className="btn btn-icon absolute top-3 right-3 !h-6 !w-6 [@media(pointer:coarse)]:before:absolute [@media(pointer:coarse)]:before:-inset-2.5 [@media(pointer:coarse)]:before:content-[''] bg-black/55 opacity-0 backdrop-blur group-hover:opacity-100 focus-visible:opacity-100 [@media(hover:none)]:opacity-100"
                    onClick={() => void patch(p, { hidden: !p.hidden })}
                    aria-label={p.hidden ? t('people.unhide') : t('people.hide')}
                    title={p.hidden ? t('people.unhide') : t('people.hide')}
                    data-testid="person-hide"
                  >
                    {p.hidden ? <Eye size={13} /> : <EyeOff size={13} />}
                  </button>
                  <NameField person={p} onSave={(name) => void patch(p, { name })} />
                  <div className="tnum px-1 text-xs text-muted">{t('home.photoCount', { n: p.photo_count.toLocaleString(i18n.language) })}</div>
                </div>
              )
            })}
          </div>
        )}
      </main>

      <FaceSearchDialog sessionId={sessionId} />
      <ExportDialog open={exportFolders !== null} onOpenChange={(o) => !o && setExportFolders(null)} selectedIds={[]} allIds={[]} folders={exportFolders ?? undefined} />
      <Modal
        open={mergeOpen}
        onOpenChange={setMergeOpen}
        title={t('people.mergeTitle')}
        description={t('people.mergeDesc')}
        width="max-w-md"
        footer={
          <>
            <button className="btn" onClick={() => setMergeOpen(false)}>
              {t('common.cancel')}
            </button>
            <button className="btn btn-primary" onClick={() => void doMerge()} data-testid="people-merge-confirm">
              {t('people.mergeConfirm')}
            </button>
          </>
        }
      >
        <div className="flex flex-col gap-1.5" role="radiogroup" aria-label={t('people.mergeInto')}>
          {chosen.map((p) => (
            <label key={p.id} className="flex cursor-pointer items-center gap-3 rounded-control border border-line p-2" style={{ borderColor: into === p.id ? 'var(--accent)' : undefined }}>
              <input type="radio" name="merge-into" checked={into === p.id} onChange={() => setInto(p.id)} />
              <img src={faceCropUrl(p.cover_face_id, 128)} alt="" className="h-9 w-9 rounded-full object-cover" />
              <span className="flex-1 truncate">{personLabel(p, t('person.unnamed'))}</span>
              <span className="tnum text-xs text-muted">{p.photo_count}</span>
            </label>
          ))}
        </div>
      </Modal>
    </div>
  )
}
