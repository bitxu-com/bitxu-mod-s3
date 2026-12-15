pub mod disks;
pub mod ui;

use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post, put},
    Form, Json, Router,
};
use chrono::{DateTime, Utc};
use disks::{AttachVirtualDiskRequest, DiskController, PublishDiskRequest};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, PathBuf};
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct S3ModuleConfig {
    pub access_key: Option<String>,
    pub secret_key: Option<String>,
    pub default_bucket: String,
    pub max_storage_gb: u64,
    pub configured_at: Option<DateTime<Utc>>,
}

impl Default for S3ModuleConfig {
    fn default() -> Self {
        Self {
            access_key: None,
            secret_key: None,
            default_bucket: "bitxu-backups".into(),
            max_storage_gb: 20,
            configured_at: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct S3RackState {
    pub data_dir: PathBuf,
    pub onboarding_webhook: Option<String>,
    pub onboarding_token: Option<String>,
    pub config: Arc<RwLock<S3ModuleConfig>>,
    pub disks: DiskController,
    pub bucket_mounts: Arc<RwLock<BTreeMap<String, PathBuf>>>,
    http: reqwest::Client,
}

impl S3RackState {
    pub fn load_or_init(
        data_dir: PathBuf,
        access_key: Option<String>,
        secret_key: Option<String>,
        onboarding_webhook: Option<String>,
        onboarding_token: Option<String>,
    ) -> Result<Self, String> {
        Self::load_or_init_with_options(
            data_dir,
            access_key,
            secret_key,
            onboarding_webhook,
            onboarding_token,
            false,
        )
    }

    pub fn load_or_init_with_options(
        data_dir: PathBuf,
        access_key: Option<String>,
        secret_key: Option<String>,
        onboarding_webhook: Option<String>,
        onboarding_token: Option<String>,
        host_mount_enabled: bool,
    ) -> Result<Self, String> {
        fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
        let cfg_path = data_dir.join(".s3-config.json");
        let mut cfg = if cfg_path.exists() {
            let raw = fs::read_to_string(&cfg_path).map_err(|e| e.to_string())?;
            serde_json::from_str::<S3ModuleConfig>(&raw).unwrap_or_default()
        } else {
            S3ModuleConfig::default()
        };
        if let Some(ak) = access_key.filter(|s| !s.trim().is_empty()) {
            cfg.access_key = Some(ak);
        }
        if let Some(sk) = secret_key.filter(|s| !s.trim().is_empty()) {
            cfg.secret_key = Some(sk);
        }
        let buckets_dir = data_dir.join("buckets");
        fs::create_dir_all(&buckets_dir).map_err(|e| e.to_string())?;
        if cfg.configured_at.is_some() {
            let _ = fs::create_dir_all(buckets_dir.join(&cfg.default_bucket));
        }
        let disks = DiskController::load_or_init(data_dir.clone(), host_mount_enabled)?;

        Ok(Self {
            data_dir,
            onboarding_webhook: onboarding_webhook.filter(|s| !s.trim().is_empty()),
            onboarding_token: onboarding_token.filter(|s| !s.trim().is_empty()),
            config: Arc::new(RwLock::new(cfg)),
            disks,
            bucket_mounts: Arc::new(RwLock::new(BTreeMap::new())),
            http: reqwest::Client::new(),
        })
    }

    pub async fn sync_bucket_mounts_from_disks(&self) {
        let active = self.disks.active_bucket_mounts().await;
        *self.bucket_mounts.write().await = active;
    }

    fn buckets_root(&self) -> PathBuf {
        self.data_dir.join("buckets")
    }

    async fn resolve_bucket_dir(&self, bucket: &str) -> PathBuf {
        if let Some(p) = self.bucket_mounts.read().await.get(bucket).cloned() {
            return p;
        }
        if let Some(p) = self.disks.active_bucket_mounts().await.get(bucket).cloned() {
            self.bucket_mounts.write().await.insert(bucket.to_string(), p.clone());
            return p;
        }
        self.buckets_root().join(bucket)
    }
}

pub fn build_server_router(state: S3RackState) -> Router {
    Router::new()
        .route("/healthz", get(|| async { StatusCode::OK }))
        .route("/", get(handle_root))
        .route("/ui", get(|| async { Html(ui::render_s3_browser_html()) }))
        .route("/ui/api/buckets", get(handle_ui_list_buckets))
        .route("/ui/api/objects/{bucket}", get(handle_s3_list_objects_json))
        .route("/api/disks", get(handle_list_disks))
        .route("/api/disks/scan", post(handle_scan_disks))
        .route("/api/disks/virtual", post(handle_attach_virtual_disk))
        .route("/api/disks/{id}/mount", post(handle_mount_disk))
        .route("/api/disks/{id}/publish", post(handle_publish_disk))
        .route("/api/disks/{id}/unmount", post(handle_unmount_disk))
        .route("/mcp", post(handle_s3_mcp_rpc))
        .route(
            "/{bucket}",
            put(handle_create_bucket)
                .get(handle_list_bucket)
                .delete(handle_delete_bucket),
        )
        .route(
            "/{bucket}/{*key}",
            put(handle_put_object)
                .get(handle_get_object)
                .head(handle_head_object)
                .delete(handle_delete_object),
        )
        .with_state(state)
}

pub fn build_onboarding_router(state: S3RackState) -> Router {
    Router::new()
        .route("/healthz", get(|| async { StatusCode::OK }))
        .route("/setup", get(handle_get_onboarding).post(handle_post_onboarding))
        .with_state(state)
}

fn sha256_hex(data: &[u8]) -> String {
    let mut s = String::with_capacity(64);
    for b in Sha256::digest(data) {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn sanitize_bucket(raw: &str) -> Result<String, String> {
    let b = raw.trim().to_ascii_lowercase();
    if b.len() < 2
        || b.len() > 63
        || !b
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err("Nom de bucket invàlid".into());
    }
    Ok(b)
}

fn sanitize_key(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim_start_matches('/');
    if trimmed.is_empty() {
        return Err("Clau d'objecte buida".into());
    }
    let mut out = PathBuf::new();
    for comp in std::path::Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s == ".s3-config.json" || s.ends_with(".part") {
                    return Err("Segment reservat".into());
                }
                out.push(seg);
            }
            _ => return Err("Clau d'objecte invàlida".into()),
        }
    }
    if out.as_os_str().is_empty() {
        return Err("Clau d'objecte buida".into());
    }
    Ok(out)
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut d = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        d |= x ^ y;
    }
    d == 0
}

