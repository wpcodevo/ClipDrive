use anyhow::{Result, anyhow};
use std::sync::Arc;
use tokio::sync::oneshot;
use axum::{
    extract::Query,
    response::Html,
    routing::get,
    Router,
};
use std::collections::HashMap;
use tokio::net::TcpListener;


pub async fn start_oauth_server() -> Result<(u16, oneshot::Receiver<Result<String>>)> {
    let (tx, rx) = oneshot::channel::<Result<String>>();
    let tx = Arc::new(std::sync::Mutex::new(Some(tx)));
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let shutdown_tx = Arc::new(std::sync::Mutex::new(Some(shutdown_tx)));
    
    let listener = TcpListener::bind("127.0.0.1:0").await
        .map_err(|e| anyhow!("Failed to bind to localhost: {}", e))?;
    
    let port = listener.local_addr()
        .map_err(|e| anyhow!("Failed to get local address: {}", e))?
        .port();
    
    let app = Router::new()
        .route("/callback", get({
            let tx_clone = tx.clone();
            let shutdown_tx_clone = shutdown_tx.clone();
            move |query: Query<HashMap<String, String>>| {
                let tx = tx_clone.clone();
                let shutdown = shutdown_tx_clone.clone();
                async move {
                    let response = handle_oauth_callback(query, tx).await;
                    if let Some(shutdown_sender) = shutdown.lock().unwrap().take() {
                        let _ = shutdown_sender.send(());
                    }
                    response
                }
            }
        }));
    
    let server = axum::serve(listener, app)
        .with_graceful_shutdown(async {
            shutdown_rx.await.ok();
        });
    
    tokio::spawn(async move {
        if let Err(e) = server.await {
            eprintln!("OAuth server error: {}", e);
        }
    });
    
    Ok((port, rx))
}

async fn handle_oauth_callback(
    Query(params): Query<HashMap<String, String>>,
    tx: Arc<std::sync::Mutex<Option<oneshot::Sender<Result<String>>>>>,
) -> Html<String> {
    if let Some(code) = params.get("code") {
        if let Some(state) = params.get("state") {
            if !state.starts_with("clipdrive_") {
                let html = r#"
                    <!DOCTYPE html>
                    <html>
                    <head><title>Error</title></head>
                    <body>
                        <h1>Error</h1>
                        <p>Invalid state parameter. Please try again.</p>
                    </body>
                    </html>
                "#;
                return Html(html.to_string());
            }
        }
        
        let html = r#"
            <!DOCTYPE html>
            <html>
            <head>
                <title>Authentication Successful</title>
                <style>
                    body {
                        font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
                        display: flex;
                        justify-content: center;
                        align-items: center;
                        height: 100vh;
                        margin: 0;
                        background: linear-gradient(135deg, #667eea 0%, #764ba2 100%);
                        color: white;
                    }
                    .container {
                        text-align: center;
                        padding: 2rem;
                        background: rgba(255, 255, 255, 0.1);
                        border-radius: 1rem;
                        backdrop-filter: blur(10px);
                    }
                    h1 { margin: 0 0 1rem 0; }
                    p { margin: 0; opacity: 0.9; }
                </style>
            </head>
            <body>
                <div class="container">
                    <h1>✓ Authentication Successful!</h1>
                    <p>You can close this window and return to ClipDrive.</p>
                </div>
            </body>
            </html>
        "#;
        
        if let Some(sender) = tx.lock().unwrap().take() {
            let _ = sender.send(Ok(code.clone()));
        }
        
        Html(html.to_string())
    } else if let Some(error) = params.get("error") {
        let error_desc = params.get("error_description")
            .map(|s| s.as_str())
            .unwrap_or("Unknown error");
        
        let html = format!(
            r#"
            <!DOCTYPE html>
            <html>
            <head>
                <title>Authentication Failed</title>
                <style>
                    body {{
                        font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
                        display: flex;
                        justify-content: center;
                        align-items: center;
                        height: 100vh;
                        margin: 0;
                        background: #dc2626;
                        color: white;
                    }}
                    .container {{
                        text-align: center;
                        padding: 2rem;
                    }}
                    h1 {{ margin: 0 0 1rem 0; }}
                    p {{ margin: 0; }}
                </style>
            </head>
            <body>
                <div class="container">
                    <h1>✗ Authentication Failed</h1>
                    <p>Error: {} - {}</p>
                    <p style="margin-top: 1rem;">Please close this window and try again.</p>
                </div>
            </body>
            </html>
        "#,
            error, error_desc
        );
        
        if let Some(sender) = tx.lock().unwrap().take() {
            let _ = sender.send(Err(anyhow!("OAuth error: {} - {}", error, error_desc)));
        }
        
        Html(html)
    } else {
        Html(r#"
            <!DOCTYPE html>
            <html>
            <head><title>Error</title></head>
            <body>
                <h1>Error</h1>
                <p>Missing authorization code or error parameter.</p>
            </body>
            </html>
        "#.to_string())
    }
}
