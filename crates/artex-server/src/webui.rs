use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "../../web-dist/"]
pub struct WebAssets;

/// Serves the embedded Next.js static export (`450` files extracted from `artex`),
/// resolving App Router directory indexes cleanly.
pub async fn serve_webui(uri: Uri) -> Response {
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
        if let Some(file) = WebAssets::get(&cand) {
            let mime = mime_guess::from_path(&cand).first_or_octet_stream();
            return (
                StatusCode::OK,
                [(header::CONTENT_TYPE, mime.as_ref().to_string())],
                file.data.into_owned(),
            )
                .into_response();
        }
    }

    (StatusCode::NOT_FOUND, "Not Found").into_response()
}
