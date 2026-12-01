//! REST handlers (docs/api-contract-m1.md).

use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use ip_core::{
    Core, ExportRequest, FlagFilter, ImportRequest, Issue, PatchRequest, PersonMode, PersonState,
    PhotoQuery, SharpState, SortKey, COLOR_LABELS,
};
use ip_imaging::ImageFormat;
use serde::Deserialize;
use serde_json::{json, Value};
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};

use crate::error::{ApiError, ApiJson, ApiPath, ApiQuery, ApiResult};

#[derive(Clone)]
pub struct AppState {
    pub core: Arc<Core>,
    pub web_dir: Option<PathBuf>,
    pub auth: Arc<crate::auth::AuthState>,
    pub remote: Arc<crate::remote::RemoteHost>,
}

/// Resolves a client path inside the allowed roots (403 `forbidden_path` otherwise).
pub(crate) async fn whitelisted(st: &AppState, raw: &str) -> ApiResult<String> {
    if raw.trim().is_empty() {
        return Ok(raw.to_string()); // the core rejects empty paths with its own 400
    }
    if !std::path::Path::new(raw).is_absolute() && !raw.starts_with(['\\', '/']) {
        return Err(ApiError::bad_request("path must be absolute"));
    }
    Ok(st
        .auth
        .check_path(&st.core, raw)
        .await?
        .to_string_lossy()
        .into_owned())
}

pub async fn health() -> Json<Value> {
    Json(json!({"ok": true, "version": env!("CARGO_PKG_VERSION")}))
}

/// `POST /api/import` body: [`ImportRequest`] plus `exclude` (a list of globs, sub-folder paths
/// or names; `exclude[]` is accepted as the key too).
#[derive(Deserialize)]
pub struct ImportBody {
    #[serde(flatten)]
    req: ImportRequest,
    #[serde(flatten)]
    opts: ip_core::ImportOptions,
}

pub async fn import(
    State(st): State<AppState>,
    ApiJson(body): ApiJson<ImportBody>,
) -> ApiResult<Response> {
    let ImportBody { mut req, opts } = body;
    if !req.path.trim().is_empty() {
        req.path = whitelisted(&st, &req.path).await?;
    }
    let session = st.core.import_with(req, opts).await?;
    Ok((StatusCode::CREATED, Json(json!({ "session": session }))).into_response())
}

pub async fn list_sessions(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "sessions": st.core.sessions().await? })))
}

pub async fn get_session(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "session": st.core.session(id).await? })))
}

pub async fn session_devices(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "devices": st.core.devices(id).await? })))
}

pub async fn session_filter_options(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!(st.core.filter_options(id).await?)))
}

