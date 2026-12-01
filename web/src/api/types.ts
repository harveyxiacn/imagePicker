// Hand-written from docs/api-contract-m1.md. Keep in sync with the contract.

export type Flag = -1 | 0 | 1
export type ColorLabel = 'red' | 'yellow' | 'green' | 'blue' | 'purple' | null
export type ColorName = Exclude<ColorLabel, null>
export type ImageFormat = 'jpeg' | 'png' | 'webp' | 'heif' | 'avif' | 'tiff' | 'raw'

export type DeviceKind = 'phone' | 'camera' | 'drone' | 'action' | 'unknown'
export const DEVICE_KINDS: DeviceKind[] = ['phone', 'camera', 'drone', 'action', 'unknown']

export interface Device {
  id: number
  make: string | null
  model: string | null
  name: string
  kind: DeviceKind
  photo_count: number
}

/** How a device's clock offset was found (`GET /api/sessions/:id/devices/offsets`). */
export type OffsetEstimateSource = 'gps' | 'visual' | 'reference'

export interface OffsetEstimate {
  /** ms to add to the capture time */
  offset_ms: number
  /** 0..1 */
  confidence: number
  /** matching pairs (visual) or photos with a GPS time (gps) behind the offset */
  evidence: number
  source: OffsetEstimateSource
}

/** A device of a session with its applied clock correction and the latest estimate. */
export interface DeviceOffset {
  device_id: number
  name: string
  kind: DeviceKind
  photo_count: number
  /** applied correction (ms added to the capture time for grouping); 0 = none */
  offset_ms: number
  source: 'none' | 'auto' | 'manual'
  estimate: OffsetEstimate | null
}

export interface DeviceOffsets {
  devices: DeviceOffset[]
  /** when the estimate was made (ms); null = never */
  estimated_at: number | null
  /** the device the estimates are relative to (no GPS-anchored device in the session) */
  reference_device_id: number | null
}

/** `GET /api/sessions/:id/filter-options`: values the lens / keyword / date pickers offer. */
export interface FilterOptions {
  lenses: Array<{ lens: string; photo_count: number }>
  tags: Array<{ tag: string; photo_count: number }>
  /** Earliest / latest capture time (ms, wall clock as UTC); null = no photo has one */
  taken_min: number | null
  taken_max: number | null
}

export interface Photo {
  id: number
  session_id: number
  path: string
  file_name: string
  format: ImageFormat
  file_size: number
  width: number | null
  height: number | null
  taken_at: number | null
  /** UTC offset at capture (minutes); null = unknown, taken_at is then naive wall-clock as UTC */
  taken_at_offset_min: number | null
  /** Normalised display name, e.g. "Sony ILCE-7M4". */
  camera: string | null
  device_id: number | null
  device_kind: DeviceKind | null
  lens: string | null
  focal_mm: number | null
  aperture: number | null
  shutter_s: number | null
  iso: number | null
  user_rating: number | null
  ai_rating: number | null
  flag: Flag
  color_label: ColorLabel
  burst_id: number | null
  thumb_ready: boolean
  thumb_version: string
  // ---- M2 (docs/api-contract-m2.md C.1) ----
  /** 0-1 composite score; null = not analysed */
  ai_score: number | null
  /** [] = no issues or not analysed */
  issues: Issue[]
  /** 0 = best shot of its burst */
  rank_in_burst: number | null
  burst_size: number | null
  scene_type: SceneType | null
  face_count: number | null
  subject_face_count: number | null
  analyzed: boolean
  // ---- M3 (docs/api-contract-m3.md B) ----
  /** true when a non-empty edit stack is saved; thumbs/previews are then rendered */
  has_edits: boolean
  // ---- files (api-contract-m1 "RAW+JPEG 与文件") ----
  /** the file is gone from disk (deleted / folder moved); see `api.relocateSession` */
  missing?: boolean
  /** RAW files paired with this photo by name (same folder, same base name); the photo is the JPEG */
  companions?: Companion[]
  // ---- duplicates (api-contract-m2 "重复") ----
  /** Smallest photo id of the duplicate group (catalog wide, across sessions); null = not a duplicate */
  duplicate_group_id?: number | null
  /** `exact` = a byte-identical copy exists; `near` = the same picture saved again without metadata */
  duplicate_kind?: DuplicateKind
  // ---- taste (docs/03 §3.3) ----
  /** 0..1: how likely you keep this photo, from your personal taste model; absent while no model is in use */
  taste_score?: number | null
}

export type DuplicateKind = 'exact' | 'near'

export interface Companion {
  id: number
  file_name: string
  format: ImageFormat
  file_size: number
  missing: boolean
}

export interface RelocateReport {
  total: number
  matched: number
  changed: number
  absent: number
  applied: boolean
}

export type RejectMode = 'trash' | 'folder'

export interface RejectFilesReport {
  mode: RejectMode
  photos: number
  files: number
  skipped: number
  errors: string[]
}

export type Issue = 'closed_eyes' | 'blurry' | 'overexposed' | 'underexposed' | 'noisy' | 'tilted' | 'bystander' | 'bad_expression'
export type SceneType = 'portrait' | 'group' | 'landscape' | 'food' | 'architecture' | 'night' | 'pet' | 'other'
export const ISSUES: Issue[] = ['closed_eyes', 'blurry', 'overexposed', 'underexposed', 'noisy', 'tilted', 'bystander', 'bad_expression']
export const SCENE_TYPES: SceneType[] = ['portrait', 'group', 'landscape', 'food', 'architecture', 'night', 'pet', 'other']

export type ImportState = 'scanning' | 'thumbnailing' | 'ready'

export interface Session {
  id: number
  title: string
  root_path: string
  created_at: number
  photo_count: number
  picked_count: number
  rejected_count: number
  rated_count: number
  cover_photo_id: number | null
  import_state: ImportState
}

export type FlagFilter = 'picked' | 'rejected' | 'unflagged' | 'not_rejected'
export type SortKey = 'taken_at' | '-taken_at' | 'name' | 'rating' | 'ai' | 'taste'
export type PersonState = 'eyes_open' | 'smiling' | 'looking' | 'subject'
export type PersonMode = 'all' | 'any'

export type SharpState = 'sharp' | 'blurry' | 'unknown'
export const SHARP_STATES: SharpState[] = ['sharp', 'blurry', 'unknown']