async fn check_auth(state: &S3RackState, headers: &HeaderMap) -> Result<(), Response> {
    let cfg = state.config.read().await;
    let (Some(ref exp_ak), Some(ref exp_sk)) = (&cfg.access_key, &cfg.secret_key) else {
        return Ok(());
    };

    if let (Some(ak), Some(sk)) = (
        headers.get("X-Bitxu-Access-Key").and_then(|v| v.to_str().ok()),
        headers.get("X-Bitxu-Secret-Key").and_then(|v| v.to_str().ok()),
    ) {
        if constant_time_eq(ak.trim(), exp_ak) && constant_time_eq(sk.trim(), exp_sk) {
            return Ok(());
        }
    }
    if let Some(auth) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(tok) = auth.strip_prefix("Bearer ").or_else(|| auth.strip_prefix("bearer ")) {
            if constant_time_eq(tok.trim(), exp_sk) {
                return Ok(());
            }
        }
        if let Some(after) = auth.strip_prefix("AWS4-HMAC-SHA256 ") {
            for part in after.split(',') {
                if let Some(cred) = part.trim().strip_prefix("Credential=") {
                    if let Some(ak) = cred.split('/').next() {
                        if constant_time_eq(ak.trim(), exp_ak) {
                            return Ok(());
                        }
                    }
                }
            }
        }
    }

    Err((
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": "unauthorized", "message": "Cal Access Key / Secret Key vàlids" })),
    )
        .into_response())
}