pub async fn delete_session(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
) -> ApiResult<StatusCode> {
    st.core.delete_session(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct PhotosParams {
    session_id: Option<i64>,
    rating_gte: Option<i64>,
    flag: Option<String>,
    color_label: Option<String>,
    sort: Option<String>,
    cursor: Option<String>,
    limit: Option<i64>,
    // ---- M2 (docs/api-contract-m2.md C.4)
    ai_rating_gte: Option<f64>,
    issues_none: Option<String>,
    issues_any: Option<String>,
    burst_best_only: Option<String>,
    burst_id: Option<i64>,
    scene_type: Option<String>,
    persons: Option<String>,
    person_mode: Option<String>,
    exclude_persons: Option<String>,
    person_state: Option<String>,
    include_background: Option<String>,
    faces_min: Option<i64>,
    faces_max: Option<i64>,
    // ---- M4
    has_edits: Option<String>,
    // ---- devices
    device: Option<String>,
    // ---- duplicates, events
    duplicates: Option<String>,
    event_id: Option<i64>,
    // ---- filters complete
    lens: Option<String>,
    taken_from: Option<String>,
    taken_to: Option<String>,
    tags: Option<String>,
    tag_mode: Option<String>,
    sharp: Option<String>,
    face_ids: Option<String>,
    face_similarity: Option<f64>,
    // ---- natural-language search: restrict to these photos (`GET /api/search` hits)
    ids: Option<String>,
}

impl PhotosParams {
    /// `GET /api/search` takes the photo filters but ranks the result: no sort, cursor or page
    /// size of the photo list, and no id restriction.
    pub(crate) fn clear_paging(&mut self) {
        self.sort = None;
        self.cursor = None;
        self.limit = None;
        self.ids = None;
    }

    /// Parameters of a smart collection's `query` string (no session/paging keys allowed).
    pub(crate) fn from_collection_query(q: &str) -> Result<Self, ApiError> {
        const KEYS: &[&str] = &[
            "rating_gte",
            "flag",
            "color_label",
            "sort",
            "ai_rating_gte",
            "issues_none",
            "issues_any",
            "burst_best_only",
            "burst_id",
            "scene_type",
            "persons",
            "person_mode",
            "exclude_persons",
            "person_state",
            "include_background",
            "faces_min",
            "faces_max",
            "has_edits",
            "device",
            "duplicates",
            "lens",
            "taken_from",
            "taken_to",
            "tags",
            "tag_mode",
            "sharp",
            "face_ids",
            "face_similarity",
            "session_id",
            "cursor",
        ];
        let q = q.trim().trim_start_matches('?');
        let pairs: Vec<(String, String)> = serde_urlencoded::from_str(q)
            .map_err(|e| ApiError::bad_request(format!("invalid query: {e}")))?;
        if let Some((k, _)) = pairs
            .iter()
            .find(|(k, _)| k != "limit" && !KEYS.contains(&k.as_str()))
        {
            return Err(ApiError::bad_request(format!(
                "unknown query parameter {k:?}"
            )));
        }
        let mut p: PhotosParams = serde_urlencoded::from_str(q)
            .map_err(|e| ApiError::bad_request(format!("invalid query: {e}")))?;
        if p.session_id.is_some() || p.cursor.is_some() || p.limit.is_some() {
            return Err(ApiError::bad_request(
                "query must not contain session_id, cursor or limit",
            ));
        }
        p.session_id = Some(0); // placeholder so the shared validation accepts it
        Ok(p)
    }
}

fn flag_of(name: &str, v: &Option<String>) -> Result<bool, ApiError> {
    match v.as_deref().filter(|s| !s.is_empty()) {
        None => Ok(false),
        Some("1") | Some("true") => Ok(true),
        Some("0") | Some("false") => Ok(false),
        Some(_) => Err(ApiError::bad_request(format!(
            "{name} must be 1/0/true/false"
        ))),
    }
}

/// Comma separated text values; `\,` is a literal comma and `\\` a backslash. Blank items are
/// dropped, the rest is trimmed.
pub(crate) fn csv_text(v: &Option<String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = v.as_deref().unwrap_or("").chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(n) => cur.push(n),
                None => cur.push('\\'),
            },
            ',' => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Hinnant's `days_from_civil`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A capture-time bound: milliseconds (the `taken_at` unit) or a `YYYY-MM-DD` date, which
/// covers the whole day (`end` = its last millisecond).
pub(crate) fn taken_bound(
    name: &str,
    v: &Option<String>,
    end: bool,
) -> Result<Option<i64>, ApiError> {
    let Some(t) = v.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let bad = || ApiError::bad_request(format!("{name} must be milliseconds or YYYY-MM-DD"));
    if let Ok(ms) = t.parse::<i64>() {
        return Ok(Some(ms));
    }
    let mut it = t.split('-');
    let (Some(y), Some(m), Some(d), None) = (it.next(), it.next(), it.next(), it.next()) else {
        return Err(bad());
    };
    if y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return Err(bad());
    }
    let (y, m, d) = (
        y.parse::<i64>().map_err(|_| bad())?,
        m.parse::<i64>().map_err(|_| bad())?,
        d.parse::<i64>().map_err(|_| bad())?,
    );
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let dim = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Err(bad()),
    };
    if !(1..=dim).contains(&d) {
        return Err(bad());
    }
    let start = days_from_civil(y, m, d) * 86_400_000;
    Ok(Some(if end { start + 86_400_000 - 1 } else { start }))
}

fn csv_ids(name: &str, v: &Option<String>) -> Result<Vec<i64>, ApiError> {
    v.as_deref()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<i64>()
                .map_err(|_| ApiError::bad_request(format!("{name} must be comma separated ids")))
        })
        .collect()
}

