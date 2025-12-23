use crate::config::{AppConfig, GoogleDriveConfig};
use anyhow::{Result, anyhow};
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, Duration};

const GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GOOGLE_DRIVE_UPLOAD_URL: &str = "https://www.googleapis.com/upload/drive/v3/files";

#[derive(Debug, Clone)]
pub struct StorageProviders {
    pub google_drive: Arc<Mutex<Option<GoogleDriveProvider>>>,
}

impl StorageProviders {
    pub fn new(config: &AppConfig) -> Self {
        let google_drive = if config.google_drive.enabled && config.google_drive.refresh_token.is_some() {
            Some(GoogleDriveProvider::new(config.google_drive.clone()))
        } else {
            None
        };
        
        Self {
            google_drive: Arc::new(Mutex::new(google_drive)),
        }
    }
    
    pub fn get_oauth_credentials() -> Result<(String, String), anyhow::Error> {
        let client_id = option_env!("GOOGLE_CLIENT_ID")
            .map(|s| s.to_string())
            .or_else(|| std::env::var("GOOGLE_CLIENT_ID").ok())
            .ok_or_else(|| anyhow!(
                "GOOGLE_CLIENT_ID environment variable is not set.\n\
                For production builds: Set GOOGLE_CLIENT_ID before running 'bun run tauri build'\n\
                For development: Create a .env file with GOOGLE_CLIENT_ID=your_id"
            ))?;
        
        let client_secret = option_env!("GOOGLE_CLIENT_SECRET")
            .map(|s| s.to_string())
            .or_else(|| std::env::var("GOOGLE_CLIENT_SECRET").ok())
            .ok_or_else(|| anyhow!(
                "GOOGLE_CLIENT_SECRET environment variable is not set.\n\
                For production builds: Set GOOGLE_CLIENT_SECRET before running 'bun run tauri build'\n\
                For development: Create a .env file with GOOGLE_CLIENT_SECRET=your_secret"
            ))?;
        
        Ok((client_id, client_secret))
    }
    
    pub fn get_google_auth_url(&self, redirect_uri: &str, state: Option<&str>) -> Result<String> {
        let (client_id, _) = Self::get_oauth_credentials()?;
        
        let scope = "https://www.googleapis.com/auth/drive.file";
        let mut auth_url = url::Url::parse(GOOGLE_AUTH_URL)
            .map_err(|e| anyhow!("Invalid auth URL: {}", e))?;
        auth_url.query_pairs_mut()
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", scope)
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent");
        
        if let Some(state) = state {
            auth_url.query_pairs_mut().append_pair("state", state);
        }
        
        Ok(auth_url.to_string())
    }
    
    pub async fn set_google_auth_code(
        code: &str,
        client_id: &str,
        client_secret: &str,
        redirect_uri: &str,
    ) -> Result<(Option<String>, String, Option<SystemTime>)> {
        if client_id.is_empty() || client_secret.is_empty() {
            return Err(anyhow!("Client ID and Client Secret are required"));
        }
        
        let client = reqwest::Client::new();
        let params = [
            ("code", code),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("redirect_uri", redirect_uri),
            ("grant_type", "authorization_code"),
        ];
        
        let response = client
            .post(GOOGLE_TOKEN_URL)
            .form(&params)
            .send()
            .await?;
        
        if !response.status().is_success() {
            let error_text = response.text().await?;
            if let Ok(oauth_error) = serde_json::from_str::<OAuthErrorResponse>(&error_text) {
                let error_msg = oauth_error.error_description
                    .unwrap_or_else(|| oauth_error.error.clone());
                return Err(anyhow!("OAuth error ({}): {}", oauth_error.error, error_msg));
            }
            return Err(anyhow!("Failed to exchange code for tokens: {}", error_text));
        }
        
        let token_response: TokenResponse = response.json().await?;
        
        let expires_at = token_response.expires_in.map(|seconds| {
            SystemTime::now() + Duration::from_secs(seconds)
        });
        
        Ok((
            token_response.refresh_token,
            token_response.access_token,
            expires_at,
        ))
    }
    
    pub fn update_google_drive_provider(
        &mut self,
        config: GoogleDriveConfig,
        initial_access_token: Option<String>,
        initial_expires_at: Option<SystemTime>,
    ) {
        let provider = GoogleDriveProvider::new(config);
        
        if let Some(token) = initial_access_token {
            let token_info = TokenInfo {
                token,
                expires_at: initial_expires_at,
            };
            *provider.access_token.lock().unwrap() = Some(token_info);
        }
        
        *self.google_drive.lock().unwrap() = Some(provider);
    }
    
