//! M3 routes (docs/api-contract-m3.md section B).

use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use ip_core::ip_render::Backend;
use ip_core::{
    AutoCropOut, AutoCropRequest, AutoRequest, PresetApplied, PresetApplyRequest, PresetCreate,
    PreviewRequest, SyncRequest,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{ApiJson, ApiPath, ApiQuery, ApiResult};
use crate::routes::AppState;

pub async fn get_edit(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!(st.core.get_edit(id).await?)))
}

#[derive(Deserialize)]
pub struct PutEditBody {
    stack: Value,
}

pub async fn put_edit(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
    ApiJson(b): ApiJson<PutEditBody>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!(st.core.put_edit(id, b.stack).await?)))
}

pub async fn delete_edit(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
) -> ApiResult<StatusCode> {
    st.core.delete_edit(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn render_preview(
    State(st): State<AppState>,
    ApiJson(req): ApiJson<PreviewRequest>,
) -> ApiResult<Response> {
    let p = st.core.render_preview(req).await?;
    let mut resp = Response::new(Body::from(p.jpeg));
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert("x-render-ms", HeaderValue::from(p.ms));
    h.insert(
        "x-render-backend",
        HeaderValue::from_static(match p.backend {
            Backend::Gpu => "gpu",
            Backend::Cpu => "cpu",
        }),
    );
    Ok(resp)
}

/// Serialised directly (not via `json!`/`Value`), so `f32` slider values keep their shortest
/// representation instead of widening to f64 noise like `-0.19999998807907104`.
#[derive(Serialize)]
pub struct AutoResponse {
    adjust: ip_render::Adjust,
}

pub async fn auto_edit(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
    ApiJson(req): ApiJson<AutoRequest>,
) -> ApiResult<Json<AutoResponse>> {
    Ok(Json(AutoResponse {
        adjust: st.core.auto_adjust(id, req.mode).await?,
    }))
}

#[derive(Deserialize)]
pub struct MatchReferenceRequest {
    reference_photo_id: i64,
    #[serde(default = "default_strength")]
    strength: f32,
}

fn default_strength() -> f32 {
    1.0
}

pub async fn match_reference(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
    ApiJson(req): ApiJson<MatchReferenceRequest>,
) -> ApiResult<Json<AutoResponse>> {
    Ok(Json(AutoResponse {
        adjust: st
            .core
            .match_reference(id, req.reference_photo_id, req.strength)
            .await?,
    }))
}

pub async fn auto_crop(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
    ApiJson(req): ApiJson<AutoCropRequest>,
) -> ApiResult<Json<AutoCropOut>> {
    Ok(Json(st.core.auto_crop(id, req).await?))
}

pub async fn sync_edits(
    State(st): State<AppState>,
    ApiJson(req): ApiJson<SyncRequest>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "updated": st.core.sync_edits(req).await? })))
}

pub async fn list_presets(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "presets": st.core.presets().await? })))
}

/// `GET /api/edits/{id}/presets`: presets with stacks fitted to this photo at 100 %.
pub async fn photo_presets(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "presets": st.core.photo_presets(id).await? })))
}

/// `POST /api/edits/{id}/preset`: one preset fitted to this photo at a strength (not saved).
pub async fn apply_preset(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
    ApiJson(req): ApiJson<PresetApplyRequest>,
) -> ApiResult<Json<PresetApplied>> {
    Ok(Json(st.core.apply_preset_for(id, req).await?))
}

pub async fn create_preset(
    State(st): State<AppState>,
    ApiJson(req): ApiJson<PresetCreate>,
) -> ApiResult<Response> {
    let preset = st.core.create_preset(req).await?;
    Ok((StatusCode::CREATED, Json(json!({ "preset": preset }))).into_response())
}

pub async fn delete_preset(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    st.core.delete_preset(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct LutBody {
    path: String,
}

pub async fn list_luts(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "luts": st.core.luts().await? })))
}

pub async fn import_lut(
    State(st): State<AppState>,
    ApiJson(b): ApiJson<LutBody>,
) -> ApiResult<Json<Value>> {
    let path = crate::routes::whitelisted(&st, &b.path).await?;
    Ok(Json(json!(st.core.import_lut(path).await?)))
}

#[derive(Deserialize)]
pub struct MaskParams {
    target: Option<String>,
    person_id: Option<String>,
}

pub async fn mask(
    State(st): State<AppState>,
    ApiPath(id): ApiPath<i64>,
    ApiQuery(q): ApiQuery<MaskParams>,
) -> ApiResult<Response> {
    let target = q
        .target
        .filter(|s| !s.is_empty())
        .ok_or_else(|| crate::error::ApiError::bad_request("target is required"))?;
    let person_id = match q.person_id.as_deref().filter(|s| !s.is_empty()) {
        None => None,
        Some(s) => Some(
            s.parse::<i64>()
                .map_err(|_| crate::error::ApiError::bad_request("person_id must be an integer"))?,
        ),
    };
    let png = st.core.mask_png(id, &target, person_id).await?;
    let mut resp = Response::new(Body::from(png));
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    Ok(resp)
}