/// Validates the `/api/photos` parameters (also used to vet smart-collection queries).
pub(crate) fn photo_query(p: PhotosParams) -> Result<PhotoQuery, ApiError> {
    let session_id = p
        .session_id
        .ok_or_else(|| ApiError::bad_request("session_id is required"))?;
    if let Some(n) = p.rating_gte {
        if !(0..=5).contains(&n) {
            return Err(ApiError::bad_request("rating_gte must be 0..5"));
        }
    }
    let flag = match p.flag.as_deref().filter(|s| !s.is_empty()) {
        None => FlagFilter::Any,
        Some(s) => FlagFilter::parse(s).ok_or_else(|| {
            ApiError::bad_request("flag must be picked|rejected|unflagged|not_rejected")
        })?,
    };
    let sort = match p.sort.as_deref().filter(|s| !s.is_empty()) {
        None => SortKey::TakenAt,
        Some(s) => SortKey::parse(s).ok_or_else(|| {
            ApiError::bad_request("sort must be taken_at|-taken_at|name|rating|ai|taste")
        })?,
    };
    let color_label = p.color_label.filter(|s| !s.is_empty());
    if let Some(c) = &color_label {
        if !COLOR_LABELS.contains(&c.as_str()) {
            return Err(ApiError::bad_request("unknown color_label"));
        }
    }
    if let Some(n) = p.ai_rating_gte {
        if !(0.0..=5.0).contains(&n) {
            return Err(ApiError::bad_request("ai_rating_gte must be 0..5"));
        }
    }
    let issues_any = p
        .issues_any
        .as_deref()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            Issue::parse(s).ok_or_else(|| {
                ApiError::bad_request(
                    "issues_any must list closed_eyes|blurry|overexposed|underexposed|noisy|tilted|bystander|bad_expression",
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let person_mode = match p.person_mode.as_deref().filter(|s| !s.is_empty()) {
        None | Some("all") => PersonMode::All,
        Some("any") => PersonMode::Any,
        Some(_) => return Err(ApiError::bad_request("person_mode must be all|any")),
    };
    let person_state = p
        .person_state
        .as_deref()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            PersonState::parse(s).ok_or_else(|| {
                ApiError::bad_request("person_state must list eyes_open|smiling|looking|subject")
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    for (name, v) in [("faces_min", p.faces_min), ("faces_max", p.faces_max)] {
        if v.map(|n| n < 0).unwrap_or(false) {
            return Err(ApiError::bad_request(format!("{name} must be >= 0")));
        }
    }
    let mut devices = Vec::new();
    let mut device_none = false;
    for part in p.device.as_deref().unwrap_or("").split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if part == "none" {
            device_none = true;
        } else {
            devices.push(part.parse::<i64>().map_err(|_| {
                ApiError::bad_request("device must be comma separated ids or none")
            })?);
        }
    }
    let taken_from = taken_bound("taken_from", &p.taken_from, false)?;
    let taken_to = taken_bound("taken_to", &p.taken_to, true)?;
    if let (Some(a), Some(b)) = (taken_from, taken_to) {
        if a > b {
            return Err(ApiError::bad_request("taken_from is after taken_to"));
        }
    }
    let tags_all = match p.tag_mode.as_deref().filter(|s| !s.is_empty()) {
        None | Some("any") => false,
        Some("all") => true,
        Some(_) => return Err(ApiError::bad_request("tag_mode must be any|all")),
    };
    let sharp = match p.sharp.as_deref().filter(|s| !s.is_empty()) {
        None => None,
        Some(s) => Some(
            SharpState::parse(s)
                .ok_or_else(|| ApiError::bad_request("sharp must be sharp|blurry|unknown"))?,
        ),
    };
    if p.face_similarity.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
        return Err(ApiError::bad_request("face_similarity must be 0..1"));
    }
    let only_ids = match p.ids.as_deref() {
        None => None,
        Some(_) => {
            let ids = csv_ids("ids", &p.ids)?;
            if ids.len() > 5000 {
                return Err(ApiError::bad_request("ids takes at most 5000 photos"));
            }
            Some(ids)
        }
    };
    let face_ids = csv_ids("face_ids", &p.face_ids)?;
    if face_ids.len() > 50 {
        return Err(ApiError::bad_request("face_ids takes at most 50 faces"));
    }
    Ok(PhotoQuery {
        session_id,
        devices,
        device_none,
        lenses: csv_text(&p.lens),
        taken_from,
        taken_to,
        tags: csv_text(&p.tags),
        tags_all,
        sharp,
        face_ids,
        face_similarity: p.face_similarity,
        only_ids,
        rating_gte: p.rating_gte,
        flag,
        color_label,
        sort,
        cursor: p.cursor.filter(|s| !s.is_empty()),
        limit: p.limit,
        ai_rating_gte: p.ai_rating_gte,
        issues_none: flag_of("issues_none", &p.issues_none)?,
        issues_any,
        burst_best_only: flag_of("burst_best_only", &p.burst_best_only)?,
        burst_id: p.burst_id,
        scene_type: p.scene_type.filter(|s| !s.is_empty()),
        persons: csv_ids("persons", &p.persons)?,
        person_mode,
        exclude_persons: csv_ids("exclude_persons", &p.exclude_persons)?,
        person_state,
        include_background: flag_of("include_background", &p.include_background)?,
        faces_min: p.faces_min,
        faces_max: p.faces_max,
        has_edits: match p.has_edits.as_deref().filter(|s| !s.is_empty()) {
            None => None,
            Some(_) => Some(flag_of("has_edits", &p.has_edits)?),
        },
        duplicates: match p.duplicates.as_deref().filter(|s| !s.is_empty()) {
            None => None,
            Some(_) => Some(flag_of("duplicates", &p.duplicates)?),
        },
        event_id: p.event_id,
    })
}

/// Photo filters of `GET /api/timeline`: the parameters of `/api/photos` minus the session, paging
/// and sort (unknown keys such as `granularity` are ignored here and read by the handler).
pub(crate) fn timeline_filters(raw: &str) -> Result<PhotoQuery, ApiError> {
    let mut p: PhotosParams = serde_urlencoded::from_str(raw)
        .map_err(|e| ApiError::bad_request(format!("invalid query: {e}")))?;
    p.session_id = Some(0); // placeholder: the timeline scopes by its own `session_id`
    p.cursor = None;
    p.limit = None;
    photo_query(p)
}

pub async fn list_photos(
    State(st): State<AppState>,
    ApiQuery(p): ApiQuery<PhotosParams>,
) -> ApiResult<Json<PhotosOut>> {
    let page = st.core.photos(photo_query(p)?).await?;
    // Serialised straight from the rows (no intermediate `serde_json::Value` tree).
    Ok(Json(PhotosOut {
        photos: page.photos,
        total: page.total,
        next_cursor: page.next_cursor,
    }))
}

#[derive(serde::Serialize)]
pub struct PhotosOut {
    photos: Vec<ip_core::Photo>,
    total: i64,
    next_cursor: Option<String>,
}

pub async fn get_photo(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "photo": st.core.photo(id).await? })))
}