    pub async fn upload_file(&self, file_path: &str, provider: &str) -> Result<String> {
        self.upload_file_with_progress(file_path, provider, |_| {}).await
    }
    
    pub async fn upload_file_with_progress<F>(&self, file_path: &str, provider: &str, progress_callback: F) -> Result<String>
    where
        F: FnMut(f32) + Send,
    {
        match provider {
            "google_drive" => {
                let provider_clone = {
                    let google = self.google_drive.lock().unwrap();
                    google.clone()
                };
                if let Some(provider) = provider_clone {
                    provider.upload_file_with_progress(file_path, progress_callback).await
                } else {
                    Err(anyhow!("Google Drive not configured"))
                }
            }
            _ => Err(anyhow!("Unknown provider: {}", provider))
        }
    }
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    #[serde(rename = "access_token")]
    access_token: String,
    #[serde(rename = "refresh_token")]
    refresh_token: Option<String>,
    #[serde(rename = "expires_in")]
    expires_in: Option<u64>,
    #[serde(rename = "token_type")]
    #[allow(dead_code)]
    token_type: String,
}

#[derive(Debug, Deserialize)]
struct OAuthErrorResponse {
    error: String,
    #[serde(rename = "error_description")]
    error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GoogleDriveError {
    error: GoogleDriveErrorDetails,
}

#[derive(Debug, Deserialize)]
struct GoogleDriveErrorDetails {
    #[allow(dead_code)]
    code: u16,
    message: String,
    errors: Option<Vec<GoogleDriveErrorItem>>,
}

#[derive(Debug, Deserialize)]
struct GoogleDriveErrorItem {
    message: String,
    #[allow(dead_code)]
    domain: Option<String>,
    reason: Option<String>,
}

#[derive(Debug, Clone)]
struct TokenInfo {
    token: String,
    expires_at: Option<SystemTime>,
}

#[derive(Debug, Clone)]
pub struct GoogleDriveProvider {
    config: GoogleDriveConfig,
    access_token: Arc<Mutex<Option<TokenInfo>>>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct DriveFileResponse {
    id: String,
    #[serde(rename = "webViewLink")]
    web_view_link: Option<String>,
    #[serde(rename = "webContentLink")]
    web_content_link: Option<String>,
}

impl GoogleDriveProvider {
    fn new(config: GoogleDriveConfig) -> Self {
        Self {
            config,
            access_token: Arc::new(Mutex::new(None)),
        }
    }
    
    async fn get_access_token(&self) -> Result<String> {
        {
            let token_info = self.access_token.lock().unwrap();
            if let Some(ref info) = *token_info {
                if let Some(expires_at) = info.expires_at {
                    if SystemTime::now() < expires_at {
                        return Ok(info.token.clone());
                    }
                } else {
                    return Ok(info.token.clone());
                }
            }
        }
        
        let refresh_token = self.config.refresh_token.as_ref()
            .ok_or_else(|| anyhow!("No refresh token available"))?;
        
        let (client_id, client_secret) = StorageProviders::get_oauth_credentials()?;
        
        let client = reqwest::Client::new();
        let params = [
            ("refresh_token", refresh_token.as_str()),
            ("client_id", &client_id),
            ("client_secret", &client_secret),
            ("grant_type", "refresh_token"),
        ];
        
        let response = client
            .post(GOOGLE_TOKEN_URL)
            .form(&params)
            .send()
            .await?;
        
        if !response.status().is_success() {
            let error_text = response.text().await?;
            if let Ok(oauth_error) = serde_json::from_str::<OAuthErrorResponse>(&error_text) {
                let error_msg = oauth_error.error_description
                    .unwrap_or_else(|| oauth_error.error.clone());
                return Err(anyhow!("OAuth error ({}): {}", oauth_error.error, error_msg));
            }
            return Err(anyhow!("Failed to refresh access token: {}", error_text));
        }
        
        let token_response: TokenResponse = response.json().await?;
        
        let expires_at = token_response.expires_in.map(|seconds| {
            SystemTime::now() + Duration::from_secs(seconds)
        });
        
        let token_info = TokenInfo {
            token: token_response.access_token.clone(),
            expires_at,
        };
        
        {
            let mut cached_token = self.access_token.lock().unwrap();
            *cached_token = Some(token_info.clone());
        }
        
        Ok(token_info.token)
    }
    
    pub async fn upload_file(&self, file_path: &str) -> Result<String> {
        self.upload_file_with_progress(file_path, |_| {}).await
    }
    