export interface PhotosQuery {
  session_id: number
  rating_gte?: number
  flag?: FlagFilter
  color_label?: ColorName
  sort?: SortKey
  ai_rating_gte?: number
  issues_none?: boolean
  issues_any?: Issue[]
  burst_best_only?: boolean
  burst_id?: number
  scene_type?: SceneType
  persons?: number[]
  person_mode?: PersonMode
  exclude_persons?: number[]
  person_state?: PersonState[]
  include_background?: boolean
  faces_min?: number
  faces_max?: number
  /** M4: only photos with a saved non-empty edit stack (built-in "edited" collection) */
  has_edits?: boolean
  /** Device ids and/or 'none' (photos without EXIF camera) */
  device?: Array<number | 'none'>
  /** Only photos that have a duplicate anywhere in the catalog (built-in "duplicates" collection) */
  duplicates?: boolean
  /** Only photos of one event of `GET /sessions/{id}/timeline` */
  event_id?: number
  /** Exact EXIF lens names (OR-ed) */
  lens?: string[]
  /** Capture-time range, `YYYY-MM-DD` (whole days, wall clock) or ms; both ends inclusive */
  taken_from?: string
  taken_to?: string
  /** Keywords: any of them, or all with `tag_mode: 'all'` */
  tags?: string[]
  tag_mode?: 'all'
  sharp?: SharpState
  /** Photos with a face similar to one of these faces (cosine >= `face_similarity`, default 0.38) */
  face_ids?: number[]
  face_similarity?: number
  /** Only these photos (the hits of a search); `[]` = none */
  ids?: number[]
  /**
   * UI only, never sent to GET /api/photos: natural-language query. The photo list resolves it through
   * GET /api/search (see `fetchSearchPhotos`); it is part of the query key so each search caches on its own.
   */
  search?: string
  cursor?: string
  limit?: number
}

/** One photo of a search result (`GET /api/search`), best first. */
export interface SearchHit {
  photo_id: number
  /** SigLIP probability 0..1 (what `min_score` applies to) */
  score: number
  /** cosine of the query and the photo */
  similarity: number
}

export interface SearchResponse {
  query: string
  model: string
  /** 'adaptive' when no `min_score` was sent (the app never sends one): the cut-off follows the query */
  threshold?: 'adaptive' | 'min_score'
  /** score cut-off that was applied */
  min_score: number
  /** cosine cut-off of the adaptive threshold */
  min_similarity?: number | null
  /** even the best photo is a weak match: the hits are only the nearest photos */
  low_confidence?: boolean
  hits: SearchHit[]
  /** photos at or above `min_score` before the `limit` cut the list */
  total_matched: number
  /** photos of the scope that have an embedding and were compared */
  searched: number
  /** photos of the scope without an embedding: they can never match (analyse them first) */
  unindexed: number
}

/** What a search added to the photo list result. */
export interface SearchMeta {
  total_matched: number
  searched: number
  unindexed: number
  /** the server flagged the result as weak matches (see SearchResponse) */
  low_confidence: boolean
}

export interface PhotosResponse {
  photos: Photo[]
  total: number
  next_cursor: string | null
}

export interface PhotoPatchBody {
  ids: number[]
  user_rating?: number | null
  flag?: Flag
  color_label?: ColorLabel
  /** who decided (taste labels): the user (default), the app (`auto`), or an undo of an app step */
  source?: 'user' | 'auto' | 'undo'
}

/** Editable fields of a photo (what PATCH /api/photos accepts). */
export interface PhotoEditable {
  user_rating: number | null
  flag: Flag
  color_label: ColorLabel
}

export interface ImportBody {
  path: string
  recursive?: boolean
  title?: string
  /** globs (`*.dng`, `backup/**`), sub-folder paths or names left out of the import and later rescans */
  exclude?: string[]
}

/** One memory card from `GET /api/import/sources` (a removable volume with a DCIM folder). */
export interface ImportSource {
  label: string
  path: string
  kind: 'removable' | 'fixed' | 'remote' | 'optical' | 'unknown'
  total_bytes: number | null
  free_bytes: number | null
  /** photos on the card (a RAW+JPEG pair counts once); a lower bound when `estimate_truncated` */
  photo_estimate: number
  estimate_truncated: boolean
}

export interface ImportSources {
  sources: ImportSource[]
  default_pattern: string
}

/** `POST /api/import/card` */
export interface CardImportBody {
  /** a card from the sources list */
  source: string
  /** destination root, inside the allowed folders */
  dest: string
  /** folder pattern below `dest`: tokens {yyyy} {mm} {dd} {yyyy-mm-dd} {yyyymmdd} */
  pattern?: string
  title?: string
  exclude?: string[]
}

export interface CardFailure {
  path: string
  error: string
}

/** `params.report` of a `card_import` task. */
export interface CardReport {
  found: number
  skipped_existing: number
  copied: number
  reused: number
  bytes: number
  failed_count: number
  failed: CardFailure[]
  not_attempted: number
  cancelled: boolean
  aborted: string | null
  session_id: number | null
}

export interface ExportBody {
  /** M5: super-resolution factor applied after rendering (slow on CPU tiers) */
  upscale?: 2 | 4
  /** exactly one of `ids` / `folders` (M4 C.2) */
  ids?: number[]
  /** sub-folder name -> photo ids (export by person) */
  folders?: Record<string, number[]>
  dest: string
  long_edge?: number | null
  quality?: number
  name_template?: string
  /** which file of a RAW+JPEG pair is written: the JPEG (default), its RAW, or both */
  pair_member?: 'jpeg' | 'raw' | 'both'
  /** P0-8: output container (docs/api-contract-m5.md F) */
  format?: ExportFormat
  /** leave out the GPS position, copied originals included */
  strip_gps?: boolean
  /** leave out all EXIF / XMP / IPTC (the colour profile stays) */
  strip_metadata?: boolean
  /** centre crop to this aspect ratio `[w, h]`, then `long_edge` */
  aspect?: [number, number] | null
  /** F9.4: text or logo blended into every output (copies of originals are re-encoded) */
  watermark?: WatermarkBody
}

export type WatermarkPosition = 'top-left' | 'top' | 'top-right' | 'left' | 'center' | 'right' | 'bottom-left' | 'bottom' | 'bottom-right'

/** `watermark` of `POST /api/export` (docs/api-contract-m5.md F). Text marks carry `text`, `font_path`,
 *  `font_size_pct`, `color`, `shadow`; image marks `image_path` and `size_pct`. */
export interface WatermarkBody {
  kind: 'text' | 'image'
  text?: string
  image_path?: string
  font_path?: string
  position: WatermarkPosition
  /** distance from the edges, percent of the long edge (0..40) */
  margin_pct: number
  /** logo width, percent of the long edge (1..100) */
  size_pct?: number
  /** font size, percent of the long edge (0.5..50) */
  font_size_pct?: number
  /** 0..1 */
  opacity: number
  color?: string
  shadow?: boolean
}