/// `PATCH /api/photos` body: the patch plus who decided (taste labels, docs/03 §3.3):
/// `user` (default) | `auto` (the client replaying an app decision) | `undo` (undoing one).
#[derive(Deserialize)]
pub struct PatchBody {
    #[serde(flatten)]
    req: PatchRequest,
    #[serde(default)]
    source: Option<String>,
}

pub async fn patch_photos(
    State(st): State<AppState>,
    ApiJson(b): ApiJson<PatchBody>,
) -> ApiResult<Json<Value>> {
    let source = ip_core::taste::LabelSource::parse(b.source.as_deref())?;
    let updated = st.core.patch_photos_as(b.req, source).await?;
    Ok(Json(json!({ "updated": updated })))
}

#[derive(Deserialize)]
pub struct SizeParams {
    s: Option<u32>,
    /// Version of the image (`thumb_version` of the photo row): only a versioned URL may be
    /// cached as immutable.
    v: Option<String>,
}

impl SizeParams {
    fn versioned(&self) -> bool {
        self.v.as_deref().is_some_and(|v| !v.is_empty())
    }
}

/// `Cache-Control` of a cached image: the URL's content only changes together with `v`, so a
/// versioned URL is immutable; without `v` the browser revalidates (ETag) after a minute.
/// `private`: LAN mode answers these only to authenticated clients.
fn image_cache_control(versioned: bool) -> HeaderValue {
    HeaderValue::from_static(if versioned {
        "private, max-age=31536000, immutable"
    } else {
        "private, max-age=60"
    })
}

/// Whether `candidate` (an `If-None-Match` / `If-Range` list) names `etag` (weak comparison).
fn etag_listed(candidate: &str, etag: &str) -> bool {
    let bare = |t: &str| t.trim().trim_start_matches("W/").to_string();
    let etag = bare(etag);
    candidate.trim() == "*" || candidate.split(',').any(|t| bare(t) == etag)
}

/// Validator of a cached image. The cache file name carries the photo's key, the edit hash and
/// the size, so it changes whenever the pixels do; the length guards a regenerated file. The
/// file time is NOT a safe validator on its own: clearing an edit switches back to an OLDER
/// file, which `If-Modified-Since` would call "not modified" while the browser holds the edited
/// image. The time is left out for the full-resolution cache, which stamps files on each use.
fn image_etag(path: &std::path::Path, md: &std::fs::Metadata, with_mtime: bool) -> HeaderValue {
    let mut h = blake3::Hasher::new();
    if let Some(name) = path.file_name() {
        h.update(name.as_encoded_bytes());
    }
    h.update(&md.len().to_le_bytes());
    if with_mtime {
        let t = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        h.update(&t.to_le_bytes());
    }
    let hex = h.finalize().to_hex();
    HeaderValue::from_str(&format!("\"{}\"", &hex[..32])).expect("hex is a valid header value")
}