fn wants_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| s.contains("application/json"))
}

fn wants_html(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| s.contains("text/html"))
}

#[derive(Debug, Clone, Serialize)]
struct BucketSummary {
    name: String,
    object_count: usize,
    total_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    disk_mount: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct ObjectEntry {
    key: String,
    size_bytes: u64,
    etag: String,
    last_modified: String,
}

fn collect_objects_recursive(dir: &std::path::Path, prefix: &str, out: &mut BTreeMap<String, ObjectEntry>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let key = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if p.is_dir() {
            collect_objects_recursive(&p, &key, out);
        } else if let Ok(meta) = fs::metadata(&p) {
            let bytes = fs::read(&p).unwrap_or_default();
            let modified: DateTime<Utc> = meta
                .modified()
                .map(DateTime::<Utc>::from)
                .unwrap_or_else(|_| Utc::now());
            out.insert(
                key.clone(),
                ObjectEntry {
                    key,
                    size_bytes: meta.len(),
                    etag: sha256_hex(&bytes),
                    last_modified: modified.to_rfc3339(),
                },
            );
        }
    }
}

async fn list_buckets(state: &S3RackState) -> Vec<BucketSummary> {
    let mut map: BTreeMap<String, (PathBuf, Option<String>)> = BTreeMap::new();
    if let Ok(rd) = fs::read_dir(state.buckets_root()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                let name = e.file_name().to_string_lossy().to_string();
                map.insert(name, (p, None));
            }
        }
    }
    let mounts = state.disks.active_bucket_mounts().await;
    for (bucket, mp) in mounts {
        map.insert(bucket, (mp.clone(), Some(mp.display().to_string())));
    }
    let mut out = Vec::new();
    for (name, (p, disk_mount)) in map {
        let mut objs = BTreeMap::new();
        collect_objects_recursive(&p, "", &mut objs);
        let total_bytes = objs.values().map(|o| o.size_bytes).sum();
        out.push(BucketSummary {
            name,
            object_count: objs.len(),
            total_bytes,
            disk_mount,
        });
    }
    out
}

async fn handle_root(State(state): State<S3RackState>, headers: HeaderMap) -> Response {
    if wants_html(&headers) {
        return Redirect::temporary("/ui").into_response();
    }
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    let buckets = list_buckets(&state).await;
    if wants_json(&headers) {
        return Json(json!({ "buckets": buckets })).into_response();
    }
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListAllMyBucketsResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Buckets>",
    );
    for b in buckets {
        xml.push_str(&format!("<Bucket><Name>{}</Name></Bucket>", b.name));
    }
    xml.push_str("</Buckets></ListAllMyBucketsResult>");
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, HeaderValue::from_static("application/xml"))],
        xml,
    )
        .into_response()
}

async fn handle_ui_list_buckets(State(state): State<S3RackState>, headers: HeaderMap) -> Response {
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    Json(json!({ "buckets": list_buckets(&state).await })).into_response()
}

async fn handle_create_bucket(
    State(state): State<S3RackState>,
    Path(bucket): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    let clean = match sanitize_bucket(&bucket) {
        Ok(b) => b,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    if let Err(e) = fs::create_dir_all(state.buckets_root().join(&clean)) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
    }
    (StatusCode::OK, Json(json!({ "created": true, "bucket": clean }))).into_response()
}

