use super::super::wechat::{CachedWeChatToken, WeChatTokenKey};
use super::super::*;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::test]
async fn test_wechat_security_no_secret_leak_in_errors_or_debug() {
    // Redacted Debug on cache key and cached token
    let key = WeChatTokenKey {
        proxy: "https://qyapi.weixin.qq.com".into(),
        corpid: "corp-debug".into(),
        appsecret: "SUPER_SECRET_APPSECRET_999".into(),
    };
    let key_dbg = format!("{:?}", key);
    assert!(
        !key_dbg.contains("SUPER_SECRET_APPSECRET_999"),
        "WeChatTokenKey Debug must not leak appsecret: {}",
        key_dbg
    );
    assert!(key_dbg.contains("[REDACTED]"));

    let cached = CachedWeChatToken {
        access_token: "SUPER_SECRET_ACCESS_TOKEN_888".into(),
        expires_at: Instant::now() + Duration::from_secs(600),
    };
    let cached_dbg = format!("{:?}", cached);
    assert!(
        !cached_dbg.contains("SUPER_SECRET_ACCESS_TOKEN_888"),
        "CachedWeChatToken Debug must not leak access_token: {}",
        cached_dbg
    );
    assert!(cached_dbg.contains("[REDACTED]"));

    // Bind and immediately drop a TCP listener to get a guaranteed-refused local port
    let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed_addr = closed_listener.local_addr().unwrap();
    drop(closed_listener);
    let dead_base = format!("http://{}", closed_addr);

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(dead_base.clone());

    // get_wechat_access_token transport error must not leak corpsecret
    let wc = WeChatChannelConfig {
        enabled: true,
        mode: "app".into(),
        corpid: "corp-leak".into(),
        appsecret: "SECRET_CORPSECRET_XYZ".into(),
        proxy_url: dead_base.clone(),
        ..WeChatChannelConfig::default()
    };

    let err = dispatcher
        .send_wechat(&wc, "hello")
        .await
        .expect_err("dead port must fail");
    let err_str = err.to_string();
    assert!(
        !err_str.contains("SECRET_CORPSECRET_XYZ"),
        "gettoken transport error leaked corpsecret: {}",
        err_str
    );

    // send_wechat message/send transport error must not leak access_token
    dispatcher.wechat_token_cache.write().insert(
        WeChatTokenKey {
            proxy: dead_base.clone(),
            corpid: "corp-leak".into(),
            appsecret: "SECRET_CORPSECRET_XYZ".into(),
        },
        CachedWeChatToken {
            access_token: "SECRET_ACCESS_TOKEN_ABC".into(),
            expires_at: Instant::now() + Duration::from_secs(600),
        },
    );
    let send_err = dispatcher
        .send_wechat(&wc, "hello")
        .await
        .expect_err("dead port must fail");
    let send_err_str = send_err.to_string();
    assert!(
        !send_err_str.contains("SECRET_ACCESS_TOKEN_ABC"),
        "message/send transport error leaked access_token: {}",
        send_err_str
    );

    // webhook_bot transport error must not leak bot_webhook_key
    let bot_wc = WeChatChannelConfig {
        enabled: true,
        mode: "webhook_bot".into(),
        bot_webhook_key: "SECRET_WEBHOOK_BOT_KEY_777".into(),
        proxy_url: dead_base.clone(),
        ..WeChatChannelConfig::default()
    };
    let bot_err = dispatcher
        .send_wechat(&bot_wc, "hello")
        .await
        .expect_err("dead port must fail");
    let bot_err_str = bot_err.to_string();
    assert!(
        !bot_err_str.contains("SECRET_WEBHOOK_BOT_KEY_777"),
        "webhook_bot transport error leaked key: {}",
        bot_err_str
    );

    // Telegram transport error must not leak bot_token
    let tg = TelegramChannelConfig {
        enabled: true,
        bot_token: "SECRET_TELEGRAM_BOT_TOKEN_555".into(),
        chat_id: "12345".into(),
        ..TelegramChannelConfig::default()
    };
    let tg_err = dispatcher
        .send_telegram(&dispatcher.lan_client, &tg, "hello")
        .await
        .expect_err("dead port must fail");
    let tg_err_str = tg_err.to_string();
    assert!(
        !tg_err_str.contains("SECRET_TELEGRAM_BOT_TOKEN_555"),
        "Telegram transport error leaked bot_token: {}",
        tg_err_str
    );
}