/** `POST /api/export/collage` (PRD F9.5, docs/api-contract-m5.md F.2): 2..30 photos in one image. */
export interface CollageBody {
  ids: number[]
  dest: string
  layout: 'grid' | 'story' | 'contact'
  width: number
  height: number
  gap: number
  margin: number
  /** `#rrggbb` / `#rgb` */
  background: string
  fit: 'cover' | 'contain'
  caption_name: boolean
  caption_rating: boolean
  format: ExportFormat
  quality: number
  name_template: string
  /** drawn once on the finished collage */
  watermark?: WatermarkBody
}

/** Output container of an export: `original` copies unchanged photos as they are and writes
 *  everything re-encoded as JPEG; WebP is lossless, TIFF 8-bit uncompressed. */
export type ExportFormat = 'original' | 'jpeg' | 'png' | 'tiff' | 'webp'

/** `GET /api/export/presets`: the one preset table (the assistant's `export` tool uses it too). */
export interface ExportPreset {
  id: string
  long_edge: number | null
  aspect: [number, number] | null
  quality: number
  format: ExportFormat
  strip_gps: boolean
}

export interface FsList {
  path: string
  parent: string | null
  dirs: string[]
  image_count: number
  /** files with the extensions asked for with `?ext=` (full paths) */
  files?: string[]
}

// ---- WebSocket events (server -> client) ----

export type TaskState = 'running' | 'paused' | 'done' | 'failed' | 'cancelled'

// ---- task history (GET /api/tasks, docs/api-contract-m5.md G) ----

/** `cancelling` = cancel requested, still winding down; `interrupted` = the app exited while it ran. */
export type TaskStatus = TaskState | 'cancelling' | 'interrupted'

export interface TaskRecord {
  id: string
  /** besttake | inpaint | enhance | export | analysis | card_import */
  kind: string
  status: TaskStatus
  /** what was asked, per kind (photo_id, op, count, dest, session_id, ...) */
  params: Record<string, unknown> | null
  done: number
  total: number
  error: string | null
  created_at: number
  updated_at: number
  finished_at: number | null
  /** POST /api/tasks/{id}/cancel would stop it */
  cancellable: boolean
}

export interface PhotoUpdateItem {
  id: number
  user_rating?: number | null
  flag?: Flag
  color_label?: ColorLabel
}

export type WorkerState = 'stopped' | 'starting' | 'ready' | 'busy' | 'crashed' | 'unavailable'
/** `lite` = 快速（本机, M8 LiteAnalyzer); `fast` / `standard` run on a local or remote AI worker. */
export type AnalysisProfile = 'lite' | 'fast' | 'standard'
export type AnalysisStage = 'analyzing' | 'grouping' | 'scoring' | 'clustering'

export interface HardwareInfo {
  worker: {
    state: WorkerState
    /** The tier in effect (the manual override, if one is set). */
    tier: 'T0' | 'T1' | 'T2' | 'T3' | null
    /** What hardware detection found; differs from `tier` only with an override. */
    tier_detected?: 'T0' | 'T1' | 'T2' | 'T3' | null
    tier_overridden?: boolean
    device: string | null
    providers: string[]
    gpu: { name: string; vram_mb: number } | null
    error: string | null
  }
}

/** Recorded standing for commercial use (registry `license_info.usage`); `unknown` = not established, not "forbidden". */
export type ModelUsage = 'commercial-ok' | 'research-only' | 'non-commercial' | 'unknown'
export type TrainingDataTerms = 'permissive' | 'research-only' | 'non-commercial' | 'undisclosed' | 'separate-terms' | 'not-recorded'

export interface ModelLicenseInfo {
  weights: string | null
  training_data: string | null
  training_data_terms: TrainingDataTerms
  usage: ModelUsage
  note: string | null
}

export interface ModelInfo {
  id: string
  task: string[]
  size_mb: number
  license: string
  noncommercial: boolean
  usage: ModelUsage
  license_info?: ModelLicenseInfo
  installed: boolean
  required_for: AnalysisProfile[]
}

export interface AnalysisStatus {
  /** `paused`: stopped between two batches (also restored after a restart); `continue` takes it up again */
  state: 'idle' | 'running' | 'paused' | 'done' | 'failed'
  profile: AnalysisProfile | null
  done: number
  total: number
  stage: AnalysisStage | null
  error: string | null
  /** why `error` happened when the AI side was the cause; `lite` can stand in for it */
  error_code?: 'worker_unavailable' | 'models_missing' | null
  /** the profile that was asked for when the run switched to `lite` */
  fallback_from?: AnalysisProfile | null
  /** photos redone for single steps because a model was installed since their analysis */
  incremental?: number
  /** the run was picked up again after the app had exited */
  resumed?: boolean
  skipped_steps?: string[]
}

/** `GET /api/analysis/plan`: what a run of a profile would do now. */
export interface AnalysisPlan {
  new_photos: number
  incremental_photos: number
  incremental_steps: string[]
}

export interface Face {
  id: number
  photo_id: number
  person_id: number | null
  person_name: string | null
  /** normalized x, y, w, h (display orientation) */
  bbox: [number, number, number, number]
  eyes_open: number | null
  smile: number | null
  gaze: number | null
  yaw: number | null
  pitch: number | null
  roll: number | null
  sharpness: number | null
  expression_score: number | null
  is_subject: boolean
  /** 0..1 confidence that the face is on a statue / poster / screen / print (never a bystander) */
  artificial?: number | null
  likely_artificial?: boolean
}

export interface PhotoAnalysis {
  photo_id: number
  analyzed: boolean
  profile: AnalysisProfile | null
  scores: {
    sharpness: number | null
    exposure: number | null
    noise: number | null
    iqa: number | null
    aesthetic: number | null
    face: number | null
    composition: number | null
  }
  ai_score: number | null
  ai_rating: number | null
  contributions: { key: string; label_key: string; delta: number }[]
  reasons: { key: string; params?: Record<string, string | number> }[]
  scene_type: SceneType | null
  faces: Face[]
}

export interface Burst {
  id: number
  best_photo_id: number
  /** sorted by rank (best first) */
  photo_ids: number[]
  size: number
  start_at: number
}
export interface Scene {
  id: number
  start_at: number
  end_at: number
  bursts: Burst[]
}
export interface GroupsResponse {
  scenes: Scene[]
}

/** Event layer (api-contract-m2 "事件与重复"): scenes of one session cut at pauses > 2 h or moves > 5 km. */
export interface TimelineEvent {
  id: number
  /** server default: title, else local date and time span ("2024-05-03 10:12-14:40") */
  name: string
  title: string | null
  place: string | null
  /** capture time (UTC ms) of the first / last photo */
  start_at: number
  end_at: number
  /** UTC offset (minutes) of the first photo with a known offset */
  offset_min: number | null
  gps_lat: number | null
  gps_lon: number | null
  photo_count: number
  scenes: Scene[]
}
export interface TimelineResponse {
  events: TimelineEvent[]
}

