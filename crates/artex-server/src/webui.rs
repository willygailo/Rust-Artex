use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use std::path::{Component, Path, PathBuf};

/// Serves the bundled Next.js static WebUI (`web-dist/`) at runtime.
/// Resolution order: `ARTEX_WEB_DIST_DIR` -> `./web-dist` -> `<exe_dir>/web-dist`.
/// Falls back cleanly to a self-contained API-only status page if absent.
pub struct WebAssets;

const API_ONLY_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Rust-Artex — API Mode</title>
  <style>
    body { font-family: system-ui, -apple-system, sans-serif; max-width: 640px; margin: 4rem auto; padding: 0 1.25rem; color: #111; background: #fafafa; }
    .card { background: #fff; border: 1px solid #e5e7eb; border-radius: 8px; padding: 1.5rem; }
    code { background: #f3f4f6; padding: .15rem .35rem; border-radius: 4px; }
    a { color: #2563eb; text-decoration: none; }
    a:hover { text-decoration: underline; }
  </style>
</head>
<body>
  <div class="card">
    <h1>Rust-Artex Backend Running (API Mode)</h1>
    <p>No static <code>web-dist/</code> bundle is mounted. All HTTP, SSE, and <code>/mcp</code> endpoints are active.</p>
    <ul>
      <li><a href="/api/health">/api/health</a></li>
      <li><a href="/api/v2/health/db">/api/v2/health/db</a></li>
      <li><a href="/api/v2/system/schema-health">/api/v2/system/schema-health</a></li>
      <li><a href="/api/v2/plugins">/api/v2/plugins</a></li>
    </ul>
    <p>To serve a custom static frontend at runtime, place exported files in <code>./web-dist</code> or set <code>ARTEX_WEB_DIST_DIR</code>.</p>
  </div>
</body>
</html>"#;

fn resolved_web_dist_dir() -> PathBuf {
    if let Ok(v) = std::env::var("ARTEX_WEB_DIST_DIR")
        && !v.trim().is_empty()
    {
        return PathBuf::from(v);
    }
    let cwd_dir = PathBuf::from("web-dist");
    if cwd_dir.is_dir() {
        return cwd_dir;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let beside_exe = dir.join("web-dist");
        if beside_exe.is_dir() {
            return beside_exe;
        }
    }
    cwd_dir
}

fn safe_web_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel.trim_start_matches('/'));
    if p.is_absolute()
        || p.components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
    {
        return None;
    }
    Some(root.join(p))
}

/// Serves the bundled static WebUI directory at runtime (`ARTEX_WEB_DIST_DIR`, `./web-dist`, or `<exe_dir>/web-dist`),
/// falling back to a self-contained API-only status page when no static bundle is present.
pub async fn serve_webui(uri: Uri) -> Response {
    let root = resolved_web_dist_dir();
    if root.is_dir() {
        let path = uri.path().trim_start_matches('/');
        let candidates: Vec<String> = if path.is_empty() {
            vec!["index.html".into(), "dashboard/index.html".into()]
        } else if path.contains('.') {
            vec![path.to_string()]
        } else {
            vec![
                path.to_string(),
                format!("{path}/index.html"),
                format!("{path}.html"),
                "_not-found/index.html".into(),
            ]
        };

        for cand in candidates {
            let Some(full) = safe_web_join(&root, &cand) else {
                return (StatusCode::FORBIDDEN, "Forbidden").into_response();
            };
            if full.is_file()
                && let Ok(bytes) = std::fs::read(&full)
            {
                let mime = mime_guess::from_path(&cand).first_or_octet_stream();
                return (
                    StatusCode::OK,
                    [(header::CONTENT_TYPE, mime.as_ref().to_string())],
                    bytes,
                )
                    .into_response();
            }
        }
        return (StatusCode::NOT_FOUND, "Not Found").into_response();
    }

    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8".to_string())],
        API_ONLY_HTML,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal_in_static_web_join() {
        let root = Path::new("/tmp/web-dist");
        assert!(safe_web_join(root, "../secret").is_none());
        assert!(safe_web_join(root, "a/../../etc/passwd").is_none());
        assert_eq!(
            safe_web_join(root, "dashboard/index.html"),
            Some(PathBuf::from("/tmp/web-dist/dashboard/index.html"))
        );
    }

    #[tokio::test]
    async fn returns_api_only_page_when_web_dist_absent() {
        let uri: Uri = "/dashboard".parse().unwrap();
        let resp = serve_webui(uri).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), 8192).await.unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("API Mode"));
    }
}