#[tokio::test]
async fn test_wechat_token_cache_single_flight_compare_and_evict_40001_and_bounding() {
    use axum::{
        extract::Query,
        routing::{get, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let token_hits = Arc::new(AtomicUsize::new(0));
    let send_hits = Arc::new(AtomicUsize::new(0));
    let min_valid_token_gen = Arc::new(AtomicUsize::new(1));
    let (token_entered_tx, mut token_entered_rx) = tokio::sync::watch::channel(0usize);
    let (token_release_tx, token_release_rx) = tokio::sync::watch::channel(0usize);

    let app = Router::new()
        .route(
            "/cgi-bin/gettoken",
            get({
                let h = token_hits.clone();
                let entered_tx = token_entered_tx.clone();
                let release_rx = token_release_rx.clone();
                move || {
                    let h = h.clone();
                    let entered_tx = entered_tx.clone();
                    let mut release_rx = release_rx.clone();
                    async move {
                        let n = h.fetch_add(1, Ordering::SeqCst) + 1;
                        let _ = entered_tx.send(n);
                        let _ = tokio::time::timeout(
                            Duration::from_secs(5),
                            release_rx.wait_for(|&rel| rel >= n),
                        )
                        .await;
                        Json(json!({
                            "errcode": 0,
                            "errmsg": "ok",
                            "access_token": format!("tok-gen-{}", n),
                            "expires_in": 7200
                        }))
                    }
                }
            }),
        )
        .route(
            "/cgi-bin/message/send",
            post({
                let h = send_hits.clone();
                let min_gen = min_valid_token_gen.clone();
                move |Query(q): Query<HashMap<String, String>>| async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    let tok = q.get("access_token").cloned().unwrap_or_default();
                    let gen = tok
                        .strip_prefix("tok-gen-")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(0);
                    if gen < min_gen.load(Ordering::SeqCst) {
                        Json(json!({ "errcode": 40001, "errmsg": "invalid credential" }))
                    } else {
                        Json(json!({ "errcode": 0, "errmsg": "ok" }))
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{}", addr);

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let wc = WeChatChannelConfig {
        enabled: true,
        mode: "app".into(),
        corpid: "corp-sf".into(),
        appsecret: "sec-sf".into(),
        agentid: "1000002".into(),
        proxy_url: base_url.clone(),
        ..WeChatChannelConfig::default()
    };

    // Cold-cache single-flight: 6 concurrent sends must trigger only 1 /cgi-bin/gettoken call
    let mut futs = Vec::new();
    for i in 0..6 {
        let d = dispatcher.clone();
        let w = wc.clone();
        futs.push(tokio::spawn(async move {
            d.send_wechat(&w, &format!("msg-{}", i)).await
        }));
    }
    tokio::time::timeout(
        Duration::from_secs(5),
        token_entered_rx.wait_for(|&n| n >= 1),
    )
    .await
    .expect("first cold gettoken request must reach server")
    .unwrap();
    tokio::task::yield_now().await;
    let _ = token_release_tx.send(1);
    for f in futs {
        assert_eq!(f.await.unwrap().unwrap(), "企业微信应用消息推送成功");
    }
    assert_eq!(
        token_hits.load(Ordering::SeqCst),
        1,
        "6 concurrent cold sends must single-flight to exactly 1 gettoken call"
    );
    assert_eq!(send_hits.load(Ordering::SeqCst), 6);

    // Compare-and-evict: stale token must NOT evict newer cached token
    dispatcher.invalidate_wechat_token(&base_url, "corp-sf", "sec-sf", "tok-gen-0");
    assert!(
        dispatcher
            .wechat_token_cache
            .read()
            .contains_key(&WeChatTokenKey {
                proxy: base_url.clone(),
                corpid: "corp-sf".into(),
                appsecret: "sec-sf".into(),
            }),
        "invalidate_wechat_token must not evict a newer token"
    );

    // Concurrent errcode 40001 (superseded token): 4 concurrent sends fail with 40001
    // and single-flight refresh to tok-gen-2 with exactly 1 additional gettoken call.
    min_valid_token_gen.store(2, Ordering::SeqCst);
    let mut retry_futs = Vec::new();
    for i in 0..4 {
        let d = dispatcher.clone();
        let w = wc.clone();
        retry_futs.push(tokio::spawn(async move {
            d.send_wechat(&w, &format!("retry-40001-{}", i)).await
        }));
    }
    tokio::time::timeout(
        Duration::from_secs(5),
        token_entered_rx.wait_for(|&n| n >= 2),
    )
    .await
    .expect("40001 refresh gettoken request must reach server")
    .unwrap();
    tokio::task::yield_now().await;
    let _ = token_release_tx.send(2);
    for f in retry_futs {
        assert_eq!(f.await.unwrap().unwrap(), "企业微信应用消息推送成功");
    }
    assert_eq!(
        token_hits.load(Ordering::SeqCst),
        2,
        "4 concurrent 40001 retries must single-flight to exactly 1 additional gettoken call"
    );

    // Cache pruning & bounding: expired entries are pruned and live entries stay <= MAX
    {
        let mut guard = dispatcher.wechat_token_cache.write();
        guard.insert(
            WeChatTokenKey {
                proxy: base_url.clone(),
                corpid: "expired-corp".into(),
                appsecret: "expired-sec".into(),
            },
            CachedWeChatToken {
                access_token: "tok-expired".into(),
                expires_at: Instant::now()
                    .checked_sub(Duration::from_secs(10))
                    .unwrap_or_else(Instant::now),
            },
        );
        for i in 0..IntegrationDispatcher::WECHAT_TOKEN_CACHE_MAX_ENTRIES {
            guard.insert(
                WeChatTokenKey {
                    proxy: base_url.clone(),
                    corpid: format!("corp-pad-{}", i),
                    appsecret: "pad-sec".into(),
                },
                CachedWeChatToken {
                    access_token: format!("tok-pad-{}", i),
                    expires_at: Instant::now() + Duration::from_secs(100 + i as u64),
                },
            );
        }
    }
    let _ = token_release_tx.send(usize::MAX);
    let new_wc = WeChatChannelConfig {
        corpid: "corp-new-bounded".into(),
        ..wc.clone()
    };
    dispatcher
        .send_wechat(&new_wc, "bound check")
        .await
        .unwrap();
    {
        let guard = dispatcher.wechat_token_cache.read();
        assert!(
            guard.len() <= IntegrationDispatcher::WECHAT_TOKEN_CACHE_MAX_ENTRIES,
            "cache size {} exceeded max {}",
            guard.len(),
            IntegrationDispatcher::WECHAT_TOKEN_CACHE_MAX_ENTRIES
        );
        assert!(
            !guard.contains_key(&WeChatTokenKey {
                proxy: base_url.clone(),
                corpid: "expired-corp".into(),
                appsecret: "expired-sec".into(),
            }),
            "expired cache entry must be pruned on insert"
        );
    }

    server_handle.abort();
}

#[tokio::test]
async fn test_wechat_webhook_bot_retries_429_5xx_and_45009_mid_chunk_in_order() {
    use axum::{
        http::{header, StatusCode},
        routing::post,
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let delivered_chunks = Arc::new(Mutex::new(Vec::<String>::new()));
    let chunk_attempts = Arc::new(Mutex::new(HashMap::<String, usize>::new()));
    let total_hits = Arc::new(AtomicUsize::new(0));

    let app = Router::new().route(
        "/cgi-bin/webhook/send",
        post({
            let delivered = delivered_chunks.clone();
            let attempts = chunk_attempts.clone();
            let hits = total_hits.clone();
            move |Json(body): Json<serde_json::Value>| async move {
                hits.fetch_add(1, Ordering::SeqCst);
                let content = body["text"]["content"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                let tag = content
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_string();
                let n = {
                    let mut map = attempts.lock();
                    let entry = map.entry(tag.clone()).or_insert(0);
                    *entry += 1;
                    *entry
                };
                if tag.starts_with("CHUNK-1") && n == 1 {
                    return (
                        StatusCode::TOO_MANY_REQUESTS,
                        [(header::RETRY_AFTER, "0")],
                        Json(json!({ "errcode": -1, "errmsg": "too many requests" })),
                    );
                }
                if tag.starts_with("CHUNK-2") && n == 1 {
                    return (
                        StatusCode::OK,
                        [(header::RETRY_AFTER, "0")],
                        Json(json!({ "errcode": 45009, "errmsg": "api freq out of limit" })),
                    );
                }
                if tag.starts_with("CHUNK-2") && n == 2 {
                    return (
                        StatusCode::SERVICE_UNAVAILABLE,
                        [(header::RETRY_AFTER, "0")],
                        Json(json!({ "errcode": -1, "errmsg": "service unavailable" })),
                    );
                }
                delivered.lock().push(tag);
                (
                    StatusCode::OK,
                    [(header::RETRY_AFTER, "0")],
                    Json(json!({ "errcode": 0, "errmsg": "ok" })),
                )
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let wc = WeChatChannelConfig {
        enabled: true,
        mode: "webhook_bot".into(),
        bot_webhook_key: "bot-key-retry".into(),
        proxy_url: format!("http://{}", addr),
        ..WeChatChannelConfig::default()
    };

    let pad = "x".repeat(1500);
    let long_msg = format!("CHUNK-1 {}\nCHUNK-2 {}\nCHUNK-3 {}", pad, pad, pad);

    let ok = dispatcher
        .send_wechat(&wc, &long_msg)
        .await
        .expect("webhook_bot must recover from 429, 45009, and 503 mid-chunk");
    assert_eq!(ok, "企业微信群机器人推送成功");
    assert_eq!(
        *delivered_chunks.lock(),
        vec!["CHUNK-1", "CHUNK-2", "CHUNK-3"],
        "all chunks must be delivered in order after mid-chunk retries"
    );
    assert_eq!(total_hits.load(Ordering::SeqCst), 6);

    server_handle.abort();
}

#[tokio::test]
async fn test_wechat_app_retries_gettoken_5xx_and_mid_chunk_45033_while_preserving_40001_eviction()
{
    use axum::{
        extract::Query,
        http::{header, StatusCode},
        routing::{get, post},
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let token_hits = Arc::new(AtomicUsize::new(0));
    let delivered_chunks = Arc::new(Mutex::new(Vec::<String>::new()));
    let chunk_attempts = Arc::new(Mutex::new(HashMap::<String, usize>::new()));

    let app = Router::new()
        .route(
            "/cgi-bin/gettoken",
            get({
                let hits = token_hits.clone();
                move || async move {
                    let n = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    if n == 1 {
                        return (
                            StatusCode::SERVICE_UNAVAILABLE,
                            [(header::RETRY_AFTER, "0")],
                            Json(json!({ "errcode": -1, "errmsg": "temporary error" })),
                        );
                    }
                    let token_name = if n == 2 { "tok-v1" } else { "tok-v2" };
                    (
                        StatusCode::OK,
                        [(header::RETRY_AFTER, "0")],
                        Json(json!({
                            "errcode": 0,
                            "errmsg": "ok",
                            "access_token": token_name,
                            "expires_in": 7200
                        })),
                    )
                }
            }),
        )
        .route(
            "/cgi-bin/message/send",
            post({
                let delivered = delivered_chunks.clone();
                let attempts = chunk_attempts.clone();
                move |Query(q): Query<HashMap<String, String>>,
                      Json(body): Json<serde_json::Value>| async move {
                    let tok = q.get("access_token").cloned().unwrap_or_default();
                    let content = body["text"]["content"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string();
                    let tag = content
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .to_string();
                    let n = {
                        let mut map = attempts.lock();
                        let entry = map.entry(tag.clone()).or_insert(0);
                        *entry += 1;
                        *entry
                    };
                    if tag.starts_with("APP-2") && n == 1 {
                        return (
                            StatusCode::OK,
                            [(header::RETRY_AFTER, "0")],
                            Json(json!({ "errcode": 45033, "errmsg": "concurrent call limit" })),
                        );
                    }
                    if tag.starts_with("APP-3") && tok == "tok-v1" {
                        return (
                            StatusCode::OK,
                            [(header::RETRY_AFTER, "0")],
                            Json(json!({ "errcode": 40001, "errmsg": "invalid credential" })),
                        );
                    }
                    delivered.lock().push(format!("{}:{}", tag, tok));
                    (
                        StatusCode::OK,
                        [(header::RETRY_AFTER, "0")],
                        Json(json!({ "errcode": 0, "errmsg": "ok" })),
                    )
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let wc = WeChatChannelConfig {
        enabled: true,
        mode: "app".into(),
        corpid: "corp-retry".into(),
        appsecret: "sec-retry".into(),
        agentid: "1000002".into(),
        proxy_url: format!("http://{}", addr),
        ..WeChatChannelConfig::default()
    };

    let pad = "y".repeat(1500);
    let long_msg = format!("APP-1 {}\nAPP-2 {}\nAPP-3 {}", pad, pad, pad);

    let ok = dispatcher
        .send_wechat(&wc, &long_msg)
        .await
        .expect("app send must recover from gettoken 503, chunk-2 45033, and chunk-3 40001");
    assert_eq!(ok, "企业微信应用消息推送成功");
    assert_eq!(
        *delivered_chunks.lock(),
        vec!["APP-1:tok-v1", "APP-2:tok-v1", "APP-3:tok-v2"]
    );
    assert_eq!(token_hits.load(Ordering::SeqCst), 3);

    server_handle.abort();
}

#[tokio::test]
async fn test_wechat_test_probe_is_single_shot_on_http_500_for_bot_and_app() {
    use axum::{
        http::StatusCode,
        routing::{get, post},
        Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let bot_hits = Arc::new(AtomicUsize::new(0));
    let token_hits = Arc::new(AtomicUsize::new(0));
    let app_send_hits = Arc::new(AtomicUsize::new(0));

    let app = Router::new()
        .route(
            "/cgi-bin/webhook/send",
            post({
                let hits = Arc::clone(&bot_hits);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::INTERNAL_SERVER_ERROR
                }
            }),
        )
        .route(
            "/cgi-bin/gettoken",
            get({
                let hits = Arc::clone(&token_hits);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::INTERNAL_SERVER_ERROR
                }
            }),
        )
        .route(
            "/cgi-bin/message/send",
            post({
                let hits = Arc::clone(&app_send_hits);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::INTERNAL_SERVER_ERROR
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{}", addr);

    let dispatcher = IntegrationDispatcher::new().unwrap();

    let bot_wc = WeChatChannelConfig {
        enabled: true,
        mode: "webhook_bot".into(),
        bot_webhook_key: "probe-bot-key".into(),
        proxy_url: base_url.clone(),
        ..WeChatChannelConfig::default()
    };
    let bot_err = dispatcher
        .send_wechat_test(&bot_wc, "Test", "Body")
        .await
        .expect_err("HTTP 500 on webhook_bot test must fail");
    assert!(bot_err.to_string().contains("500"));
    assert_eq!(
        bot_hits.load(Ordering::SeqCst),
        1,
        "send_wechat_test (webhook_bot) must be single-shot with no retries on HTTP 500"
    );

    let app_wc = WeChatChannelConfig {
        enabled: true,
        mode: "app".into(),
        corpid: "probe-corp".into(),
        appsecret: "probe-sec".into(),
        agentid: "1000002".into(),
        proxy_url: base_url.clone(),
        ..WeChatChannelConfig::default()
    };
    let tok_err = dispatcher
        .send_wechat_test(&app_wc, "Test", "Body")
        .await
        .expect_err("HTTP 500 on gettoken test must fail");
    assert!(tok_err.to_string().contains("500"));
    assert_eq!(
        token_hits.load(Ordering::SeqCst),
        1,
        "send_wechat_test (app gettoken) must be single-shot with no retries on HTTP 500"
    );

    dispatcher.wechat_token_cache.write().insert(
        WeChatTokenKey {
            proxy: base_url,
            corpid: "probe-corp".into(),
            appsecret: "probe-sec".into(),
        },
        CachedWeChatToken {
            access_token: "cached-probe-tok".into(),
            expires_at: Instant::now() + Duration::from_secs(600),
        },
    );
    let send_err = dispatcher
        .send_wechat_test(&app_wc, "Test", "Body")
        .await
        .expect_err("HTTP 500 on message/send test must fail");
    assert!(send_err.to_string().contains("500"));
    assert_eq!(
        app_send_hits.load(Ordering::SeqCst),
        1,
        "send_wechat_test (app message/send) must be single-shot with no retries on HTTP 500"
    );

    server_handle.abort();
}

#[tokio::test]
async fn test_wechat_retry_aborts_promptly_on_shutdown() {
    use axum::{
        http::{header, StatusCode},
        routing::post,
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let hits = Arc::new(AtomicUsize::new(0));
    let first_hit = Arc::new(tokio::sync::Notify::new());
    let app = Router::new().route(
        "/cgi-bin/webhook/send",
        post({
            let hits = Arc::clone(&hits);
            let first_hit = Arc::clone(&first_hit);
            move || {
                let hits = Arc::clone(&hits);
                let first_hit = Arc::clone(&first_hit);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    first_hit.notify_one();
                    (
                        StatusCode::TOO_MANY_REQUESTS,
                        [(header::RETRY_AFTER, "5")],
                        Json(json!({ "errcode": -1, "errmsg": "slow down" })),
                    )
                }
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server_handle = super::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(shutdown_rx);

    let wc = WeChatChannelConfig {
        enabled: true,
        mode: "webhook_bot".into(),
        bot_webhook_key: "shutdown-bot-key".into(),
        proxy_url: format!("http://{}", addr),
        ..WeChatChannelConfig::default()
    };

    let trigger = tokio::spawn(async move {
        first_hit.notified().await;
        let _ = shutdown_tx.send(true);
    });
    let t0 = Instant::now();
    let err = dispatcher
        .send_wechat(&wc, "hello")
        .await
        .expect_err("shutdown during WeChat retry sleep must abort");
    let _ = trigger.await;
    let elapsed = t0.elapsed();

    assert!(
        err.to_string().contains("取消"),
        "expected cancellation error, got: {}",
        err
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(
        elapsed < Duration::from_secs(3),
        "WeChat retry sleep must abort promptly on shutdown, took {:?}",
        elapsed
    );
}

#[tokio::test]
async fn test_wechat_missing_credentials_and_gettoken_error_does_not_poison_cache() {
    use axum::{routing::get, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let token_hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new().route(
        "/cgi-bin/gettoken",
        get({
            let hits = Arc::clone(&token_hits);
            move || {
                let hits = Arc::clone(&hits);
                async move {
                    let n = hits.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        Json(json!({
                            "errcode": 40013,
                            "errmsg": "invalid corpid"
                        }))
                    } else {
                        Json(json!({
                            "errcode": 0,
                            "errmsg": "ok",
                            "access_token": "",
                            "expires_in": 7200
                        }))
                    }
                }
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = super::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let dispatcher = IntegrationDispatcher::new().unwrap();

    // Missing corpid or appsecret must fail before network call
    let missing_corp = WeChatChannelConfig {
        enabled: true,
        mode: "app".into(),
        corpid: String::new(),
        appsecret: "sec".into(),
        agentid: "1000002".into(),
        proxy_url: base_url.clone(),
        ..WeChatChannelConfig::default()
    };
    assert!(dispatcher.send_wechat(&missing_corp, "hi").await.is_err());
    assert_eq!(token_hits.load(Ordering::SeqCst), 0);

    let missing_secret = WeChatChannelConfig {
        enabled: true,
        mode: "app".into(),
        corpid: "corp-1".into(),
        appsecret: String::new(),
        agentid: "1000002".into(),
        proxy_url: base_url.clone(),
        ..WeChatChannelConfig::default()
    };
    assert!(dispatcher.send_wechat(&missing_secret, "hi").await.is_err());
    assert_eq!(token_hits.load(Ordering::SeqCst), 0);

    // Non-zero errcode and empty access_token must both fail without poisoning token cache
    let bad_resp_wc = WeChatChannelConfig {
        enabled: true,
        mode: "app".into(),
        corpid: "corp-bad-resp".into(),
        appsecret: "sec-bad-resp".into(),
        agentid: "1000002".into(),
        proxy_url: base_url.clone(),
        ..WeChatChannelConfig::default()
    };
    let err1 = dispatcher
        .send_wechat(&bad_resp_wc, "first")
        .await
        .expect_err("errcode 40013 must fail");
    assert!(err1.to_string().contains("40013"));
    assert!(dispatcher.wechat_token_cache.read().is_empty());

    let err2 = dispatcher
        .send_wechat(&bad_resp_wc, "second")
        .await
        .expect_err("empty access_token must fail");
    assert!(!err2.to_string().is_empty());
    assert!(dispatcher.wechat_token_cache.read().is_empty());
    assert_eq!(token_hits.load(Ordering::SeqCst), 2);
}
