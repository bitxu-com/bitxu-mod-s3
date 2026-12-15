use axum::{
    extract::Path as AxumPath,
    http::HeaderMap,
    routing::{delete as axum_delete, post},
    Json, Router,
};
use serde_json::json;
use bitxu_mod_s3::{build_onboarding_router, build_server_router, S3RackState};
use reqwest::StatusCode;
use serde_json::Value;
use std::fs;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

#[tokio::test]
async fn s3_rack_buckets_objects_prefix_navigation_ui_and_ephemeral_onboarding() {
    let tmp = std::env::temp_dir().join(format!("bitxu-mod-s3-e2e-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);

    // 1. Ephemeral onboarding server triggers controller webhook with X-Bitxu-Onboarding-Token
    let received_token: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let tok_cap = received_token.clone();
    let wh_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let wh_addr = wh_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let app = Router::new().route(
            "/api/modules/s3/onboarding/complete",
            post(move |headers: HeaderMap, Json(_b): Json<Value>| {
                let tok = headers
                    .get("X-Bitxu-Onboarding-Token")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                *tok_cap.lock().unwrap() = tok;
                async { StatusCode::OK }
            }),
        );
        axum::serve(wh_listener, app).await.unwrap();
    });

    let ob_state = S3RackState::load_or_init(
        tmp.clone(),
        None,
        None,
        Some(format!("http://{wh_addr}/api/modules/s3/onboarding/complete")),
        Some("ob-tok-s3-xyz".into()),
    )
    .unwrap();
    let ob_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ob_addr = ob_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(ob_listener, build_onboarding_router(ob_state))
            .await
            .unwrap();
    });

    let client = reqwest::Client::new();
    let ob_html = client
        .get(format!("http://{ob_addr}/setup"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(ob_html.contains("Bitxu S3 Vault"));

    let ob_submit = client
        .post(format!("http://{ob_addr}/setup"))
        .form(&[
            ("access_key", "rack-ak"),
            ("secret_key", "rack-sk-secret"),
            ("default_bucket", "bitxu-backups"),
            ("max_storage_gb", "50"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(ob_submit.status(), StatusCode::OK);
    assert_eq!(
        received_token.lock().unwrap().as_deref(),
        Some("ob-tok-s3-xyz")
    );

    // 2. Start S3 Rack Server reading .s3-config.json created by onboarding
    let srv_state = S3RackState::load_or_init(tmp.clone(), None, None, None, None).unwrap();
    let srv_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let srv_addr = srv_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(srv_listener, build_server_router(srv_state))
            .await
            .unwrap();
    });
    let base = format!("http://{srv_addr}");

    // Unauthenticated write rejected
    let unauth = client
        .put(format!("{base}/bitxu-backups/mediateca/test.bitxubak"))
        .body("cipher")
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // Authenticated S3 PUT / GET / HEAD / List with delimiter=/ + /ui browser
    let put_ok = client
        .put(format!("{base}/bitxu-backups/mediateca/mediateca-media/snap1.bitxubak"))
        .header("X-Bitxu-Access-Key", "rack-ak")
        .header("X-Bitxu-Secret-Key", "rack-sk-secret")
        .body("encrypted-payload")
        .send()
        .await
        .unwrap();
    assert_eq!(put_ok.status(), StatusCode::OK);

    let got = client
        .get(format!("{base}/bitxu-backups/mediateca/mediateca-media/snap1.bitxubak"))
        .header("X-Bitxu-Access-Key", "rack-ak")
        .header("X-Bitxu-Secret-Key", "rack-sk-secret")
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(got, "encrypted-payload");

    let list_root: Value = client
        .get(format!("{base}/bitxu-backups?list-type=2&delimiter=/"))
        .header("X-Bitxu-Access-Key", "rack-ak")
        .header("X-Bitxu-Secret-Key", "rack-sk-secret")
        .header("Accept", "application/json")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list_root["common_prefixes"], serde_json::json!(["mediateca/"]));

    let ui_html = client
        .get(format!("{base}/ui"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(ui_html.contains("Bitxu S3 Vault"));

    let ui_buckets: Value = client
        .get(format!("{base}/ui/api/buckets"))
        .header("X-Bitxu-Access-Key", "rack-ak")
        .header("X-Bitxu-Secret-Key", "rack-sk-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ui_buckets["buckets"][0]["name"], serde_json::json!("bitxu-backups"));
    assert_eq!(ui_buckets["buckets"][0]["object_count"], serde_json::json!(1));

    let del = client
        .delete(format!("{base}/bitxu-backups/mediateca/mediateca-media/snap1.bitxubak"))
        .header("X-Bitxu-Access-Key", "rack-ak")
        .header("X-Bitxu-Secret-Key", "rack-sk-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(del.status(), StatusCode::NO_CONTENT);

    // 3. USB Hard Drive Controller: attach virtual 4TB USB disk -> publish -> auto-register on bitxu-ctl -> S3 write lands directly on disk -> safe unmount
    let ctl_events: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let ev_reg = ctl_events.clone();
    let ev_del = ctl_events.clone();
    let ctl_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ctl_addr = ctl_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let app = Router::new()
            .route(
                "/api/backups/systems",
                post(move |Json(b): Json<Value>| {
                    ev_reg.lock().unwrap().push(json!({ "op": "register", "body": b }));
                    async { (StatusCode::CREATED, Json(json!({ "ok": true }))) }
                }),
            )
            .route(
                "/api/backups/systems/{id}",
                axum_delete(move |AxumPath(id): AxumPath<String>| {
                    ev_del.lock().unwrap().push(json!({ "op": "delete", "id": id }));
                    async { (StatusCode::OK, Json(json!({ "deleted": true }))) }
                }),
            );
        axum::serve(ctl_listener, app).await.unwrap();
    });

    let attach_resp = client
        .post(format!("{base}/api/disks/virtual"))
        .header("X-Bitxu-Access-Key", "rack-ak")
        .header("X-Bitxu-Secret-Key", "rack-sk-secret")
        .json(&json!({
            "id": "usb-fotos-4tb",
            "model": "Samsung T7 Shield",
            "transport": "usb",
            "size_gb": 4000,
            "label": "Casa-4TB"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(attach_resp.status(), StatusCode::CREATED);

    let pub_resp: Value = client
        .post(format!("{base}/api/disks/usb-fotos-4tb/publish"))
        .header("X-Bitxu-Access-Key", "rack-ak")
        .header("X-Bitxu-Secret-Key", "rack-sk-secret")
        .json(&json!({
            "bucket_name": "disk-usb-fotos",
            "share_in_cluster": true,
            "register_backup_system": true,
            "controller_url": format!("http://{ctl_addr}"),
            "public_s3_url": base
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(pub_resp["disk"]["published_to_cluster"], json!(true));
    assert_eq!(pub_resp["disk"]["backup_system_id"], json!("rack-s3-usb-fotos-4tb"));
    assert!(pub_resp["disk"]["k8s_storage_manifest"]
        .as_str()
        .unwrap()
        .contains("StorageClass"));

    // S3 write goes straight into mounted disk directory!
    let put_usb = client
        .put(format!("{base}/disk-usb-fotos/immich/immich-photos/snap-usb.bitxubak"))
        .header("X-Bitxu-Access-Key", "rack-ak")
        .header("X-Bitxu-Secret-Key", "rack-sk-secret")
        .body("usb-encrypted-snapshot")
        .send()
        .await
        .unwrap();
    assert_eq!(put_usb.status(), StatusCode::OK);
    let disk_file = tmp.join("disks/usb-fotos-4tb/immich/immich-photos/snap-usb.bitxubak");
    assert_eq!(fs::read_to_string(&disk_file).unwrap(), "usb-encrypted-snapshot");

    // Unmount unregisters from bitxu-ctl
    let umount = client
        .post(format!("{base}/api/disks/usb-fotos-4tb/unmount"))
        .header("X-Bitxu-Access-Key", "rack-ak")
        .header("X-Bitxu-Secret-Key", "rack-sk-secret")
        .json(&json!({ "controller_url": format!("http://{ctl_addr}") }))
        .send()
        .await
        .unwrap();
    assert_eq!(umount.status(), StatusCode::OK);

    {
        let evs = ctl_events.lock().unwrap();
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[0]["op"], json!("register"));
        assert_eq!(evs[0]["body"]["scope"], json!("local"));
        assert_eq!(evs[0]["body"]["disk_meta"]["transport"], json!("usb"));
        assert_eq!(evs[1]["op"], json!("delete"));
        assert_eq!(evs[1]["id"], json!("rack-s3-usb-fotos-4tb"));
    }

    // 4. Default MCP endpoint (/mcp JSON-RPC 2.0) + self-announce test
    let mcp_list: Value = client
        .post(format!("{base}/mcp"))
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(mcp_list["result"]["tools"].as_array().unwrap().len(), 4);

    let mcp_health: Value = client
        .post(format!("{base}/mcp"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": "s3_rack_health", "arguments": {} }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(mcp_health["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("healthy"));

    let _ = fs::remove_dir_all(&tmp);
}
