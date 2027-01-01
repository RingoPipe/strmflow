use crate::api::test_support::*;
use axum::body::Body;
use axum::http::StatusCode;
use serde_json::json;
use tower::ServiceExt;

async fn setup_authed_test_app() -> (tempfile::TempDir, crate::db::Database, axum::Router, String) {
    let (tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().expect("load config");
    cfg.auth.enabled = true;
    cfg.auth.api_token = "layout-test-token".to_string();
    db.save_config(&cfg).await.expect("save auth config");
    (tmp, db, app, cfg.auth.api_token)
}

#[tokio::test]
async fn test_dashboard_layout_roundtrip_and_empty_profile_persistence() {
    let (_tmp, _db, app, token) = setup_authed_test_app().await;

    let resp = app
        .clone()
        .oneshot(build_json_request(
            "GET",
            "/api/dashboard/layout",
            Some(token.as_str()),
            Body::empty(),
        ))
        .await
        .expect("get empty dashboard layout");
    assert_eq!(resp.status(), StatusCode::OK);
    let body = read_json_body(resp).await;
    assert_eq!(body, json!({ "layout": null }));

    let payload = json!({
        "version": 1,
        "desktop": [
            { "uid": "desktop-hero", "type": "hero", "size": "L", "variant": "strip" }
        ],
        "mobile": []
    });

    let put_resp = app
        .clone()
        .oneshot(build_json_request(
            "PUT",
            "/api/dashboard/layout",
            Some(token.as_str()),
            payload.to_string(),
        ))
        .await
        .expect("put dashboard layout");
    assert_eq!(put_resp.status(), StatusCode::OK);
    let put_body = read_json_body(put_resp).await;
    assert_eq!(put_body["layout"], payload);

    let get_resp = app
        .oneshot(build_json_request(
            "GET",
            "/api/dashboard/layout",
            Some(token.as_str()),
            Body::empty(),
        ))
        .await
        .expect("get persisted dashboard layout");
    assert_eq!(get_resp.status(), StatusCode::OK);
    let get_body = read_json_body(get_resp).await;
    assert_eq!(get_body["layout"], payload);
}

#[tokio::test]
async fn test_dashboard_layout_validation_and_corrupt_kv_fallback() {
    let (_tmp, db, app, token) = setup_authed_test_app().await;

    let bad_version = json!({ "version": 2, "desktop": [], "mobile": [] });
    let resp = app
        .clone()
        .oneshot(build_json_request(
            "PUT",
            "/api/dashboard/layout",
            Some(token.as_str()),
            bad_version.to_string(),
        ))
        .await
        .expect("put bad version");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    let bad_size = json!({
        "version": 1,
        "desktop": [{ "uid": "d1", "type": "hero", "size": "XL", "variant": "aura" }],
        "mobile": []
    });
    let resp = app
        .clone()
        .oneshot(build_json_request(
            "PUT",
            "/api/dashboard/layout",
            Some(token.as_str()),
            bad_size.to_string(),
        ))
        .await
        .expect("put bad size");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    let bad_mobile_size = json!({
        "version": 1,
        "desktop": [],
        "mobile": [{ "uid": "m1", "type": "hero", "size": "M", "variant": "aura" }]
    });
    let resp = app
        .clone()
        .oneshot(build_json_request(
            "PUT",
            "/api/dashboard/layout",
            Some(token.as_str()),
            bad_mobile_size.to_string(),
        ))
        .await
        .expect("put bad mobile size");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    let dup_type = json!({
        "version": 1,
        "desktop": [
            { "uid": "d1", "type": "hero", "size": "L", "variant": "aura" },
            { "uid": "d2", "type": "hero", "size": "L", "variant": "strip" }
        ],
        "mobile": []
    });
    let resp = app
        .clone()
        .oneshot(build_json_request(
            "PUT",
            "/api/dashboard/layout",
            Some(token.as_str()),
            dup_type.to_string(),
        ))
        .await
        .expect("put duplicate widget type");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    let dup_uid = json!({
        "version": 1,
        "desktop": [
            { "uid": "same-uid", "type": "hero", "size": "L", "variant": "aura" },
            { "uid": "same-uid", "type": "attention", "size": "S", "variant": "standard" }
        ],
        "mobile": []
    });
    let resp = app
        .clone()
        .oneshot(build_json_request(
            "PUT",
            "/api/dashboard/layout",
            Some(token.as_str()),
            dup_uid.to_string(),
        ))
        .await
        .expect("put duplicate widget uid");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    let too_many: Vec<_> = (0..33)
        .map(|i| {
            json!({
                "uid": format!("u-{i}"),
                "type": format!("widget-{i}"),
                "size": "L",
                "variant": "aura"
            })
        })
        .collect();
    let resp = app
        .clone()
        .oneshot(build_json_request(
            "PUT",
            "/api/dashboard/layout",
            Some(token.as_str()),
            json!({ "version": 1, "desktop": too_many, "mobile": [] }).to_string(),
        ))
        .await
        .expect("put too many widgets");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    db.set_kv("dashboard_layout_v1", "{not valid json")
        .await
        .expect("seed corrupt kv");
    let get_resp = app
        .oneshot(build_json_request(
            "GET",
            "/api/dashboard/layout",
            Some(token.as_str()),
            Body::empty(),
        ))
        .await
        .expect("get corrupt kv fallback");
    assert_eq!(get_resp.status(), StatusCode::OK);
    let get_body = read_json_body(get_resp).await;
    assert_eq!(get_body, json!({ "layout": null }));
}

#[tokio::test]
async fn test_dashboard_layout_requires_auth_when_enabled() {
    let (_tmp, _db, app, token) = setup_authed_test_app().await;

    let unauth = app
        .clone()
        .oneshot(build_json_request(
            "GET",
            "/api/dashboard/layout",
            None,
            Body::empty(),
        ))
        .await
        .expect("unauth get layout");
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let authed = app
        .oneshot(build_json_request(
            "GET",
            "/api/dashboard/layout",
            Some(token.as_str()),
            Body::empty(),
        ))
        .await
        .expect("authed get layout");
    assert_eq!(authed.status(), StatusCode::OK);
}