/** Library timeline (api-contract-m2 C.6, `GET /api/timeline`): photos bucketed by local capture date. */
export type TimelineGranularity = 'year' | 'month' | 'day'
export interface TimelineBucket {
  /** `2024`, `2024-05` or `2024-05-03` */
  key: string
  /** first / last local day of the bucket, `YYYY-MM-DD`: the `taken_from` / `taken_to` of its photos */
  from: string
  to: string
  count: number
  /** best photos first (not rejected, rating, AI score) */
  photo_ids: number[]
}
export interface TimelineEventRef {
  id: number
  session_id: number
  name: string
  title: string | null
  start_at: number
  end_at: number
  offset_min: number | null
  photo_count: number
}
export interface LibraryTimeline {
  granularity: TimelineGranularity
  from: string | null
  to: string | null
  total: number
  buckets: TimelineBucket[]
  /** photos without a capture time */
  undated: { count: number; photo_ids: number[] }
  /** events touching a bounded month / day window */
  events: TimelineEventRef[]
}
/** `GET /api/timeline` parameters: the photo-list filters plus level, window and optional session. */
export type TimelineQuery = Omit<PhotosQuery, 'session_id' | 'cursor' | 'limit' | 'sort' | 'event_id'> & {
  granularity?: TimelineGranularity
  from?: string
  to?: string
  session_id?: number
}
export interface DuplicatesResponse {
  group_id: number | null
  photo_ids: number[]
  exact_ids: number[]
}

export interface FaceTrack {
  track_id: number
  person_id: number | null
  person_name: string | null
  cells: Record<string, Face | null>
  /** top-3 expression frames for this person */
  best_photo_ids: number[]
}
export interface BurstFaces {
  photo_ids: number[]
  tracks: FaceTrack[]
}

export interface Person {
  id: number
  name: string | null
  cover_face_id: number
  photo_count: number
  hidden: boolean
  /** display number among the unnamed people (set client-side, see lib/people.ts); never a stored id */
  unnamed_no?: number
}

export type ServerEvent =
  | { type: 'session.updated'; session: Session }
  | { type: 'photos.added'; session_id: number; count: number }
  | { type: 'thumbs.ready'; items: { id: number; v: string }[] }
  | { type: 'photos.updated'; items: PhotoUpdateItem[] }
  | {
      type: 'task.progress'
      task_id: string
      kind: string
      done: number
      total: number
      state: TaskState
      error?: string
    }
  | {
      type: 'analysis.progress'
      session_id: number
      state: AnalysisStatus['state']
      stage: AnalysisStage | null
      done: number
      total: number
    }
  | { type: 'analysis.updated'; session_id: number; ids: number[] }
  | { type: 'groups.updated'; session_id: number }
  | { type: 'people.updated'; session_id: number }
  | { type: 'edits.updated'; items: { id: number; has_edits: boolean; thumb_version: string }[] }
  | { type: 'worker.status'; state: WorkerState; tier: 'T0' | 'T1' | 'T2' | 'T3' | null; error: string | null }
  | { type: 'beauty.ready'; photo_id: number }
  | { type: 'besttake.done'; photo_id: number; results: BestTakeResult[] }
  | { type: 'inpaint.done'; photo_id: number; ok: boolean; reason: string | null }
  | { type: 'enhance.done'; photo_id: number; op: EnhanceOp | SweatOp; ok: boolean; reason: string | null }
  | { type: 'hair.done'; photo_id: number; face_id: number; ok: boolean; warnings: string[]; reason: string | null }
  | { type: 'taste.updated'; labels: number; active: boolean; alpha: number }
  | { type: 'collections.updated' }
  | { type: 'assistant.done'; plan_id: string; ok: boolean; results: AssistantResult[]; undo: AssistantUndo }
  | { type: 'settings.updated'; settings: Settings }
  | { type: 'runtime.updated'; runtime: RuntimeInfo }
  | { type: 'xmp.conflict'; photo_id: number; sidecar: { rating?: number | null }; catalog: { rating?: number | null } }

// ---- M7: installable AI runtime (GET /api/runtime) ----
export type RuntimeState = 'missing' | 'installing' | 'ready' | 'failed'

export interface RuntimeInfo {
  state: RuntimeState
  /** installed runtime version (null when none) */
  version: string | null
  bundled_version: string
  /** an app update left an older runtime behind: it must be re-installed */
  outdated: boolean
  /** installed extras, e.g. ["cuda","mediapipe"] */
  extras: string[]
  /** extras the installer would pick for this machine */
  recommended_extras?: string[]
  python: string | null
  venv_bytes: number | null
  error: string | null
  can_install: boolean
  /** why `can_install` is false */
  reason: string | null
  /** running step: prepare | python | sync | verify */
  step: string | null
  /** 0..100 while installing */
  percent: number
  detail: string
  task_id: string | null
  hardware?: { os: string; arch: string; nvidia: { name: string; driver: string } | null }
}

export interface ApiErrorBody {
  error: { code: string; message: string }
}

// ---- M3: edit stack (mirrors crates/ip-render/src/lib.rs; serde JSON shape) ----

export type Point = [number, number]

export interface CropOp {
  type: 'crop'
  /** normalised [x, y, w, h] of the kept region, measured after `angle` rotation */
  rect: [number, number, number, number]
  /** straighten angle in degrees, positive = counter-clockwise, |angle| <= 45 */
  angle: number
  /** UI hint only (e.g. "4:5") */
  aspect?: string
}

export const HSL_BANDS = ['red', 'orange', 'yellow', 'green', 'aqua', 'blue', 'purple', 'magenta'] as const
export type HslBand = (typeof HSL_BANDS)[number]

export interface Hsl {
  h: number
  s: number
  l: number
}

export interface Curves {
  rgb?: Point[]
  r?: Point[]
  g?: Point[]
  b?: Point[]
}
export type CurveChannel = keyof Curves

/** Three-way colour grading; each wheel is [hue_degrees 0..360, amount 0..1]. */
export interface Grading {
  shadows: Point
  midtones: Point
  highlights: Point
  /** -100 (favour shadows) .. 100 (favour highlights) */
  balance: number
}

/**
 * Slider-style adjustments. Rust serialises every numeric field; on the wire (PUT) any field may be
 * omitted and defaults to 0 / neutral (`#[serde(default)]`), so all are optional here.
 */
export interface Adjust {
  /** EV stops, -5..5 */
  exposure?: number
  contrast?: number
  highlights?: number
  shadows?: number
  whites?: number
  blacks?: number
  /** Kelvin shift relative to as-shot, -3000..3000 (positive = warmer) */
  temp?: number
  tint?: number
  vibrance?: number
  saturation?: number
  clarity?: number
  dehaze?: number
  /** Mid-scale detail emphasis, -100..100. Leaves flat areas and noise alone. */
  texture?: number
  /** Dodge: lift the mids while protecting highlights, 0..100. */
  dodge?: number
  /** Burn: deepen the mids while protecting the deepest shadows, 0..100. */
  burn?: number
  curve?: Curves
  hsl?: Partial<Record<HslBand, Partial<Hsl>>>
  grading?: Partial<Grading>
  /** provenance, e.g. "ai_auto@1" or "user"; not used for rendering */
  source?: string
}