    pub async fn upload_file_with_progress<F>(&self, file_path: &str, mut progress_callback: F) -> Result<String>
    where
        F: FnMut(f32) + Send,
    {
        let access_token = self.get_access_token().await?;
        
        let file_name = std::path::Path::new(file_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("recording.mov");
        
        let file_content = tokio::fs::read(file_path).await?;
        let file_size = file_content.len();
        
        let client = reqwest::Client::new();
        
        let metadata = serde_json::json!({
            "name": file_name,
            "mimeType": "video/quicktime"
        });
        
        progress_callback(0.0);
        
        let session_response = client
            .post(format!("{}?uploadType=resumable", GOOGLE_DRIVE_UPLOAD_URL))
            .header("Authorization", format!("Bearer {}", access_token))
            .header("Content-Type", "application/json; charset=UTF-8")
            .json(&metadata)
            .send()
            .await?;
        
        if !session_response.status().is_success() {
            let status = session_response.status();
            let error_text = session_response.text().await?;
            let error_msg = parse_google_drive_error(&error_text)
                .unwrap_or_else(|| format!("Failed to create upload session (HTTP {}): {}", status, error_text));
            return Err(anyhow!("{}", error_msg));
        }
        
        let session_uri = session_response
            .headers()
            .get("Location")
            .ok_or_else(|| anyhow!("No Location header in resumable upload response"))?
            .to_str()
            .map_err(|e| anyhow!("Invalid Location header: {}", e))?;
        
        progress_callback(5.0);
        
        const CHUNK_SIZE: usize = 256 * 1024;
        let mut uploaded_bytes = 0;
        let total_bytes = file_size;
        
        while uploaded_bytes < total_bytes {
            let chunk_end = std::cmp::min(uploaded_bytes + CHUNK_SIZE, total_bytes);
            let chunk = &file_content[uploaded_bytes..chunk_end];
            let chunk_len = chunk.len();
            
            let range_header = if chunk_end >= total_bytes {
                format!("bytes {}-{}/{}", uploaded_bytes, chunk_end - 1, total_bytes)
            } else {
                format!("bytes {}-{}/*", uploaded_bytes, chunk_end - 1)
            };
            
            let response = client
                .put(session_uri)
                .header("Content-Length", chunk_len.to_string())
                .header("Content-Range", range_header)
                .body(chunk.to_vec())
                .send()
                .await?;
            
            let status = response.status();
            
            if status == 308 {
                uploaded_bytes = chunk_end;
                let progress = (uploaded_bytes as f32 / total_bytes as f32) * 95.0 + 5.0;
                progress_callback(progress);
            } else if status == 200 || status == 201 {
                progress_callback(100.0);
                
                let drive_file: DriveFileResponse = response.json().await?;
                
                self.make_file_public(&drive_file.id, &access_token).await?;
                
                let shareable_link = format!("https://drive.google.com/file/d/{}/view", drive_file.id);
                return Ok(shareable_link);
            } else {
                let error_text = response.text().await?;
                let error_msg = parse_google_drive_error(&error_text)
                    .unwrap_or_else(|| format!("Upload failed at byte {} (HTTP {}): {}", uploaded_bytes, status, error_text));
                return Err(anyhow!("{}", error_msg));
            }
        }
        
        Err(anyhow!("Upload completed but no final response received"))
    }
    
    async fn make_file_public(&self, file_id: &str, access_token: &str) -> Result<()> {
        let client = reqwest::Client::new();
        
        let permission = serde_json::json!({
            "role": "reader",
            "type": "anyone"
        });
        
        let response = client
            .post(format!("https://www.googleapis.com/drive/v3/files/{}/permissions", file_id))
            .header("Authorization", format!("Bearer {}", access_token))
            .json(&permission)
            .send()
            .await?;
        
        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await?;
            let error_msg = parse_google_drive_error(&error_text)
                .unwrap_or_else(|| format!("Failed to make file public (HTTP {}): {}", status, error_text));
            return Err(anyhow!("{}", error_msg));
        }
        
        Ok(())
    }
}

fn parse_google_drive_error(error_text: &str) -> Option<String> {
    if let Ok(error) = serde_json::from_str::<GoogleDriveError>(error_text) {
        let mut msg = format!("{}", error.error.message);
        
        if let Some(errors) = error.error.errors {
            if let Some(first_error) = errors.first() {
                if first_error.message != error.error.message {
                    msg = format!("{}: {}", error.error.message, first_error.message);
                }
                if let Some(reason) = &first_error.reason {
                    msg = format!("{} ({})", msg, reason);
                }
            }
        }
        
        Some(msg)
    } else {
        None
    }
}