async fn handle_delete_bucket(
    State(state): State<S3RackState>,
    Path(bucket): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    let clean = match sanitize_bucket(&bucket) {
        Ok(b) => b,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let dir = state.buckets_root().join(&clean);
    if !dir.is_dir() {
        return StatusCode::NOT_FOUND.into_response();
    }
    match fs::remove_dir(&dir) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => (
            StatusCode::CONFLICT,
            Json(json!({ "error": "bucket_not_empty", "message": e.to_string() })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    #[serde(default)]
    prefix: String,
    #[serde(default)]
    delimiter: Option<String>,
}

async fn list_bucket_filtered(
    state: &S3RackState,
    bucket: &str,
    prefix: &str,
    delimiter: Option<&str>,
) -> Result<(Vec<ObjectEntry>, Vec<String>), StatusCode> {
    let dir = state.resolve_bucket_dir(bucket).await;
    if !dir.is_dir() {
        return Err(StatusCode::NOT_FOUND);
    }
    let mut all = BTreeMap::new();
    collect_objects_recursive(&dir, "", &mut all);

    let mut objs = Vec::new();
    let mut common = BTreeSet::new();
    for o in all.into_values() {
        if !o.key.starts_with(prefix) {
            continue;
        }
        if let Some(delim) = delimiter.filter(|d| !d.is_empty()) {
            let tail = &o.key[prefix.len()..];
            if let Some(pos) = tail.find(delim) {
                common.insert(format!("{}{}", prefix, &tail[..pos + delim.len()]));
                continue;
            }
        }
        objs.push(o);
    }
    Ok((objs, common.into_iter().collect()))
}

async fn handle_s3_list_objects_json(
    State(state): State<S3RackState>,
    Path(bucket): Path<String>,
    Query(q): Query<ListQuery>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    let clean = match sanitize_bucket(&bucket) {
        Ok(b) => b,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    match list_bucket_filtered(&state, &clean, &q.prefix, q.delimiter.as_deref()).await {
        Ok((objects, common_prefixes)) => Json(json!({
            "bucket": clean,
            "prefix": q.prefix,
            "common_prefixes": common_prefixes,
            "objects": objects,
        }))
        .into_response(),
        Err(sc) => sc.into_response(),
    }
}

async fn handle_list_bucket(
    State(state): State<S3RackState>,
    Path(bucket): Path<String>,
    Query(q): Query<ListQuery>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    let clean = match sanitize_bucket(&bucket) {
        Ok(b) => b,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let (objects, common_prefixes) =
        match list_bucket_filtered(&state, &clean, &q.prefix, q.delimiter.as_deref()).await {
            Ok(v) => v,
            Err(sc) => return sc.into_response(),
        };
    if wants_json(&headers) {
        return Json(json!({
            "bucket": clean,
            "prefix": q.prefix,
            "common_prefixes": common_prefixes,
            "objects": objects,
        }))
        .into_response();
    }

    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Name>{clean}</Name><Prefix>{}</Prefix><KeyCount>{}</KeyCount><IsTruncated>false</IsTruncated>",
        q.prefix,
        objects.len()
    );
    for o in &objects {
        xml.push_str(&format!(
            "<Contents><Key>{}</Key><LastModified>{}</LastModified><ETag>\"{}\"</ETag><Size>{}</Size></Contents>",
            o.key, o.last_modified, o.etag, o.size_bytes
        ));
    }
    for p in &common_prefixes {
        xml.push_str(&format!("<CommonPrefixes><Prefix>{p}</Prefix></CommonPrefixes>"));
    }
    xml.push_str("</ListBucketResult>");
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, HeaderValue::from_static("application/xml"))],
        xml,
    )
        .into_response()
}

async fn handle_put_object(
    State(state): State<S3RackState>,
    Path((bucket, key)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    let clean_bucket = match sanitize_bucket(&bucket) {
        Ok(b) => b,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let rel_key = match sanitize_key(&key) {
        Ok(k) => k,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let bucket_dir = state.resolve_bucket_dir(&clean_bucket).await;
    if !bucket_dir.is_dir() {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "no_such_bucket", "message": "Bucket no existent" })),
        )
            .into_response();
    }
    let target = bucket_dir.join(rel_key);
    if let Some(parent) = target.parent() {
        if let Err(e) = fs::create_dir_all(parent) {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
        }
    }
    let tmp = target.with_extension("part");
    if let Err(e) = fs::write(&tmp, &body) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
    }
    if let Err(e) = fs::rename(&tmp, &target) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
    }
    let etag = sha256_hex(&body);
    let mut resp = StatusCode::OK.into_response();
    if let Ok(hv) = HeaderValue::from_str(&format!("\"{etag}\"")) {
        resp.headers_mut().insert(header::ETAG, hv);
    }
    resp
}

