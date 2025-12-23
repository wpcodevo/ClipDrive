mod storage;
mod watcher;
mod config;
mod uploader;
mod oauth_server;

use tauri::{Manager, menu::{Menu, MenuItem, CheckMenuItem}, tray::{TrayIconBuilder, TrayIcon}, Emitter, WindowEvent, RunEvent};
use std::sync::{Arc, Mutex};
use storage::StorageProviders;
use config::AppConfig;

use std::collections::HashMap;
use tokio::sync::oneshot;

pub struct AppState {
    pub config: Arc<Mutex<AppConfig>>,
    pub storage_providers: Arc<Mutex<StorageProviders>>,
    pub uploader: Arc<uploader::Uploader>,
    pub confirmation_channels: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    pub tray_icon: Arc<Mutex<Option<TrayIcon>>>,
}

impl Clone for AppState {
    fn clone(&self) -> Self {
        Self {
            config: self.config.clone(),
            storage_providers: self.storage_providers.clone(),
            uploader: self.uploader.clone(),
            confirmation_channels: self.confirmation_channels.clone(),
            tray_icon: self.tray_icon.clone(),
        }
    }
}

#[tauri::command]
async fn get_config(state: tauri::State<'_, AppState>) -> Result<AppConfig, String> {
    let config = state.config.lock().unwrap();
    Ok(config.clone())
}

