#!/usr/bin/env python3
"""Automated WCAG 2.2 SC 1.4.3 color-contrast audit across all 12 StrmFlow tabs
in both light and dark themes using Playwright + axe-core.
"""

import json
import os
import subprocess
import sys
import time
import urllib.request
from pathlib import Path
from playwright.sync_api import sync_playwright

WEB_DIR = Path(__file__).resolve().parent.parent
AXE_JS_PATH = WEB_DIR / "node_modules" / "axe-core" / "axe.min.js"
PORT = 4179
BASE_URL = f"http://127.0.0.1:{PORT}"

TABS = [
    ("dashboard", "仪表盘"),
    ("accounts", "账号授权"),
    ("drives", "网盘与目录树"),
    ("files", "文件管理"),
    ("tasks", "同步任务"),
    ("workflows", "工作流编排"),
    ("records", "执行记录"),
    ("storage", "挂载与缓存"),
    ("emby", "媒体服务器"),
    ("notify", "消息与 Webhook"),
    ("settings", "系统设置"),
    ("logs", "运行日志"),
]

MOCK_CONFIG = {
    "auth": {"enabled": False, "username": "admin", "password": "", "api_token": ""},
    "server": {
        "public_url": "https://strmflow.example.com",
        "gd_webhook_path": "/gd-webhook",
        "gd_webhook_secret": "",
        "restrict_to_domain": False,
        "ssl_enabled": False,
        "ssl_cert_path": "",
        "ssl_key_path": "",
        "debounce_seconds": 5,
        "rclone_wait_seconds": 3,
        "fallback_poll_minutes": 15,
        "block_private_outbound": False,
        "outbound_allowlist": [],
    },
    "google": {
        "proxy_url": "",
        "qps_limit": 10,
        "list_delay_ms": 50,
        "personal_drive_alias": "MyDrive",
    },
    "oauth_draft": {
        "account_remark": "",
        "client_id": "",
        "client_secret": "",
        "redirect_uri": "http://127.0.0.1:8686/api/oauth/callback",
        "scope_mode": "readonly",
        "custom_scopes": [],
        "login_hint": "",
    },
    "logging": {
        "log_level": "info",
        "log_save_enabled": True,
        "log_dir": "./logs",
        "log_max_size_mb": 50,
        "cleanup_enabled": True,
        "retention_days": 14,
        "cleanup_cron": "0 3 * * *",
    },
    "mount_checks": [],
    "telegram": {
        "enabled": False,
        "bot_token": "",
        "chat_id": "",
        "user_whitelist": "",
        "use_google_proxy": False,
        "notify_realtime_strm": True,
        "notify_sync_task": True,
        "notify_circuit_breaker": True,
        "notify_emby_event": False,
        "filter_words": "",
    },
    "wechat": {
        "enabled": False,
        "mode": "webhook_bot",
        "corpid": "",
        "appsecret": "",
        "agentid": "",
        "touser": "@all",
        "proxy_url": "",
        "bot_webhook_key": "",
        "notify_realtime_strm": True,
        "notify_sync_task": True,
        "notify_circuit_breaker": True,
        "notify_emby_event": False,
        "filter_words": "",
    },
    "custom_notify": {
        "enabled": False,
        "name": "",
        "method": "POST",
        "url": "",
        "headers": {},
        "body_template": "",
    },
    "rclone_shared_mappings": [],
    "rclone_targets": [],
    "alist_targets": [],
    "emby_servers": [],
    "emby_webhook": {
        "callback_secret": "",
        "push_library_new_to_notify": False,
        "sync_delete_enabled": False,
        "sync_delete_exclude_dirs": "",
    },
    "outbound_webhooks": [],
    "strm_defaults": {
        "default_strm_output_root": "/strm",
        "default_strm_mode": "local",
        "default_cloud_link_type": "cd2",
        "default_cloud_base_url": "",
        "default_cloud_url_suffix": "",
        "default_strm_exts": "mkv,mp4,avi",
        "default_meta_exts": "nfo,jpg,png,srt,ass",
        "default_upload_whitelist": "",
        "default_exclude_keywords": "",
        "default_min_video_size_mb": 0,
    },
    "file_manager_roots": [],
}

MOCK_OVERVIEW = {
    "uptime_seconds": 26,
    "uptime_display": "26秒",
    "total_accounts": 0,
    "total_drives": 0,
    "active_watches": 0,
    "total_indexed_nodes": 0,
    "total_tasks": 0,
    "enabled_tasks": 0,
    "pending_approvals": 0,
}

MOCK_DASHBOARD_MEDIA = {
    "emby_connected": False,
    "emby_summaries": [],
    "latest_items": [],
    "today_added_count": 0,
    "today_deleted_count": 0,
    "recent_added": [],
    "recent_deleted": [],
}