export const ADJUST_NUMERIC_KEYS = [
  'exposure',
  'contrast',
  'highlights',
  'shadows',
  'whites',
  'blacks',
  'temp',
  'tint',
  'vibrance',
  'saturation',
  'clarity',
  'dehaze',
  'texture',
  'dodge',
  'burn',
] as const
export type AdjustKey = (typeof ADJUST_NUMERIC_KEYS)[number]
/** Sliders that only move one way (0..100) instead of the usual -100..100. */
export const ONE_WAY_KEYS: readonly AdjustKey[] = ['dodge', 'burn']

export type MaskTarget = 'subject' | 'background' | 'sky' | 'person' | 'skin' | 'hair' | 'clothes'
export const MASK_TARGETS: MaskTarget[] = ['subject', 'background', 'sky', 'person', 'skin', 'hair', 'clothes']

export type MaskRef =
  | { kind: 'ai'; target: MaskTarget; person_id?: number }
  | { kind: 'radial'; center: Point; radius: Point; feather?: number }
  | { kind: 'linear'; start: Point; end: Point }

export interface GlobalOp extends Adjust {
  type: 'global'
}
/**
 * A range mask: narrow a mask to pixels whose own luminance or colour falls in a band.
 * Applied after the spatial mask, before `amount`.
 */
export interface LuminanceRange {
  kind: 'luminance'
  /** 0..100 sRGB-encoded luminance */
  min: number
  max: number
  /** 0..100 width of each shoulder */
  softness?: number
}
export interface ColorRange {
  kind: 'color'
  /** OKLab hue angle, degrees 0..360 */
  hue: number
  /** half-width of the wedge, degrees 0..180 */
  width: number
  /** chroma band, 0..100 */
  sat_min?: number
  sat_max?: number
  softness?: number
}
/** A range kind this build does not know (ip-render skips it, so it renders as no range). */
export interface UnknownRange {
  kind: 'unknown'
  [k: string]: unknown
}
export type MaskRange = LuminanceRange | ColorRange | UnknownRange

export interface LocalOp {
  type: 'local'
  mask: MaskRef
  /** mask opacity 0..1 (default 1) */
  amount?: number
  invert?: boolean
  adjust: Adjust
  range?: MaskRange | null
}
export interface LutOp {
  type: 'lut'
  file: string
  amount?: number
}
export interface OutputSharpenOp {
  type: 'output_sharpen'
  amount: number
}
// ---- M9: retouch ops (mirrors ip-render `Effects`, `Detail`) ----

export type VignetteStyle = 'highlight_priority' | 'color_priority' | 'paint_overlay'
export const VIGNETTE_STYLES: VignetteStyle[] = ['highlight_priority', 'color_priority', 'paint_overlay']

/** Post-crop vignette: a falloff applied in post-crop coordinates. */
export interface Vignette {
  /** -100 (darken the corners) .. 100 (brighten them); 0 = off */
  amount?: number
  /** where the falloff starts, 0..100; 50 = default */
  midpoint?: number
  /** -100 (rectangular) .. 100 (oval) */
  roundness?: number
  /** 0 (hard edge) .. 100 (very gradual); 50 = default */
  feather?: number
  /** hold the effect back where the pixels are already bright, 0..100 */
  highlight_contrast?: number
  style?: VignetteStyle
}

/** Film grain: stable per position, cell size anchored to the source pixels. */
export interface Grain {
  /** 0..100 */
  amount?: number
  /** 0 (fine) .. 100 (coarse); 25 = default */
  size?: number
  /** 0 (only the coarse octave) .. 100 (mostly the fine one); 50 = default */
  frequency?: number
}

export interface EffectsOp {
  type: 'effects'
  vignette?: Vignette
  grain?: Grain
}

/** Capture sharpening: unsharp masking with halo limiting and an edge mask. */
export interface SharpenDetail {
  /** 0..150; 0 = off */
  amount?: number
  /** 0.5..3.0 output pixels; 1.0 = default */
  radius?: number
  /** 0..100; 25 = default */
  detail?: number
  /** 0..100 — restrict sharpening to edges */
  masking?: number
}

/** Noise reduction; the luminance pass adapts to the noise actually present in the frame. */
export interface NoiseReduction {
  luminance?: number
  luminance_detail?: number
  luminance_contrast?: number
  color?: number
  color_detail?: number
}

export interface DetailOp {
  type: 'detail'
  sharpen?: SharpenDetail
  noise?: NoiseReduction
}
// ---- M4: portrait ops (mirrors ip-render `Level`, `Beauty`, `Warp::{Face,Body}`) ----

export type Level = 'natural' | 'standard' | 'refined'
export const LEVELS: Level[] = ['natural', 'standard', 'refined']

/** Skin retouching; every amount 0..100 (0 = off). `person_id` omitted/null = every detected face. */
export interface BeautyOp {
  type: 'beauty'
  person_id?: number | null
  level: Level
  smooth: number
  whiten: number
  blemish: boolean
  eye_brighten: number
  teeth_whiten: number
  dark_circles: number
}
/** Parametric face liquify, amounts -100..100. */
export interface WarpFaceOp {
  type: 'warp'
  kind: 'face'
  person_id?: number | null
  level: Level
  slim: number
  chin: number
  eyes: number
  nose: number
}
/** Parametric body liquify, amounts 0..100. */
export interface WarpBodyOp {
  type: 'warp'
  kind: 'body'
  person_id?: number | null
  level: Level
  arms: number
  legs: number
  waist: number
  lengthen_legs: number
  protect_background: boolean
}
export type WarpOp = WarpFaceOp | WarpBodyOp
export type PortraitOp = BeautyOp | WarpOp

export const BEAUTY_KEYS = ['smooth', 'whiten', 'eye_brighten', 'teeth_whiten', 'dark_circles'] as const
export type BeautyKey = (typeof BEAUTY_KEYS)[number]
export const WARP_FACE_KEYS = ['slim', 'chin', 'eyes', 'nose'] as const
export type WarpFaceKey = (typeof WARP_FACE_KEYS)[number]
export const WARP_BODY_KEYS = ['arms', 'legs', 'waist', 'lengthen_legs'] as const
export type WarpBodyKey = (typeof WARP_BODY_KEYS)[number]

