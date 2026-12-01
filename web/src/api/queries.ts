import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useMemo } from 'react'
import { queryToFilter } from '@/lib/collections'
import { buildPhotosQuery, type FilterState } from '@/lib/filter'
import { qk, type PhotosData } from '@/lib/cache'
import { isLive } from '@/lib/tasks'
import { withUnnamedNumbers } from '@/lib/people'
import { mergeSettings } from '@/lib/settingsForm'
import { useToasts } from '@/stores/toasts'
import type { OffsetsAction } from '@/lib/timeAlign'
import type { AnalysisProfile, DeviceOffsets, SearchMeta, Settings, SettingsPatch, TimelineQuery } from './types'
import { api, fetchAllPhotos, fetchSearchPhotos, timelineQueryString } from './client'
import { errorText } from '@/lib/errors'


/**
 * Read-only guests get 403 for people, faces, taste, settings, assistant, system, fs, xmp, cache, onboarding,
 * masks, models, besttake, analysis and tasks: those queries wait for `/auth/me` and never run for a guest.
 */
export function useNotGuest(): boolean {
  const me = useQuery({ queryKey: qk.me, queryFn: api.me, staleTime: 30_000, retry: false })
  return me.isSuccess && me.data.role !== 'guest'
}

export function useSessions() {
  return useQuery({ queryKey: qk.sessions, queryFn: api.sessions, select: (d) => d.sessions })
}

export function useSession(id: number) {
  return useQuery({
    queryKey: qk.session(id),
    queryFn: () => api.session(id),
    select: (d) => d.session,
  })
}

export function usePhotos(sessionId: number, filter: FilterState) {
  const query = useMemo(() => buildPhotosQuery(sessionId, filter), [sessionId, filter])
  return useQuery({
    queryKey: qk.photos(sessionId, query),
    // a natural-language search is ranked by the server first (best match first); everything else pages the list
    queryFn: ({ signal }): Promise<PhotosData & { search?: SearchMeta }> =>
      query.search ? fetchSearchPhotos(query, signal) : fetchAllPhotos(query, signal),
    placeholderData: keepPreviousData,
  })
}

/** All photos of one burst (group view), independent of the library filters. */
export function useBurstPhotos(sessionId: number, burstId: number | null) {
  return useQuery({
    queryKey: qk.photos(sessionId, { session_id: sessionId, burst_id: burstId ?? -1 }),
    queryFn: ({ signal }) => fetchAllPhotos({ session_id: sessionId, burst_id: burstId ?? -1 }, signal),
    enabled: burstId !== null,
    placeholderData: keepPreviousData,
  })
}

export function useHardware() {
  const ok = useNotGuest()
  return useQuery({ queryKey: qk.hardware, queryFn: api.hardware, select: (d) => d.worker, staleTime: 30_000, enabled: ok })
}

/** GET /api/runtime (owner only). Events keep it fresh; it polls slowly while an install runs as a safety net. */
export function useRuntime(enabled = true) {
  const ok = useNotGuest()
  return useQuery({
    queryKey: qk.runtime,
    queryFn: api.runtime,
    staleTime: 10_000,
    enabled: ok && enabled,
    retry: false,
    refetchInterval: (q) => (q.state.data?.state === 'installing' ? 3000 : false),
  })
}

/** GET /api/tasks (owner only): the task history, newest first; polls while a task is still running. */
export function useTasks(limit = 50, enabled = true) {
  const ok = useNotGuest()
  return useQuery({
    queryKey: [...qk.tasks, limit],
    queryFn: () => api.tasks(limit),
    select: (d) => d.tasks,
    enabled: ok && enabled,
    staleTime: 0,
    refetchInterval: (q) => (q.state.data?.tasks.some((t) => isLive(t.status)) ? 2000 : false),
  })
}

/** GET /api/import/sources (owner only): memory cards plugged in; re-checked every few seconds while Home is open. */
export function useImportSources(enabled = true) {
  const ok = useNotGuest()
  return useQuery({
    queryKey: qk.importSources,
    queryFn: api.importSources,
    enabled: ok && enabled,
    staleTime: 0,
    retry: false,
    refetchInterval: 5000,
  })
}