def wait_for_server(url: str, timeout: float = 15.0) -> None:
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            with urllib.request.urlopen(url, timeout=1) as resp:
                if resp.status == 200:
                    return
        except Exception:
            time.sleep(0.2)
    raise RuntimeError(f"Preview server did not start within {timeout}s at {url}")


def mock_api_route(route):
    url = route.request.url
    path = url.split("?")[0]
    if path.endswith("/api/overview"):
        payload = MOCK_OVERVIEW
    elif path.endswith("/api/config"):
        payload = MOCK_CONFIG
    elif path.endswith("/api/dashboard/media"):
        payload = MOCK_DASHBOARD_MEDIA
    elif path.endswith("/api/pools"):
        payload = {"pools": [], "health": [], "drive_roles": []}
    elif path.endswith("/api/logs/stream"):
        route.fulfill(status=200, content_type="text/event-stream", body=": ok\n\n")
        return
    elif path.endswith("/api/logs/files"):
        payload = []
    elif path.endswith("/api/fm/roots"):
        payload = []
    elif path.endswith("/api/fm/list"):
        payload = {"entries": [], "path": "/", "total": 0}
    elif path.endswith("/api/workflows"):
        payload = []
    elif path.endswith("/api/workflow-runs"):
        payload = []
    elif path.endswith("/api/records") or path.endswith("/api/sync-records") or path.endswith("/api/activity"):
        payload = []
    else:
        payload = []
    route.fulfill(
        status=200,
        content_type="application/json",
        body=json.dumps(payload),
    )


def main() -> int:
    if not AXE_JS_PATH.exists():
        print(f"ERROR: axe-core not found at {AXE_JS_PATH}", file=sys.stderr)
        return 2

    axe_source = AXE_JS_PATH.read_text(encoding="utf-8")
    screenshot_dir = os.environ.get("AUDIT_SCREENSHOT_DIR", "")

    proc = subprocess.Popen(
        ["node", "node_modules/vite/bin/vite.js", "preview", "--port", str(PORT), "--host", "127.0.0.1"],
        cwd=str(WEB_DIR),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )

    try:
        wait_for_server(BASE_URL)
        total_violations = 0
        report = {"light": {}, "dark": {}}

        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True, args=["--no-sandbox"])
            context = browser.new_context(viewport={"width": 1440, "height": 900})
            page = context.new_page()
            page.route("**/api/**", mock_api_route)

            for theme in ("light", "dark"):
                page.goto(BASE_URL, wait_until="networkidle")
                page.evaluate("(t) => localStorage.setItem('strmflow_theme', t)", theme)
                page.reload(wait_until="networkidle")
                page.wait_for_selector("nav[aria-label='主导航']", timeout=10000)

                for tab_key, tab_label in TABS:
                    btn = page.locator("aside nav[aria-label='主导航'] button", has_text=tab_label).first
                    btn.click()
                    page.wait_for_timeout(350)

                    if screenshot_dir and tab_key == "dashboard":
                        out_path = Path(screenshot_dir) / f"dashboard-{theme}.png"
                        page.screenshot(path=str(out_path), full_page=True)

                    page.add_script_tag(content=axe_source)
                    result = page.evaluate(
                        """async () => {
                            const res = await axe.run(document, {
                                runOnly: { type: 'rule', values: ['color-contrast'] }
                            });
                            return res.violations;
                        }"""
                    )

                    nodes = []
                    for v in result:
                        for n in v.get("nodes", []):
                            nodes.append(
                                {
                                    "target": n.get("target", []),
                                    "html": n.get("html", "")[:180],
                                    "summary": n.get("failureSummary", ""),
                                }
                            )
                    report[theme][tab_key] = nodes
                    total_violations += len(nodes)
                    status = "PASS" if len(nodes) == 0 else f"FAIL ({len(nodes)})"
                    print(f"[{theme:5s}] {tab_key:10s} ({tab_label}): {status}")

            browser.close()

        out_json = os.environ.get("AUDIT_OUTPUT_JSON", "")
        if out_json:
            Path(out_json).write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")

        print(f"\nTotal color-contrast violations: {total_violations}")
        if total_violations > 0:
            for theme in ("light", "dark"):
                for tab_key, nodes in report[theme].items():
                    if nodes:
                        print(f"\n--- {theme} / {tab_key} ({len(nodes)} violations) ---")
                        for n in nodes[:10]:
                            first_line = n["summary"].replace("\n", " | ")
                            print(f"  {n['target']} :: {n['html']}")
                            print(f"    -> {first_line[:200]}")
            return 1
        return 0
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()


if __name__ == "__main__":
    sys.exit(main())