/** Saved per-person look (docs/api-contract-m4.md C.1); applied by filling in `person_id`. */
export interface BeautyProfile {
  beauty?: Omit<BeautyOp, 'type' | 'person_id'>
  face?: Omit<WarpFaceOp, 'type' | 'kind' | 'person_id'>
  body?: Omit<WarpBodyOp, 'type' | 'kind' | 'person_id'>
}

export interface PhotoPerson {
  face_id: number
  person_id: number | null
  person_name: string | null
  /** normalised x, y, w, h (upright image) */
  face_box: [number, number, number, number]
  is_subject: boolean
  has_pose: boolean
  has_profile: boolean
}
export interface PhotoPeopleResponse {
  people: PhotoPerson[]
  ready: boolean
}

// ---- M4: M2 remainder ----

export interface BestPeopleResponse {
  people: { person_id: number; photos: { photo_id: number; score: number }[] }[]
}

export interface FaceSearchCandidate {
  person_id: number
  person_name: string | null
  similarity: number
}
export interface FaceSearchSimilarFace {
  face_id: number
  photo_id: number
  /** the person the face belongs to now (null = unassigned) */
  person_id: number | null
  person_name: string | null
  similarity: number
}
export interface FaceSearchResponse {
  /** normalised [x, y, w, h] of every face found in the query image */
  faces_detected: [number, number, number, number][]
  /** index into `faces_detected` the candidates belong to */
  query_face: number
  candidates: FaceSearchCandidate[]
  similar_faces: FaceSearchSimilarFace[]
}

export interface Collection {
  id: string
  name: string
  /** URLSearchParams string with the /api/photos filter params (no session_id / cursor / limit) */
  query: string
  builtin: boolean
}

export interface TasteTrait {
  /** `likes` | `dislikes` (taste v2); params.feature names the feature */
  key: string
  params?: Record<string, string | number>
}
/** Cross-validated quality of the last training (docs/api-contract-m4.md C.2). */
export interface TasteMetrics {
  auc: number
  /** AUC of the generic score on the same photos */
  base_auc: number
  accuracy: number
  base_accuracy: number
  margin: number
  eval_positives: number
  eval_negatives: number
  folds: number
  lambda: number
  dim: number
  fit_photos: number
  train_ms: number
}
export type TasteState = 'disabled' | 'collecting' | 'ready' | 'not_better' | 'active'
export interface Taste {
  labels: number
  /** labels recorded before taste v2 (may include assistant "reject the rest" flags) */
  legacy_labels: number
  /** a training is running; `taste.updated` follows */
  training: boolean
  positives: number
  negatives: number
  min_per_class: number
  pending: number
  retrain_every: number
  enabled: boolean
  state: TasteState
  active: boolean
  /** 0..0.6 fusion weight */
  alpha: number
  holdout_accuracy: number | null
  base_accuracy: number | null
  metrics: TasteMetrics | null
  traits: TasteTrait[]
  scored: number
  feature_version: number
  updated_at: number | null
}
export interface TasteContribution {
  /** a taste feature (`sharpness`, `closed_eyes`, …), `scene_<x>` or `look` */
  feature: string
  delta: number
  direction: 'high' | 'low'
}
export interface TasteExplain {
  photo_id: number
  taste_score: number | null
  base_score: number | null
  contributions: TasteContribution[]
}

// ---- M5: patch layers, best take, inpaint, enhance (docs/api-contract-m5.md; mirrors ip-render `Patch`) ----

export type PatchKind = 'best_take' | 'hair' | 'inpaint' | 'denoise' | 'face_restore' | 'deshine' | 'flyaway'
export const PATCH_KINDS: PatchKind[] = ['best_take', 'hair', 'inpaint', 'denoise', 'face_restore', 'deshine', 'flyaway']

/** A generated raster layer: RGBA PNG `asset` (alpha = blend mask) placed over `rect` of the upright, pre-crop image. */
export interface PatchOp {
  type: 'patch'
  kind: PatchKind
  asset: string
  /** normalised [x, y, w, h], upright image, before crop */
  rect: [number, number, number, number]
  /** extra edge feather, fraction of the rect's short side, 0..0.5 */
  feather?: number
  /** blend opacity 0..1 */
  amount?: number
  enabled?: boolean
  /** best take / hair: whose face (hair) was replaced and from which photo */
  person_id?: number
  source_photo_id?: number
  /** best take / hair: the face that was replaced (additive) */
  base_face_id?: number
  /** hair: the donor face and how it was aligned (docs/api-contract-m5.md H) */
  source_face_id?: number
  align?: HairAlign
  warnings?: string[]
}

// ---- hair transfer (docs/api-contract-m5.md H) ----

/** Donor -> target similarity transform used by the worker (shift as a fraction of the target's width / height). */
export interface HairAlign {
  scale: number
  rotation_deg: number
  dx: number
  dy: number
  landmark_rms: number
}

/** Hair-quality cues of one face (docs/03 section 5.1). */
export interface HairMetrics {
  photo_id: number
  ok: boolean
  reason: string | null
  yaw: number | null
  pitch: number | null
  roll: number | null
  face_px: number | null
  hair_ratio: number | null
  sharpness: number | null
  shine: number | null
  skin_shine: number | null
  roughness: number | null
}

export type HairCue = 'fuller' | 'less_shine' | 'tidier' | 'sharper' | 'similar_pose' | 'earlier' | 'same_session'
export const HAIR_CUES: HairCue[] = ['fuller', 'less_shine', 'tidier', 'sharper', 'similar_pose', 'earlier', 'same_session']

export interface HairDonor {
  photo_id: number
  face_id: number
  file_name: string
  taken_at: number | null
  /** negative = earlier than the target photo */
  minutes_from_target: number | null
  same_session: boolean
  composable: boolean
  /** pose_too_different | donor_too_small | hair_not_found */
  reason: string | null
  pose_delta: { yaw: number; pitch: number; roll: number }
  scale: number | null
  /** 0..1, null when not measured */
  score: number | null
  cues: HairCue[]
  metrics: HairMetrics | null
}

export interface HairDonors {
  photo_id: number
  face_id: number
  person_id: number | null
  ranked: boolean
  /** models_missing | worker_unavailable | message */
  rank_error: string | null
  target: HairMetrics | null
  candidates: HairDonor[]
}

export interface HairBody {
  face_id: number
  donor_photo_id: number
  donor_face_id: number
  /** 0..1, default 1 */
  strength?: number
}

export type BestTakeWarning = 'large_pose_change' | 'camera_moved' | 'occlusion' | 'seam'