export function useModels(enabled = true) {
  const ok = useNotGuest()
  return useQuery({ queryKey: qk.models, queryFn: api.models, select: (d) => d.models, enabled: ok && enabled, staleTime: 0 })
}

export function useAnalysisStatus(sessionId: number) {
  const ok = useNotGuest()
  return useQuery({
    queryKey: qk.analysisStatus(sessionId),
    queryFn: () => api.analysisStatus(sessionId),
    staleTime: Infinity,
    enabled: ok,
  })
}

/** What a run of `profile` would do now (new photos, steps a newly installed model makes possible). */
export function useAnalysisPlan(sessionId: number, profile: AnalysisProfile, enabled: boolean) {
  const ok = useNotGuest()
  return useQuery({
    queryKey: [...qk.analysisPlan(sessionId), profile],
    queryFn: () => api.analysisPlan(sessionId, profile),
    staleTime: 0,
    enabled: ok && enabled,
    retry: false,
  })
}

export function usePhotoAnalysis(photoId: number | undefined) {
  const ok = useNotGuest()
  return useQuery({
    queryKey: qk.analysis(photoId ?? -1),
    queryFn: () => api.photoAnalysis(photoId!),
    enabled: ok && (photoId !== undefined),
    placeholderData: keepPreviousData,
  })
}

export function useGroups(sessionId: number) {
  return useQuery({
    queryKey: qk.groups(sessionId),
    queryFn: () => api.groups(sessionId),
    select: (d) => d.scenes,
    staleTime: 30_000,
  })
}

/** Library timeline buckets (`GET /timeline`); `enabled` false = not asked for yet. */
export function useLibraryTimeline(q: TimelineQuery, enabled = true) {
  const qs = timelineQueryString(q)
  return useQuery({
    queryKey: qk.libTimeline(qs),
    queryFn: () => api.libraryTimeline(q),
    enabled,
    staleTime: 30_000,
    placeholderData: keepPreviousData,
  })
}

/** Events -> scenes -> bursts of a session (`GET /sessions/{id}/timeline`). */
export function useTimeline(sessionId: number) {
  return useQuery({
    queryKey: qk.timeline(sessionId),
    queryFn: () => api.timeline(sessionId),
    select: (d) => d.events,
    staleTime: 30_000,
  })
}

export function useBurstFaces(burstId: number | null) {
  const ok = useNotGuest()
  return useQuery({
    queryKey: qk.burstFaces(burstId ?? -1),
    queryFn: () => api.burstFaces(burstId!),
    enabled: ok && (burstId !== null),
    placeholderData: keepPreviousData,
  })
}

/** Devices of a session; refetched when the session's photo count changes. */
export function useDevices(sessionId: number, photoCount?: number) {
  const me = useQuery({ queryKey: qk.me, queryFn: api.me, staleTime: 30_000, retry: false })
  return useQuery({
    queryKey: [...qk.devices(sessionId), photoCount ?? 0],
    queryFn: () => api.devices(sessionId),
    select: (d) => d.devices,
    staleTime: 15_000,
    enabled: me.isSuccess,
  })
}

/**
 * Clock offset per device of a session: applied correction and estimate. The server estimates on the
 * first call after an analysis, which takes a moment, so this only runs when `enabled`.
 */
export function useDeviceOffsets(sessionId: number, enabled: boolean) {
  const me = useQuery({ queryKey: qk.me, queryFn: api.me, staleTime: 30_000, retry: false })
  return useQuery({
    queryKey: qk.deviceOffsets(sessionId),
    queryFn: () => api.deviceOffsets(sessionId),
    staleTime: 15_000,
    enabled: me.isSuccess && enabled,
    retry: false,
  })
}

/** Accept / type in / reset an offset, or estimate again (`refresh`); the session is grouped again by the server. */
export function useDeviceOffsetsMutation(sessionId: number) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (v: OffsetsAction | { refresh: true }) => ('refresh' in v ? api.deviceOffsets(sessionId, true) : api.putDeviceOffsets(sessionId, v)),
    onSuccess: (data: DeviceOffsets) => {
      qc.setQueryData(qk.deviceOffsets(sessionId), data)
      void qc.invalidateQueries({ queryKey: qk.groups(sessionId) })
      void qc.invalidateQueries({ queryKey: qk.timeline(sessionId) })
    },
    onError: (e) => useToasts.getState().push('error', errorText(e), 6000),
  })
}