async fn read_object(
    state: &S3RackState,
    bucket: &str,
    key: &str,
    headers: &HeaderMap,
    include_body: bool,
) -> Response {
    if let Err(r) = check_auth(state, headers).await {
        return r;
    }
    let clean_bucket = match sanitize_bucket(bucket) {
        Ok(b) => b,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let rel_key = match sanitize_key(key) {
        Ok(k) => k,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let path = state.resolve_bucket_dir(&clean_bucket).await.join(rel_key);
    let Ok(bytes) = fs::read(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let etag = sha256_hex(&bytes);
    let len = bytes.len();
    let mut resp = if include_body {
        (StatusCode::OK, bytes).into_response()
    } else {
        StatusCode::OK.into_response()
    };
    resp.headers_mut().insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&len.to_string()).unwrap(),
    );
    if let Ok(hv) = HeaderValue::from_str(&format!("\"{etag}\"")) {
        resp.headers_mut().insert(header::ETAG, hv);
    }
    resp
}

async fn handle_get_object(
    State(state): State<S3RackState>,
    Path((bucket, key)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    read_object(&state, &bucket, &key, &headers, true).await
}

async fn handle_head_object(
    State(state): State<S3RackState>,
    Path((bucket, key)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    read_object(&state, &bucket, &key, &headers, false).await
}

async fn handle_delete_object(
    State(state): State<S3RackState>,
    Path((bucket, key)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    let clean_bucket = match sanitize_bucket(&bucket) {
        Ok(b) => b,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let rel_key = match sanitize_key(&key) {
        Ok(k) => k,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let path = state.resolve_bucket_dir(&clean_bucket).await.join(rel_key);
    if !path.is_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let _ = fs::remove_file(path);
    StatusCode::NO_CONTENT.into_response()
}

async fn handle_list_disks(State(state): State<S3RackState>, headers: HeaderMap) -> Response {
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    Json(json!({ "disks": state.disks.list_disks().await })).into_response()
}

async fn handle_scan_disks(State(state): State<S3RackState>, headers: HeaderMap) -> Response {
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    let disks = state.disks.scan_host_disks().await;
    state.sync_bucket_mounts_from_disks().await;
    Json(json!({ "disks": disks })).into_response()
}

async fn handle_attach_virtual_disk(
    State(state): State<S3RackState>,
    headers: HeaderMap,
    Json(body): Json<AttachVirtualDiskRequest>,
) -> Response {
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    match state.disks.attach_virtual_disk(body).await {
        Ok(disk) => (StatusCode::CREATED, Json(json!({ "disk": disk }))).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

async fn handle_mount_disk(
    State(state): State<S3RackState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    match state.disks.mount_disk(&id).await {
        Ok(disk) => Json(json!({ "disk": disk })).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, Json(json!({ "error": e }))).into_response(),
    }
}

async fn handle_publish_disk(
    State(state): State<S3RackState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Option<Json<PublishDiskRequest>>,
) -> Response {
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    let req = body.map(|b| b.0).unwrap_or_default();
    let (ak, sk) = {
        let g = state.config.read().await;
        (g.access_key.clone(), g.secret_key.clone())
    };
    match state
        .disks
        .publish_disk(&id, &req, ak.as_deref(), sk.as_deref(), &state.http)
        .await
    {
        Ok((disk, bucket, mount_path, warning)) => {
            state.bucket_mounts.write().await.insert(bucket, mount_path);
            Json(json!({ "disk": disk, "warning": warning })).into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

#[derive(Debug, Default, Deserialize)]
struct UnmountBody {
    #[serde(default)]
    controller_url: Option<String>,
    #[serde(default)]
    controller_token: Option<String>,
}

async fn handle_unmount_disk(
    State(state): State<S3RackState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Option<Json<UnmountBody>>,
) -> Response {
    if let Err(r) = check_auth(&state, &headers).await {
        return r;
    }
    let body = body.map(|b| b.0).unwrap_or_default();
    match state
        .disks
        .unmount_disk(
            &id,
            body.controller_url.as_deref(),
            body.controller_token.as_deref(),
            &state.http,
        )
        .await
    {
        Ok((disk, prev_bucket)) => {
            if let Some(b) = prev_bucket {
                state.bucket_mounts.write().await.remove(&b);
            }
            Json(json!({ "disk": disk })).into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

async fn handle_get_onboarding() -> Html<String> {
    Html(ui::render_s3_onboarding_html("bitxu-rack-s3"))
}

#[derive(Debug, Deserialize)]
struct OnboardingForm {
    access_key: String,
    secret_key: String,
    default_bucket: String,
    #[serde(default)]
    max_storage_gb: Option<u64>,
}

async fn handle_post_onboarding(
    State(state): State<S3RackState>,
    Form(form): Form<OnboardingForm>,
) -> Response {
    let bucket = match sanitize_bucket(&form.default_bucket) {
        Ok(b) => b,
        Err(e) => return (StatusCode::BAD_REQUEST, e).into_response(),
    };
    let cfg = S3ModuleConfig {
        access_key: Some(form.access_key.trim().to_string()),
        secret_key: Some(form.secret_key.trim().to_string()),
        default_bucket: bucket.clone(),
        max_storage_gb: form.max_storage_gb.unwrap_or(20).max(1),
        configured_at: Some(Utc::now()),
    };
    let raw = serde_json::to_vec_pretty(&cfg).unwrap();
    if let Err(e) = fs::write(state.data_dir.join(".s3-config.json"), raw) {
        return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
    }
    let _ = fs::create_dir_all(state.buckets_root().join(&bucket));
    *state.config.write().await = cfg;

    if let Some(ref url) = state.onboarding_webhook {
        let mut req = state.http.post(url).json(&json!({
            "module_id": "s3",
            "default_bucket": bucket,
        }));
        if let Some(ref tok) = state.onboarding_token {
            req = req.header("X-Bitxu-Onboarding-Token", tok);
        }
        let _ = req.send().await;
    }

    Html(format!(
        "<html><body style='font-family:sans-serif;background:#0b1220;color:#e2e8f0;padding:40px;'><h1>Bitxu S3 Vault configurat</h1><p>Bucket per defecte <strong>{bucket}</strong> creat. El pod d'onboarding es tancarà automàticament.</p></body></html>"
    ))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct McpRpcReq {
    #[serde(default)]
    id: Option<serde_json::Value>,
    method: String,
    #[serde(default)]
    params: serde_json::Value,
}

async fn handle_s3_mcp_rpc(
    State(state): State<S3RackState>,
    headers: HeaderMap,
    Json(req): Json<McpRpcReq>,
) -> Response {
    if let Ok(expected) = std::env::var("BITXU_MCP_TOKEN") {
        let exp = expected.trim();
        if !exp.is_empty() {
            let got = headers
                .get("X-Bitxu-Mcp-Token")
                .or_else(|| headers.get("X-Bitxu-Mesh-Token"))
                .and_then(|v| v.to_str().ok())
                .map(str::trim);
            if got != Some(exp) {
                return StatusCode::UNAUTHORIZED.into_response();
            }
        }
    }

    let Some(id) = req.id else {
        return StatusCode::NO_CONTENT.into_response();
    };
    let result: Result<serde_json::Value, (i32, String)> = match req.method.as_str() {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "bitxu-mod-s3", "version": env!("CARGO_PKG_VERSION") }
        })),
        "tools/list" => Ok(json!({
            "tools": [
                {
                    "name": "s3_rack_health",
                    "description": "Comprova la salut del magatzem S3 al rack i del controlador de discs USB/SATA/NVMe.",
                    "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
                    "annotations": { "readOnlyHint": true }
                },
                {
                    "name": "list_rack_disks",
                    "description": "Llista els discs físics o virtuals detectats, muntats i publicats al clúster.",
                    "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
                    "annotations": { "readOnlyHint": true }
                },
                {
                    "name": "list_s3_buckets",
                    "description": "Llista tots els buckets S3 amb recompte d'objectes, mida total i muntatge.",
                    "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
                    "annotations": { "readOnlyHint": true }
                },
                {
                    "name": "list_bucket_objects",
                    "description": "Llista els objectes i backups Zero-Knowledge dins d'un bucket S3.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "bucket": { "type": "string" },
                            "prefix": { "type": "string" }
                        },
                        "required": ["bucket"]
                    },
                    "annotations": { "readOnlyHint": true }
                }
            ]
        })),
        "tools/call" => {
            let tool = req.params.get("name").and_then(serde_json::Value::as_str).unwrap_or("");
            let args = req.params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match tool {
                "s3_rack_health" => {
                    let disks = state.disks.list_disks().await;
                    let buckets = list_buckets(&state).await;
                    let published = disks.iter().filter(|d| d.published_to_cluster).count();
                    let payload = json!({
                        "status": "healthy",
                        "module_id": "s3",
                        "disks_total": disks.len(),
                        "disks_published": published,
                        "buckets_total": buckets.len(),
                    });
                    Ok(json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&payload).unwrap() }] }))
                }
                "list_rack_disks" => {
                    let disks = state.disks.list_disks().await;
                    Ok(json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&disks).unwrap() }] }))
                }
                "list_s3_buckets" => {
                    let buckets = list_buckets(&state).await;
                    Ok(json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&buckets).unwrap() }] }))
                }
                "list_bucket_objects" => {
                    let bucket = args.get("bucket").and_then(serde_json::Value::as_str).unwrap_or("");
                    let prefix = args.get("prefix").and_then(serde_json::Value::as_str).unwrap_or("");
                    match sanitize_bucket(bucket) {
                        Err(e) => Err((-32602, e)),
                        Ok(clean) => match list_bucket_filtered(&state, &clean, prefix, None).await {
                            Ok((objs, _)) => Ok(json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&objs).unwrap() }] })),
                            Err(sc) => Err((-32000, format!("Bucket '{clean}': HTTP {sc}"))),
                        },
                    }
                }
                other => Err((-32602, format!("Eina MCP desconeguda: {other}"))),
            }
        }
        other => Err((-32601, format!("Mètode MCP no suportat: {other}"))),
    };
    let resp = match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, msg)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg } }),
    };
    (StatusCode::OK, Json(resp)).into_response()
}