/// Streams a cached JPEG (Content-Length, Last-Modified, Range) with an ETag and the cache
/// policy. `If-None-Match` and `If-Modified-Since` answer 304; the latter only when it echoes the
/// exact `Last-Modified` we sent (a different file can be older than the one the client holds).
pub(crate) async fn jpeg_file(
    path: PathBuf,
    versioned: bool,
    full: bool,
    mut req: Request,
) -> ApiResult<Response> {
    let md = tokio::fs::metadata(&path).await.map_err(|e| {
        tracing::error!(path = %path.display(), error = %e, "cached image is not readable");
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "cached image is not readable",
        )
    })?;
    let etag = image_etag(&path, &md, !full);
    let cache_control = image_cache_control(versioned);
    let etag_str = etag.to_str().unwrap_or_default().to_string();
    let headers = req.headers_mut();
    let none_match = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(|v| etag_listed(v, &etag_str));
    let since = headers.remove(header::IF_MODIFIED_SINCE);
    headers.remove(header::IF_UNMODIFIED_SINCE);
    if let Some(r) = headers.get(header::IF_RANGE) {
        // only our ETag is honoured; a date validator degrades to the whole file
        if r.to_str().map_or(true, |r| r.trim() != etag_str) {
            headers.remove(header::RANGE);
            headers.remove(header::IF_RANGE);
        }
    }
    let mut resp = ServeFile::new(&path)
        .oneshot(req)
        .await
        .unwrap_or_else(|e| match e {})
        .into_response();
    if !resp.status().is_success() {
        return Ok(resp);
    }
    let last_modified = resp.headers().get(header::LAST_MODIFIED).cloned();
    let not_modified = match none_match {
        Some(m) => m,
        None => matches!((&since, &last_modified), (Some(s), Some(l)) if s == l),
    };
    if not_modified {
        let mut r = Response::new(Body::empty());
        *r.status_mut() = StatusCode::NOT_MODIFIED;
        let h = r.headers_mut();
        h.insert(header::ETAG, etag);
        h.insert(header::CACHE_CONTROL, cache_control);
        if let Some(l) = last_modified {
            h.insert(header::LAST_MODIFIED, l);
        }
        return Ok(r);
    }
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    h.insert(header::ETAG, etag);
    h.insert(header::CACHE_CONTROL, cache_control);
    Ok(resp)
}

pub async fn thumb(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
    ApiQuery(q): ApiQuery<SizeParams>,
    req: Request,
) -> ApiResult<Response> {
    let path = st.core.thumb_path(id, q.s.unwrap_or(256)).await?;
    jpeg_file(path, q.versioned(), false, req).await
}

pub async fn preview(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
    ApiQuery(q): ApiQuery<SizeParams>,
    req: Request,
) -> ApiResult<Response> {
    let path = st.core.preview_path(id, q.s.unwrap_or(2048)).await?;
    jpeg_file(path, q.versioned(), false, req).await
}

/// Full-resolution image for the loupe at 100% and above: upright sRGB JPEG at the photo's own
/// pixel size (the rendered edit for edited photos). Generated on first use, then cached.
pub async fn full(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
    ApiQuery(q): ApiQuery<SizeParams>,
    req: Request,
) -> ApiResult<Response> {
    let path = st.core.full_path(id).await?;
    jpeg_file(path, q.versioned(), true, req).await
}

fn content_type(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Png => "image/png",
        ImageFormat::Webp => "image/webp",
        ImageFormat::Heif => "image/heif",
        ImageFormat::Avif => "image/avif",
        ImageFormat::Tiff => "image/tiff",
        ImageFormat::Raw => "application/octet-stream",
    }
}

/// Streams the original with HTTP Range support (tower-http `ServeFile`).
pub async fn original(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
    req: Request,
) -> ApiResult<Response> {
    let (path, format) = st.core.original(id).await?;
    let mut resp = ServeFile::new(path)
        .oneshot(req)
        .await
        .unwrap_or_else(|e| match e {})
        .into_response();
    if resp.status().is_success() {
        resp.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(content_type(format)),
        );
    }
    Ok(resp)
}