export interface BestTakeCandidate {
  photo_id: number
  face_id: number
  expression_score: number
  composable: boolean
  reason: string | null
}
export interface BestTakePerson {
  track_id: number
  person_id: number | null
  person_name: string | null
  base_face_id: number
  /** sorted by expression score, best first */
  candidates: BestTakeCandidate[]
  best_photo_id: number
}
/** How a frame would do as the best-take base (`base_choice.frames`). */
export interface BestTakeBaseFrame {
  photo_id: number
  /** faces "best for everyone" would paste into this frame */
  replacements: number
  /** people whose expression would stay clearly below their best */
  below_best: number
  /** people of the burst missing from this frame */
  missing: number
  /** issues compositing cannot repair: blurry / overexposed / underexposed */
  issues: string[]
  /** compositing work and leftover flaws weighted by face size (lower is better) */
  cost: number
}
export type BestTakeBaseReason = 'group_best' | 'group_best_issue' | 'fewer_missing' | 'fewer_replacements' | 'fewer_below_best' | 'less_work' | 'manual'
/** Why the plan's base was chosen (doc 03 section 5). */
export interface BestTakeBaseChoice {
  mode: 'auto' | 'manual'
  reason: BestTakeBaseReason
  group_best_photo_id: number
  /** the frame the automatic rule picks */
  auto_photo_id: number
  /** every frame, best-ranked first */
  frames: BestTakeBaseFrame[]
}
export interface BestTakePlan {
  base_photo_id: number
  people: BestTakePerson[]
  /** absent from older servers */
  base_choice?: BestTakeBaseChoice | null
}
export interface BestTakeChoice {
  base_face_id: number
  source_photo_id: number
  source_face_id: number
}
export interface BestTakeResult {
  base_face_id: number
  ok: boolean
  warnings: BestTakeWarning[]
  reason: string | null
}

export interface BystandersResponse {
  faces: { face_id: number; bbox: [number, number, number, number] }[]
}

/** Brush stroke: normalised points (upright, pre-crop); `radius` is a fraction of the image WIDTH. */
export interface Stroke {
  points: Point[]
  radius: number
}
export type InpaintBody =
  | { bystanders: true; model?: 'lama' | 'sdxl' }
  | { face_ids: number[]; model?: 'lama' | 'sdxl' }
  | { strokes: Stroke[]; model?: 'lama' | 'sdxl' }

export type EnhanceOp = 'denoise' | 'face_restore'
/** Sweat cleanup (docs/api-contract-m5.md H.5): full-strength patches whose `amount` is the strength. */
export type SweatOp = 'deshine' | 'flyaway'
export const SWEAT_OPS: SweatOp[] = ['deshine', 'flyaway']
export interface EnhanceBody {
  op: EnhanceOp | SweatOp
  strength: number
}

/** Other ops are preserved verbatim and ignored by the UI. */
export interface UnknownOp {
  type: string
  [k: string]: unknown
}
export type KnownOp = CropOp | GlobalOp | LocalOp | LutOp | OutputSharpenOp | EffectsOp | DetailOp
export type Op = KnownOp | PortraitOp | PatchOp | UnknownOp

export interface EditStack {
  version: number
  ops: Op[]
}

export type EditSection = 'crop' | 'global' | 'local' | 'lut' | 'effects' | 'detail' | 'output_sharpen'
export const EDIT_SECTIONS: EditSection[] = ['crop', 'global', 'local', 'lut', 'effects', 'detail', 'output_sharpen']

export interface EditsResponse {
  photo_id: number
  stack: EditStack
  updated_at: number | null
}
export interface EditsPutResponse {
  photo_id: number
  stack: EditStack
  updated_at: number
  thumb_version: string
}

export type AutoMode = 'auto' | 'portrait' | 'landscape'

/** `POST /edits/{id}/auto-crop` (nothing is saved): `straighten` levels the horizon, `compose` suggests a thirds crop. */
export type AutoCropKind = 'straighten' | 'compose'
export interface AutoCropBody {
  kind: AutoCropKind
  /** wanted pixel aspect (w/h); omitted = free */
  ratio?: number
  /** the current crop, if any */
  rect?: [number, number, number, number]
  angle?: number
}
export interface AutoCropResult {
  /** null when nothing confident was found (`source` = "none") */
  crop: { rect: [number, number, number, number]; angle: number } | null
  /** "stored" | "estimated" (tilt) | "faces" | "saliency" (subject) | "none" */
  source: 'stored' | 'estimated' | 'faces' | 'saliency' | 'none'
  tilt_deg: number | null
  confidence: number | null
  /** straighten: |tilt| is inside the dead zone, the photo counts as level */
  level: boolean
}

export interface SyncBody {
  from_id: number
  to_ids: number[]
  include: EditSection[]
  adaptive?: boolean
}

export interface Preset {
  id: string
  /** built-in presets carry an i18n key such as `preset.film_warm` */
  name: string
  builtin: boolean
  stack: EditStack
}

/** Tone statistics (sRGB-encoded luminance 0..1) measured by the adaptive preset solver. */
export interface ToneStats {
  median: number
  mean: number
  p01: number
  p99: number
  /** share of pixels at or above 250/255 */
  clipped: number
  face_median?: number
  face_clipped?: number
}

/** `POST /api/edits/{id}/preset`: a preset fitted to the photo at a strength (nothing saved). */
export interface PresetApplied {
  preset_id: string
  /** 0..1.5 */
  amount: number
  /** built-ins are fitted to the photo; user presets are only scaled */
  adaptive: boolean
  stack: EditStack
  fit?: { exposure: number; protection: number; satisfied: boolean; before: ToneStats; after: ToneStats }
}

export interface PreviewBody {
  photo_id: number
  stack?: EditStack
  long_edge?: number
  original?: boolean
}
export interface PreviewResult {
  blob: Blob
  renderMs: number | null
  backend: 'gpu' | 'cpu' | null
}

/** `GET /api/luts`: built-ins (`name` is an i18n key `lut.<id>`) and imported `.cube` files. */
export interface LutInfo {
  id: string
  name: string
  builtin: boolean
}

// ---- M6 (docs/api-contract-m6.md) ----

export type AssistantTool =
  | 'filter'
  | 'set_rating'
  | 'set_flag'
  | 'accept_ai'
  | 'group_keep_top'
  | 'scene_keep_top'
  | 'apply_preset'
  | 'auto_adjust'
  | 'adjust_sliders'
  | 'apply_profiles'
  | 'besttake_auto'
  | 'remove_bystanders'
  | 'export'
  | 'describe'
  | 'suggest_edits'

export type AssistantEngine = 'rules' | 'llm'

export interface AssistantStatus {
  engine: AssistantEngine
  llm_model: string | null
  vlm_model: string | null
  llm_available: boolean
  vlm_available: boolean
}

export interface AssistantContext {
  /** current filter as a /api/photos query string (no session_id) */
  filter: string
  selection: number[]
  current_photo_id: number | null
  locale: 'zh-CN' | 'en'
}

export interface PlanStep {
  tool: AssistantTool | (string & {})
  args: Record<string, unknown>
  summary: string
  affects: number
  destructive: boolean
  /** the photos the step works on, in words */
  criteria?: string | null
  large_impact?: boolean
}

