use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use crate::models::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use std::path::Path;

#[test]
fn is_safe_raster_image_content_type_rejects_svg_and_octet_stream() {
    for safe in [
        "image/jpeg",
        "image/png",
        "image/webp",
        "image/gif",
        "image/avif",
        "IMAGE/PNG; charset=binary",
    ] {
        assert!(
            is_safe_raster_image_content_type(safe),
            "{} should be treated as a safe raster image",
            safe
        );
    }
    for unsafe_ct in [
        "image/svg+xml",
        "image/svg+xml; charset=utf-8",
        "application/octet-stream",
        "text/html",
        "application/javascript",
        "",
    ] {
        assert!(
            !is_safe_raster_image_content_type(unsafe_ct),
            "{} must not be treated as a safe raster image",
            unsafe_ct
        );
    }
}

#[tokio::test]
async fn fm_raw_file_sandboxes_svg_and_preserves_raster_images() {
    use tower::ServiceExt;

    let tmp = tempfile::Builder::new()
        .prefix(&format!("strmflow-fm-raw-svg-test-{}", Uuid::new_v4()))
        .tempdir()
        .unwrap();
    let root = tmp.path();
    let data_dir = root.join("data");
    let media_dir = root.join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    let svg_body = r#"<svg xmlns="http://www.w3.org/2000/svg" data-test="inert-svg-marker"/>"#;
    let svg_lower = media_dir.join("poster.svg");
    let svg_upper = media_dir.join("BANNER.SVG");
    let html_file = media_dir.join("page.html");
    std::fs::write(&svg_lower, svg_body).unwrap();
    std::fs::write(&svg_upper, svg_body).unwrap();
    std::fs::write(&html_file, "<html><body>hello</body></html>").unwrap();

    let raster_cases = [
        ("thumb.jpg", "image/jpeg", b"\xff\xd8\xff\xe0".as_slice()),
        ("cover.jpeg", "image/jpeg", b"\xff\xd8\xff\xe1".as_slice()),
        ("logo.png", "image/png", b"\x89PNG\r\n\x1a\n".as_slice()),
        (
            "art.webp",
            "image/webp",
            b"RIFF\x00\x00\x00\x00WEBP".as_slice(),
        ),
        ("anim.gif", "image/gif", b"GIF89a".as_slice()),
    ];
    for (name, _, bytes) in &raster_cases {
        std::fs::write(media_dir.join(name), bytes).unwrap();
    }

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-media".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.allowed_local_roots = vec![media_dir.clone()];
    let app = build_router(state);

    let encode_item = |p: &Path| {
        url::form_urlencoded::byte_serialize(p.to_string_lossy().as_bytes()).collect::<String>()
    };

    // SVG (both .svg and .SVG) and non-raster files must be sandboxed and forced to download
    for non_raster in [&svg_lower, &svg_upper, &html_file] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!(
                        "/api/fm/raw?medium=local&item_id={}",
                        encode_item(non_raster)
                    ))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "raw fetch for {:?}",
            non_raster
        );

        let ctype = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert_eq!(ctype, "application/octet-stream");
        assert!(!ctype.to_ascii_lowercase().contains("image/svg+xml"));

        assert_eq!(
            resp.headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        let csp = resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert_eq!(csp, "default-src 'none'; sandbox");
        assert!(csp.contains("sandbox"));
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_DISPOSITION)
                .and_then(|v| v.to_str().ok()),
            Some("attachment")
        );
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
    }

    // Raster images keep expected MIME types, include nosniff + sandbox CSP, and omit attachment
    for (name, expected_ct, expected_bytes) in &raster_cases {
        let path = media_dir.join(name);
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!(
                        "/api/fm/raw?medium=local&item_id={}",
                        encode_item(&path)
                    ))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "raw fetch for {}", name);
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some(*expected_ct)
        );
        assert_eq!(
            resp.headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some("default-src 'none'; sandbox")
        );
        assert!(
            resp.headers().get(header::CONTENT_DISPOSITION).is_none(),
            "raster image {} should not force attachment disposition",
            name
        );
        let body = axum::body::to_bytes(resp.into_body(), 1024 * 64)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), *expected_bytes);
    }

    // Preview endpoint serves SVG safely as text and raster images as image
    let svg_preview = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/fm/preview?medium=local&item_id={}",
                    encode_item(&svg_lower)
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(svg_preview.status(), StatusCode::OK);
    let svg_preview_json: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(svg_preview.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(svg_preview_json["preview_kind"], "text");
    assert_eq!(svg_preview_json["content"], svg_body);

    let png_preview = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/fm/preview?medium=local&item_id={}",
                    encode_item(&media_dir.join("logo.png"))
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(png_preview.status(), StatusCode::OK);
    let png_preview_json: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(png_preview.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(png_preview_json["preview_kind"], "image");
}

#[test]
fn test_build_attachment_disposition_edge_cases() {
    let basic = build_attachment_disposition("movie.mkv")
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(
        basic,
        "attachment; filename=\"movie.mkv\"; filename*=UTF-8''movie%2Emkv"
    );

    let special = build_attachment_disposition("a\"b\\c;d/e\r\n\x07.txt")
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        special.starts_with("attachment; filename=\"a_b_c_d_e___.txt\"; filename*=UTF-8''"),
        "unexpected disposition: {}",
        special
    );
    assert!(!special.contains('\r') && !special.contains('\n'));

    let unicode = build_attachment_disposition("剧集 01.mkv")
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        unicode.starts_with(
            "attachment; filename=\"___01.mkv\"; filename*=UTF-8''%E5%89%A7%E9%9B%86%2001%2Emkv"
        ),
        "unexpected unicode disposition: {}",
        unicode
    );

    let empty = build_attachment_disposition("   ")
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(
        empty,
        "attachment; filename=\"download.bin\"; filename*=UTF-8''download%2Ebin"
    );

    let long_name = "x".repeat(220);
    let truncated = build_attachment_disposition(&long_name)
        .to_str()
        .unwrap()
        .to_string();
    let expected_prefix = format!("attachment; filename=\"{}\";", "x".repeat(180));
    assert!(truncated.starts_with(&expected_prefix));
}

#[test]
fn test_is_safe_raster_image_content_type_cases() {
    for safe in [
        "image/jpeg",
        "IMAGE/PNG",
        " image/webp ; charset=utf-8 ",
        "Image/Gif",
        "image/avif",
    ] {
        assert!(
            is_safe_raster_image_content_type(safe),
            "{} should be treated as safe raster image",
            safe
        );
    }
    for unsafe_ct in [
        "",
        "image/svg+xml",
        "text/html",
        "application/octet-stream",
        "image/x-icon",
    ] {
        assert!(
            !is_safe_raster_image_content_type(unsafe_ct),
            "{} must not be treated as safe raster image",
            unsafe_ct
        );
    }
}