pub async fn announce_mcp_to_controller(
    controller_url: &str,
    public_mcp_url: &str,
    token: Option<&str>,
) -> bool {
    let ep = format!("{}/api/agent/mcp/announce", controller_url.trim_end_matches('/'));
    let mut req = reqwest::Client::new().post(&ep).json(&json!({
        "module_id": "s3",
        "name": "Bitxu S3 Vault & Disk Controller MCP",
        "namespace": "mod-s3",
        "mcp_url": public_mcp_url,
        "capabilities": ["s3", "usb_disks", "storage", "health"],
        "health_tool": "s3_rack_health",
        "tools": [
            { "name": "s3_rack_health", "description": "Estat S3 i controlador de discs", "mutating": false, "risk_level": "read" },
            { "name": "list_rack_disks", "description": "Llista discs USB/SATA/NVMe", "mutating": false, "risk_level": "read" },
            { "name": "list_s3_buckets", "description": "Llista buckets S3", "mutating": false, "risk_level": "read" },
            { "name": "list_bucket_objects", "description": "Llista fitxers d'un bucket S3", "mutating": false, "risk_level": "read" }
        ]
    }));
    if let Some(tok) = token.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header("X-Bitxu-Mcp-Token", tok).header("X-Bitxu-Mesh-Token", tok);
    }
    req.send().await.map(|r| r.status().is_success()).unwrap_or(false)
}