#[derive(Deserialize)]
pub struct ViewportBody {
    ids: Vec<i64>,
}

pub async fn viewport(
    State(st): State<AppState>,
    ApiJson(b): ApiJson<ViewportBody>,
) -> ApiResult<StatusCode> {
    st.core.viewport(b.ids).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/export` body: [`ExportRequest`] plus `pair_member` (`jpeg` | `raw` | `both`).
#[derive(Deserialize)]
pub struct ExportBody {
    #[serde(flatten)]
    req: ExportRequest,
    #[serde(flatten)]
    extras: ip_core::ExportExtras,
}

pub async fn export(
    State(st): State<AppState>,
    ApiJson(body): ApiJson<ExportBody>,
) -> ApiResult<Response> {
    let ExportBody { mut req, extras } = body;
    if !req.dest.trim().is_empty() {
        req.dest = whitelisted(&st, &req.dest).await?;
    }
    whitelist_watermark(&st, req.watermark.as_mut()).await?;
    let task_id = st.core.export_with(req, extras.pair_member).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "task_id": task_id }))).into_response())
}

/// The logo and font files of a watermark must lie inside the allowed folders too.
async fn whitelist_watermark(
    st: &AppState,
    wm: Option<&mut ip_core::watermark::Watermark>,
) -> ApiResult<()> {
    if let Some(wm) = wm {
        for path in [&mut wm.image_path, &mut wm.font_path]
            .into_iter()
            .flatten()
        {
            if !path.trim().is_empty() {
                *path = whitelisted(st, path).await?;
            }
        }
    }
    Ok(())
}

/// `POST /api/export/collage`: 2..30 photos combined into one image (PRD F9.5,
/// `docs/api-contract-m5.md` F.2). Answers 202 with the task id like `POST /api/export`.
pub async fn export_collage(
    State(st): State<AppState>,
    ApiJson(mut req): ApiJson<ip_core::CollageRequest>,
) -> ApiResult<Response> {
    // cheap checks first: a bad body is a 400 whatever the destination
    req.validate()?;
    req.dest = whitelisted(&st, &req.dest).await?;
    whitelist_watermark(&st, req.watermark.as_mut()).await?;
    let task_id = st.core.export_collage(req).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "task_id": task_id }))).into_response())
}

/// `GET /api/export/presets`: the export presets (the same table the assistant uses).
pub async fn export_presets() -> Json<Value> {
    Json(json!({ "presets": ip_core::export::EXPORT_PRESETS }))
}

pub async fn people_merge_suggestions(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
) -> ApiResult<Json<Value>> {
    let suggestions = st.core.merge_suggestions(id).await?;
    Ok(Json(json!({ "suggestions": suggestions })))
}

#[derive(Deserialize)]
pub struct StoryCullRequest {
    #[serde(default = "default_story_count")]
    count: usize,
}

fn default_story_count() -> usize {
    9
}

pub async fn story_cull(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
    ApiJson(req): ApiJson<StoryCullRequest>,
) -> ApiResult<Json<ip_core::StoryCullOut>> {
    Ok(Json(st.core.story_cull(id, req.count).await?))
}

pub async fn session_insights(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
) -> ApiResult<Json<ip_core::SessionInsights>> {
    Ok(Json(st.core.session_insights(id).await?))
}

/// Unknown `/api/*` -> JSON 404; everything else -> SPA from `web_dir` with `index.html` fallback.
pub async fn fallback(State(st): State<AppState>, req: Request) -> Response {
    let path = req.uri().path();
    if path == "/api" || path.starts_with("/api/") {
        return ApiError::not_found(format!("no such route: {path}")).into_response();
    }
    match &st.web_dir {
        Some(dir) => {
            let index = dir.join("index.html");
            let svc = ServeDir::new(dir).fallback(ServeFile::new(index));
            match svc.oneshot(req).await {
                Ok(resp) => resp.into_response(),
                Err(e) => match e {},
            }
        }
        None => ApiError::not_found("no web UI is configured (use --web-dir)").into_response(),
    }
}

/// Fallback of the nested `/api` router (the URI there has the `/api` prefix stripped).
pub async fn api_not_found(req: Request) -> Response {
    ApiError::not_found(format!("no such route: /api{}", req.uri().path())).into_response()
}

pub async fn method_not_allowed() -> Response {
    ApiError::new(
        StatusCode::METHOD_NOT_ALLOWED,
        "method_not_allowed",
        "method not allowed",
    )
    .into_response()
}