export interface AssistantPlan {
  plan_id: string
  reply: string
  steps: PlanStep[]
  needs_confirmation: boolean
  engine: AssistantEngine
  unsupported: string | null
  /** a large change: execution needs `confirm: true` */
  large_impact?: boolean
  confirm_text?: string | null
  session_photos?: number
  fallback?: { code: string; message: string } | null
}

export interface AssistantResult {
  tool: string
  ok: boolean
  affected: number
  error?: string | null
  /** `suggest_edits` / `describe` payloads (client-side extension, see docs of the web UI) */
  data?: unknown
}

/** Values BEFORE the execution: enough to revert it as one undo step. */
export interface AssistantUndo {
  edits: { photo_id: number; before: EditStack }[]
  photos: { id: number; user_rating: number | null; flag: Flag; color_label: ColorLabel }[]
}

export interface EditSuggestion {
  problems: string[]
  adjust: Adjust
  reason: string
}

/** `modify_originals` = sidecar + the XMP inside original JPEGs (the only mode that rewrites originals). */
export type XmpMode = 'off' | 'sidecar' | 'modify_originals'
export type ModelSource = 'auto' | 'hf' | 'hf-mirror' | 'modelscope'
/** Hardware tier override: `auto` keeps detection. */
export type TierOverride = 'auto' | 'T0' | 'T1' | 'T2' | 'T3'
export type GroupStrictness = 'loose' | 'normal' | 'strict'
export type RenderBackend = 'auto' | 'gpu' | 'cpu'

export interface Settings {
  language: 'zh-CN' | 'en'
  theme: 'dark' | 'light' | 'system'
  analysis: { default_profile: AnalysisProfile; auto_analyze_on_import: boolean; group_strictness: GroupStrictness }
  /** `consented`: the purpose explanation was accepted; no face is detected or recognised before that. */
  faces: { enabled: boolean; consented: boolean }
  privacy: { allow_network: boolean }
  models: { dir: string; source: ModelSource; tier_override: TierOverride }
  cache: { max_gb: number }
  render: { backend: RenderBackend }
  xmp_mode: XmpMode
  lan: { enabled: boolean; port: number; guest_enabled: boolean }
  roots: string[]
  assistant: { engine: 'auto' | 'rules' | 'llm' }
  /** Custom key bindings: action id -> chord (`mod+shift+z`); only differences from the defaults are stored. */
  shortcuts: Record<string, string>
}

/** Recursive partial used for `PATCH /api/settings`. */
export type SettingsPatch = {
  [K in Exclude<keyof Settings, 'shortcuts'>]?: Settings[K] extends unknown[] ? Settings[K] : Settings[K] extends object ? Partial<Settings[K]> : Settings[K]
} & {
  /** Merge patch for `shortcuts`: a chord sets it, `null` resets that action to its default. */
  shortcuts?: Record<string, string | null>
  /** Confirms switching `xmp_mode` to `modify_originals` (required by the server; never stored). */
  confirm_modify_originals?: boolean
}

// ---- data safety: catalog integrity + backups (GET /api/catalog) ----

export type CatalogState = 'checking' | 'ok' | 'damaged' | 'recovery'

export interface CatalogBackup {
  name: string
  /** auto = daily / "back up now"; replaced = the catalog a restore replaced; corrupt = an unreadable catalog moved aside */
  kind: 'auto' | 'replaced' | 'corrupt'
  /** ms */
  created_at: number
  bytes: number
}

export interface CatalogStatus {
  state: CatalogState
  problems: string[]
  moved_to: string | null
  checked_at: number | null
  restored_from: string | null
  last_backup_at: number | null
  backup_dir: string
  /** newest first */
  backups: CatalogBackup[]
}

export type CacheKind = 'thumbs' | 'previews' | 'masks' | 'edits' | 'gen'
export const CACHE_KINDS: CacheKind[] = ['thumbs', 'previews', 'masks', 'edits', 'gen']
export interface CacheInfo {
  bytes: number
  items: Record<CacheKind, number>
  /** The data folder (catalog, caches, settings, logs). */
  data_dir?: string
  /** Portable mode: the data folder sits next to the executable. */
  portable?: boolean
}

export interface OnboardingInfo {
  first_run: boolean
  hardware: HardwareInfo['worker']
  recommended_tier: 'T0' | 'T1' | 'T2' | 'T3'
  recommended_download_mb: number
  /** ids of the models to download for the recommended tier (optional extension; falls back to the analysis models) */
  recommended_models?: string[]
}

export type Role = 'owner' | 'guest'
export interface AuthMe {
  role: Role | null
  lan: boolean
}

export interface LanInfo {
  enabled: boolean
  urls: string[]
  qr_svg: string | null
  restart_required?: boolean
}

// ---- M8 (docs/api-contract-m8.md section C: remote AI) ----

/** Phone side: GET /api/remote/status. */
export interface RemoteStatus {
  /** A host is paired (token stored). */
  paired: boolean
  /** The paired host answered the last health probe. */
  connected: boolean
  url: string | null
  host_name: string | null
  /** Hardware tier of the host's AI worker. */
  host_tier: 'T0' | 'T1' | 'T2' | 'T3' | null
  last_error: string | null
  /** Unix seconds of the last successful contact. */
  last_seen: number | null
}

/** Phone side: POST /api/remote/connect. */
export interface RemoteConnectBody {
  url: string
  code: string
  device_name?: string
}

/** Host side: POST /api/remote/pair/start. */
export interface RemotePairStart {
  code: string
  /** Unix seconds. */
  expires_at: number
  qr_svg: string
  url: string
}

export interface RemoteDevice {
  device_id: string
  name: string
  created_at: number
  last_seen: number | null
}

// ---- Smart workflows: merge suggestions, story cull, insights, style match ----

export interface PeopleMergeSuggestion {
  person_a: number
  person_b: number
  similarity: number
}

export interface PeopleMergeSuggestionsResponse {
  suggestions: PeopleMergeSuggestion[]
}

export interface StoryCullResponse {
  photo_ids: number[]
  covered_scenes: number
  covered_people: number
}

export interface InsightsFocalBucket {
  label: string
  count: number
  blurry: number
  avg_score: number | null
}

export interface InsightsShutterBucket {
  label: string
  count: number
  blurry: number
}

export interface InsightsTip {
  kind: string
  key: string
  params: Record<string, string | number>
}

export interface SessionInsights {
  total: number
  analyzed: number
  avg_score: number | null
  issue_counts: Record<string, number>
  focal_buckets: InsightsFocalBucket[]
  shutter_buckets: InsightsShutterBucket[]
  tips: InsightsTip[]
}

export interface MatchReferenceBody {
  reference_photo_id: number
  strength?: number
}