#[tauri::command]
async fn save_config(
    config: AppConfig,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let mut app_config = state.config.lock().unwrap();
    *app_config = config.clone();
    config.save().map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn authenticate_google_drive(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let (client_id, client_secret) = storage::StorageProviders::get_oauth_credentials()
        .map_err(|e| e.to_string())?;
    
    let (port, rx) = oauth_server::start_oauth_server().await
        .map_err(|e| format!("Failed to start OAuth server: {}", e))?;
    
    let redirect_uri = format!("http://localhost:{}/callback", port);
    let oauth_state = format!("clipdrive_{}", uuid::Uuid::new_v4().to_string().replace("-", ""));
    
    let auth_url = {
        let providers = state.storage_providers.lock().unwrap();
        providers.get_google_auth_url(&redirect_uri, Some(&oauth_state)).map_err(|e| e.to_string())?
    };
    
    std::thread::sleep(std::time::Duration::from_millis(300));
    
    if cfg!(target_os = "windows") {
        std::process::Command::new("cmd")
            .args(["/C", "start", &auth_url])
            .spawn()
            .map_err(|e| format!("Failed to open browser: {}", e))?;
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open")
            .arg(&auth_url)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {}", e))?;
    } else {
        std::process::Command::new("xdg-open")
            .arg(&auth_url)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {}", e))?;
    }
    
    let code = tokio::select! {
        result = rx => {
            match result {
                Ok(code_result) => code_result.map_err(|e| e.to_string())?,
                Err(_) => return Err("OAuth server task cancelled".to_string()),
            }
        }
        _ = tokio::time::sleep(tokio::time::Duration::from_secs(300)) => {
            return Err("OAuth callback timeout. Please try again.".to_string());
        }
    };
    
    let (refresh_token, initial_access_token, initial_expires_at) = 
        storage::StorageProviders::set_google_auth_code(
            &code,
            &client_id,
            &client_secret,
            &redirect_uri,
        )
        .await
        .map_err(|e| e.to_string())?;
    
    let updated_google_config = {
        let mut config = state.config.lock().unwrap();
        config.google_drive.refresh_token = refresh_token.clone();
        config.google_drive.enabled = true;
        let google_config = config.google_drive.clone();
        config.save().map_err(|e| e.to_string())?;
        google_config
    };
    
    {
        let mut providers = state.storage_providers.lock().unwrap();
        providers.update_google_drive_provider(
            updated_google_config,
            Some(initial_access_token),
            initial_expires_at,
        );
    }
    
    Ok(())
}

#[tauri::command]
async fn set_google_auth_code(
    code: String,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let (client_id, client_secret) = storage::StorageProviders::get_oauth_credentials()
        .map_err(|e| e.to_string())?;
    
    let redirect_uri = format!("http://localhost:8888/callback");
    
    let (refresh_token, initial_access_token, initial_expires_at) = 
        storage::StorageProviders::set_google_auth_code(
            &code,
            &client_id,
            &client_secret,
            &redirect_uri,
        )
        .await
        .map_err(|e| e.to_string())?;
    
    let updated_google_config = {
        let mut config = state.config.lock().unwrap();
        config.google_drive.refresh_token = refresh_token.clone();
        config.google_drive.enabled = true;
        let google_config = config.google_drive.clone();
        config.save().map_err(|e| e.to_string())?;
        google_config
    };
    
    {
        let mut providers = state.storage_providers.lock().unwrap();
        providers.update_google_drive_provider(
            updated_google_config,
            Some(initial_access_token),
            initial_expires_at,
        );
    }
    
    Ok(())
}

#[tauri::command]
async fn test_upload(
    path: String,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let provider_clone = {
        let config = state.config.lock().unwrap();
        let providers = state.storage_providers.lock().unwrap();
        
        if !config.enabled {
            return Err("Clip Drive is disabled".to_string());
        }
        
        match config.selected_provider.as_str() {
            "google_drive" => {
                let google = providers.google_drive.lock().unwrap();
                google.clone()
            }
            _ => None
        }
    };
    
    if let Some(provider) = provider_clone {
        provider.upload_file(&path).await.map_err(|e| e.to_string())
    } else {
        Err("Provider not configured".to_string())
    }
}

#[tauri::command]
fn show_main_window(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        window.show().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn hide_main_window(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        window.hide().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn add_watch_directory(
    directory: String,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let mut config = state.config.lock().unwrap();
    if !config.watch_directories.contains(&directory) {
        config.watch_directories.push(directory);
    }
    config.save().map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn remove_watch_directory(
    directory: String,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let mut config = state.config.lock().unwrap();
    config.watch_directories.retain(|d| d != &directory);
    config.save().map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn get_default_watch_directories() -> Result<Vec<String>, String> {
    Ok(config::AppConfig::get_default_watch_directories())
}

#[tauri::command]
async fn confirm_large_file_upload(
    confirmation_id: String,
    confirmed: bool,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let mut channels = state.confirmation_channels.lock().unwrap();
    if let Some(tx) = channels.remove(&confirmation_id) {
        let _ = tx.send(confirmed);
        Ok(())
    } else {
        Err("Confirmation ID not found or already processed".to_string())
    }
}

#[tauri::command]
async fn upload_file_manual(
    file_path: String,
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    use crate::uploader::UploadStatus;
    
    let (provider_clone, selected_provider, copy_to_clipboard, task_id) = {
        let config = state.config.lock().unwrap();
        let providers = state.storage_providers.lock().unwrap();
        
        if !config.enabled {
            return Err("Clip Drive is disabled".to_string());
        }
        
        let task_id = state.uploader.create_task(file_path.clone());
        
        // Emit event to frontend immediately with basic info
        // Metadata (file_size, duration) will be null initially, then populated by background thread
        let _ = app.emit("upload-started", serde_json::json!({
            "task_id": task_id.clone(),
            "file_path": file_path.clone(),
            "file_size": serde_json::Value::Null,
            "duration_seconds": serde_json::Value::Null,
        }));
        
        let provider_clone = match config.selected_provider.as_str() {
            "google_drive" => {
                let google = providers.google_drive.lock().unwrap();
                google.clone()
            }
            _ => None
        };
        
        (
            provider_clone,
            config.selected_provider.clone(),
            config.copy_to_clipboard,
            task_id,
        )
    };
    
    if provider_clone.is_none() {
        return Err("Provider not configured. Please connect Google Drive in settings.".to_string());
    }
    
    // Start upload in background task
    let app_clone = app.clone();
    let uploader_clone = state.uploader.clone();
    let providers_clone = state.storage_providers.clone();
    let task_id_clone = task_id.clone();
    
    tokio::spawn(async move {
        uploader_clone.update_status(&task_id_clone, UploadStatus::Uploading);
        let _ = app_clone.emit("upload-progress", (task_id_clone.clone(), 0.0));
        
        // Get provider again for the async context
        let provider = {
            let providers = providers_clone.lock().unwrap();
            match selected_provider.as_str() {
                "google_drive" => {
                    let google = providers.google_drive.lock().unwrap();
                    google.clone()
                }
                _ => None
            }
        };
        
        let result = if let Some(provider) = provider {
            let app_for_progress = app_clone.clone();
            let task_id_for_progress = task_id_clone.clone();
            let uploader_for_progress = uploader_clone.clone();
            provider.upload_file_with_progress(&file_path, move |progress| {
                uploader_for_progress.update_progress(&task_id_for_progress, progress);
                let _ = app_for_progress.emit("upload-progress", (task_id_for_progress.clone(), progress));
            }).await
        } else {
            Err(anyhow::anyhow!("Provider not configured"))
        };
        
        match result {
            Ok(url) => {
                uploader_clone.complete_task(&task_id_clone, url.clone());
                
                if copy_to_clipboard {
                    let _ = app_clone.emit("copy-url-to-clipboard", url.clone());
                }
                
                let _ = app_clone.emit("upload-complete", (task_id_clone.clone(), url.clone()));
                let _ = app_clone.emit("show-success-notification", url);
            }
            Err(e) => {
                let error_msg = e.to_string();
                uploader_clone.fail_task(&task_id_clone, error_msg.clone());
                let _ = app_clone.emit("upload-failed", (task_id_clone.clone(), error_msg.clone()));
                let _ = app_clone.emit("show-error-notification", error_msg);
            }
        }
    });
    
    Ok(task_id)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    dotenv::dotenv().ok();
    
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_shell::init())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            
            // Ensure window doesn't show in taskbar on launch
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_skip_taskbar(true);
            }
            
            // Load configuration
            let config = AppConfig::load().unwrap_or_default();
            let storage_providers = StorageProviders::new(&config);
            
            let app_state = AppState {
                config: Arc::new(Mutex::new(config.clone())),
                storage_providers: Arc::new(Mutex::new(storage_providers)),
                uploader: Arc::new(uploader::Uploader::new()),
                confirmation_channels: Arc::new(Mutex::new(HashMap::new())),
                tray_icon: Arc::new(Mutex::new(None)),
            };
            
            app.manage(app_state.clone());
            
            // Setup system tray
            let auto_upload_enabled = config.auto_upload;
            let settings = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?;
            let toggle_auto_upload = CheckMenuItem::with_id(
                app, 
                "toggle_auto_upload",
                "Auto-Upload",
                true,
                auto_upload_enabled,
                None::<&str>
            )?;
            let quit = MenuItem::with_id(app, "quit", "Quit Clip Drive", true, None::<&str>)?;
            
            let menu = Menu::with_items(app, &[&settings, &toggle_auto_upload, &quit])?;
            
            let tray = TrayIconBuilder::new()
                .menu(&menu)
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("Clip Drive")
                .on_menu_event(move |app, event| {
                    match event.id().as_ref() {
                        "quit" => {
                            app.exit(0);
                        }
                        "settings" => {
                            if let Some(window) = app.get_webview_window("main") {
                                let _ = window.set_skip_taskbar(false);
                                let _ = window.show();
                                let _ = window.set_focus();
                            }
                        }
                        "toggle_auto_upload" => {
                            let state = app.state::<AppState>();
                            let mut cfg = state.config.lock().unwrap();
                            cfg.auto_upload = !cfg.auto_upload;
                            let auto_upload = cfg.auto_upload;
                            let _ = cfg.save();
                            drop(cfg);
                            
                            // Rebuild menu with updated checked state
                            if let Some(tray_icon) = state.tray_icon.lock().unwrap().as_ref() {
                                let settings = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>).unwrap();
                                let toggle_auto_upload = CheckMenuItem::with_id(
                                    app, 
                                    "toggle_auto_upload",
                                    "Auto-Upload",
                                    true,
                                    auto_upload,
                                    None::<&str>
                                ).unwrap();
                                let quit = MenuItem::with_id(app, "quit", "Quit Clip Drive", true, None::<&str>).unwrap();
                                
                                if let Ok(new_menu) = Menu::with_items(app, &[&settings, &toggle_auto_upload, &quit]) {
                                    let _ = tray_icon.set_menu(Some(new_menu));
                                }
                            }
                            
                            // Emit event to update frontend
                            let _ = app.emit("config-changed", serde_json::json!({ "auto_upload": auto_upload }));
                        }
                        _ => {}
                    }
                })
                .build(app)?;
            
            // Store the tray icon in AppState for later updates
            *app_state.tray_icon.lock().unwrap() = Some(tray);
            
            // Start file watcher
            let app_handle = app.handle().clone();
            let state = app.state::<AppState>();
            let config_clone = state.config.clone();
            let providers_clone = state.storage_providers.clone();
            let uploader_clone = state.uploader.clone();
            
            let confirmation_channels_clone = state.confirmation_channels.clone();
            std::thread::spawn(move || {
                watcher::start_watching(app_handle, config_clone, providers_clone, uploader_clone, confirmation_channels_clone);
            });
            
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            authenticate_google_drive,
            set_google_auth_code,
            test_upload,
            show_main_window,
            hide_main_window,
            add_watch_directory,
            remove_watch_directory,
            get_default_watch_directories,
            upload_file_manual,
            confirm_large_file_upload,
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.set_skip_taskbar(true);
                    let _ = window.hide();
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            if let RunEvent::Reopen { .. } = event {
                if let Some(window) = app_handle.get_webview_window("main") {
                    let _ = window.set_skip_taskbar(false);
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
        });
}