/** Lenses, keywords and capture span of a session for the filter pickers; refetched when the photo count changes. */
export function useFilterOptions(sessionId: number, photoCount?: number) {
  const me = useQuery({ queryKey: qk.me, queryFn: api.me, staleTime: 30_000, retry: false })
  return useQuery({
    queryKey: [...qk.filterOptions(sessionId), photoCount ?? 0],
    queryFn: () => api.filterOptions(sessionId),
    staleTime: 15_000,
    enabled: me.isSuccess,
  })
}

export function usePeople(sessionId?: number) {
  // guests (LAN mode) have no access to people / face data
  const me = useQuery({ queryKey: qk.me, queryFn: api.me, staleTime: 30_000, retry: false })
  return useQuery({
    queryKey: qk.people(sessionId),
    queryFn: () => api.people(sessionId),
    select: (d) => withUnnamedNumbers(d.people),
    staleTime: 15_000,
    enabled: me.isSuccess && me.data.role !== 'guest',
  })
}

export function usePeopleMergeSuggestions(sessionId: number) {
  const ok = useNotGuest()
  return useQuery({
    queryKey: qk.peopleMergeSuggestions(sessionId),
    queryFn: () => api.peopleMergeSuggestions(sessionId),
    select: (d) => d.suggestions,
    staleTime: 30_000,
    enabled: ok,
  })
}

export function useSessionInsights(sessionId: number, enabled = true) {
  return useQuery({
    queryKey: qk.sessionInsights(sessionId),
    queryFn: () => api.sessionInsights(sessionId),
    staleTime: 30_000,
    enabled,
  })
}

export function useLuts() {
  return useQuery({ queryKey: qk.luts, queryFn: api.luts, select: (d) => d.luts, staleTime: 60_000 })
}

export function usePresets() {
  return useQuery({ queryKey: qk.presets, queryFn: api.presets, select: (d) => d.presets, staleTime: 60_000 })
}

/** Presets with stacks fitted to this photo (adaptive tone, docs/03 §6.1.1). */
export function usePhotoPresets(photoId: number) {
  return useQuery({ queryKey: qk.photoPresets(photoId), queryFn: () => api.photoPresets(photoId), select: (d) => d.presets, staleTime: 5 * 60_000 })
}

/** People detected in one photo + whether their geometry is prepared (M4 portrait panel). */
export function usePhotoPeople(photoId: number | undefined, poll = false) {
  return useQuery({
    queryKey: qk.photoPeople(photoId ?? -1),
    queryFn: () => api.photoPeople(photoId!),
    enabled: photoId !== undefined,
    staleTime: 0,
    // Safety net while geometry is being prepared: `beauty.ready` normally arrives first.
    refetchInterval: poll ? 2500 : false,
  })
}

export function useCollections() {
  return useQuery({ queryKey: qk.collections, queryFn: api.collections, select: (d) => d.collections, staleTime: 30_000 })
}

/** Photo count of a collection query inside one session (lazy: only fetched while the row is mounted). */
export function useCollectionCount(sessionId: number, query: string, enabled = true) {
  return useQuery({
    queryKey: qk.collectionCount(sessionId, query),
    queryFn: () => api.photos({ ...buildPhotosQuery(sessionId, queryToFilter(query)), limit: 1 }),
    select: (d) => d.total,
    enabled,
    staleTime: 30_000,
  })
}

export function useTaste() {
  const ok = useNotGuest()
  return useQuery({ queryKey: qk.taste, queryFn: api.taste, staleTime: 15_000, enabled: ok })
}

/** Why a photo got its taste score (only fetched while the explanation is open). */
export function useTasteExplain(photoId: number | undefined, enabled: boolean) {
  const ok = useNotGuest()
  return useQuery({
    queryKey: [...qk.taste, 'explain', photoId ?? -1],
    queryFn: () => api.tasteExplain(photoId!),
    enabled: ok && enabled && photoId !== undefined,
    staleTime: 15_000,
  })
}

/** Non-subject faces of a photo (M5 "消除路人"). */
export function useBystanders(photoId: number | undefined) {
  const ok = useNotGuest()
  return useQuery({
    queryKey: qk.bystanders(photoId ?? -1),
    queryFn: () => api.bystanders(photoId!),
    select: (d) => d.faces,
    enabled: ok && (photoId !== undefined),
    staleTime: 30_000,
  })
}

/** Hair donors of a face (same person, pose-gated, ranked by hair quality). Fetched on demand: ranking runs the AI worker. */
export function useHairDonors(photoId: number, faceId: number | undefined, enabled: boolean) {
  const ok = useNotGuest()
  return useQuery({
    queryKey: qk.hairDonors(photoId, faceId ?? -1),
    queryFn: () => api.hairDonors(photoId, faceId!),
    enabled: ok && enabled && faceId !== undefined,
    staleTime: 60_000,
  })
}

/** Best Take plan of a burst (M5): base photo + per-person candidates. */
export function useBestTakePlan(burstId: number | null) {
  const ok = useNotGuest()
  return useQuery({
    queryKey: qk.besttake(burstId ?? -1),
    queryFn: () => api.bestTakePlan(burstId!),
    enabled: ok && (burstId !== null),
    staleTime: 15_000,
  })
}

// ---- M6 ----

/** `/api/auth/me`: role + whether the server is in LAN mode. Never retried (a failure is handled by the 401 hook). */
export function useMe() {
  return useQuery({ queryKey: qk.me, queryFn: api.me, staleTime: 30_000, retry: false })
}

export function useSettings(enabled = true) {
  return useQuery({ queryKey: qk.settings, queryFn: api.settings, staleTime: 30_000, enabled })
}

export function useAssistantStatus(enabled = true) {
  return useQuery({ queryKey: qk.assistantStatus, queryFn: api.assistantStatus, staleTime: 30_000, enabled, retry: false })
}

export function useCacheInfo(enabled = true) {
  return useQuery({ queryKey: qk.cacheInfo, queryFn: api.cache, staleTime: 0, enabled })
}

export function useOnboarding(enabled = true) {
  return useQuery({ queryKey: qk.onboarding, queryFn: api.onboarding, staleTime: Infinity, enabled, retry: false })
}

export function useLan(enabled = true) {
  return useQuery({ queryKey: qk.lan, queryFn: api.lan, staleTime: 0, enabled, refetchInterval: (q) => (q.state.data?.restart_required ? 1000 : false) })
}

/** PATCH /api/settings with optimistic UI: the cache is patched at once, rolled back with a toast on failure. */
export function usePatchSettings() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (patch: SettingsPatch) => api.patchSettings(patch),
    onMutate: (patch) => {
      // cancel in-flight refetches (they would overwrite the optimistic value), then patch the cache synchronously
      void qc.cancelQueries({ queryKey: qk.settings })
      const prev = qc.getQueryData<Settings>(qk.settings)
      if (prev) qc.setQueryData(qk.settings, mergeSettings(prev, patch))
      return { prev }
    },
    onError: (e, _patch, ctx) => {
      if (ctx?.prev) qc.setQueryData(qk.settings, ctx.prev)
      useToasts.getState().push('error', errorText(e), 6000)
    },
    onSuccess: (s) => qc.setQueryData(qk.settings, s),
  })
}

/** Phone side of remote AI: pairing status (polled lightly so "host went offline" shows up). */
export function useRemoteStatus(enabled = true) {
  return useQuery({ queryKey: qk.remoteStatus, queryFn: api.remoteStatus, enabled, staleTime: 5_000, refetchInterval: 15_000, retry: false })
}

/** Host side: paired phones. */
export function useRemoteDevices(enabled = true) {
  return useQuery({ queryKey: qk.remoteDevices, queryFn: api.remoteDevices, select: (d) => d.devices, enabled, staleTime: 0, refetchInterval: 8_000, retry: false })
}
