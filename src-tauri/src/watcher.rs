use crate::config::AppConfig;
use crate::storage::StorageProviders;
use crate::uploader::{Uploader, UploadStatus};
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use std::collections::HashMap;
use tauri::{AppHandle, Emitter};
use tokio::runtime::Runtime;
use tokio::sync::oneshot;
use std::process::Command;

/// Get OS-specific screen recording directories
fn get_screen_recording_directories() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    
    #[cfg(target_os = "macos")]
    {
        // Try to get macOS screenshot location from system preferences
        if let Ok(output) = Command::new("defaults")
            .args(["read", "com.apple.screencapture", "location"])
            .output()
        {
            if output.status.success() {
                if let Ok(location) = String::from_utf8(output.stdout) {
                    let location = location.trim();
                    if !location.is_empty() {
                        dirs.push(PathBuf::from(location));
                    }
                }
            }
        }
        
        // Add macOS default locations
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(format!("{}/Desktop", home)));
            dirs.push(PathBuf::from(format!("{}/Movies", home)));
            dirs.push(PathBuf::from(format!("{}/Downloads", home)));
        }
    }
    
    #[cfg(target_os = "windows")]
    {
        // Windows screen recording locations (Game Bar, Snipping Tool, etc.)
        if let Ok(userprofile) = std::env::var("USERPROFILE") {
            // Game Bar recordings
            dirs.push(PathBuf::from(format!("{}\\Videos\\Captures", userprofile)));
            // Screenshots
            dirs.push(PathBuf::from(format!("{}\\Pictures\\Screenshots", userprofile)));
            // Desktop
            dirs.push(PathBuf::from(format!("{}\\Desktop", userprofile)));
            // Videos folder
            dirs.push(PathBuf::from(format!("{}\\Videos", userprofile)));
        }
    }
    
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        // Linux/other Unix-like systems
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(format!("{}/Desktop", home)));
            dirs.push(PathBuf::from(format!("{}/Videos", home)));
            dirs.push(PathBuf::from(format!("{}/Downloads", home)));
        }
    }
    
    // Filter to only existing directories
    dirs.into_iter().filter(|d| d.exists() && d.is_dir()).collect()
}

// Guard to ensure processing_files entry is cleaned up even if task panics
struct ProcessingGuard {
    file_path: String,
    processing_files: Arc<Mutex<HashMap<String, SystemTime>>>,
}

impl Drop for ProcessingGuard {
    fn drop(&mut self) {
        let mut processing = self.processing_files.lock().unwrap();
        processing.remove(&self.file_path);
    }
}

pub fn start_watching(
    app: AppHandle,
    config: Arc<Mutex<AppConfig>>,
    providers: Arc<Mutex<StorageProviders>>,
    uploader: Arc<Uploader>,
    confirmation_channels: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
) {
    let (tx, rx) = std::sync::mpsc::channel();
    
    let mut watcher = match RecommendedWatcher::new(
        move |res: Result<Event, notify::Error>| {
            match res {
                Ok(event) => {
                    // Early filtering: only process Create and Modify events for .mov/.mp4 files
                    let is_relevant = event.paths.iter().any(|path| {
                        if let Some(ext) = path.extension() {
                            let ext_str = ext.to_string_lossy();
                            (ext_str.eq_ignore_ascii_case("mov") || ext_str.eq_ignore_ascii_case("mp4"))
                                && matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_))
                        } else {
                            false
                        }
                    });
                    
                    if is_relevant {
                        tx.send(event).ok();
                    }
                }
                Err(e) => {
                    eprintln!("[WATCHER] ERROR receiving file event: {}", e);
                }
            }
        },
        Config::default()
            .with_poll_interval(Duration::from_millis(500))
            .with_compare_contents(false),
    ) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("[WATCHER] CRITICAL: Failed to create watcher: {}", e);
            eprintln!("[WATCHER] This might be a permission issue. On macOS, the app may need Full Disk Access.");
            panic!("Failed to create file watcher: {}", e);
        }
    };
    
    // Get OS-specific screen recording directories
    let screen_recording_dirs = get_screen_recording_directories();
    
    // Watch screen recording directories (non-recursive for better performance)
    for dir in &screen_recording_dirs {
        if let Err(e) = watcher.watch(dir, RecursiveMode::NonRecursive) {
            eprintln!("[WATCHER] Failed to watch {}: {}", dir.display(), e);
        }
    }
    
    // Also watch user-configured directories if any
    let user_watch_dirs = {
        let cfg = config.lock().unwrap();
        cfg.watch_directories.clone()
    };
    
    // Watch user-configured directories (recursive to catch subdirectories)
    for dir in &user_watch_dirs {
        let path = Path::new(dir);
        if path.exists() {
            // Skip if already watched by screen recording dirs
            if !screen_recording_dirs.iter().any(|srd| srd == path) {
                if let Err(e) = watcher.watch(path, RecursiveMode::Recursive) {
                    eprintln!("[WATCHER] ERROR: Failed to watch {}: {}", dir, e);
                }
            }
        }
    }
    
    // Track files currently being processed to avoid duplicate uploads
    // Use HashMap with timestamps to auto-cleanup stale entries
    let processing_files: Arc<Mutex<HashMap<String, SystemTime>>> = Arc::new(Mutex::new(HashMap::new()));
    
    // Keep watcher alive by moving it into the thread
    std::thread::spawn(move || {
        let rt = Runtime::new().expect("Failed to create tokio runtime");
        loop {
            if let Ok(event) = rx.recv() {
                let app_clone = app.clone();
                let config_clone = config.clone();
                let providers_clone = providers.clone();
                let uploader_clone = uploader.clone();
                let processing_files_clone = processing_files.clone();
                let confirmation_channels_clone = confirmation_channels.clone();
                
                rt.spawn(async move {
                    handle_file_event_async(
                        event,
                        app_clone,
                        config_clone,
                        providers_clone,
                        uploader_clone,
                        processing_files_clone,
                        confirmation_channels_clone,
                    ).await;
                });
            }
        }
    });
    
    // Keep watcher alive (don't drop it)
    std::mem::forget(watcher);
}

async fn handle_file_event_async(
    event: Event,
    app: AppHandle,
    config: Arc<Mutex<AppConfig>>,
    providers: Arc<Mutex<StorageProviders>>,
    uploader: Arc<Uploader>,
    processing_files: Arc<Mutex<HashMap<String, SystemTime>>>,
    confirmation_channels: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
) {
    // We're interested in file creation/modification events
    // On macOS, file creation might come as Modify events, so we check both
    let should_process = matches!(event.kind, 
        EventKind::Create(_) | 
        EventKind::Modify(_) |
        EventKind::Any
    );
    
    if should_process {
        for path in event.paths {
            // Early exit: check if it's a directory first (fastest check)
            if path.is_dir() {
                continue;
            }
            
            // Early exit: check file extension first (faster than name pattern matching)
            let is_video_file = path.extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("mov") || ext.eq_ignore_ascii_case("mp4"))
                .unwrap_or(false);
            
            if !is_video_file {
                continue;
            }
            
            // Check if path exists and is a file
            if !path.exists() {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if !path.exists() {
                    continue;
                }
            }
            
            if let Some(file_name) = path.file_name() {
                let name = file_name.to_string_lossy();
                
                // Check if it's a screen recording
                // macOS screen recordings typically have format: "Screen Recording YYYY-MM-DD at HH.MM.SS.mov"
                // Only check name pattern for video files (already filtered by extension)
                let is_screen_recording = name.starts_with("Screen Recording");
                
                if is_screen_recording {
                    let file_path = path.to_string_lossy().to_string();
                    
                    // Deduplicate: check if this file is already being processed
                    let now = SystemTime::now();
                    let should_process = {
                        let mut processing = processing_files.lock().unwrap();
                        
                        // Clean up stale entries (uploads that took longer than 5 minutes)
                        processing.retain(|_, &mut timestamp| {
                            now.duration_since(timestamp).unwrap_or(Duration::ZERO) < Duration::from_secs(300)
                        });
                        
                        // Check if file is already being processed
                        if let Some(timestamp) = processing.get(&file_path) {
                            // Check if it's stale (shouldn't happen after cleanup, but double-check)
                            if now.duration_since(*timestamp).unwrap_or(Duration::ZERO) < Duration::from_secs(300) {
                                false
                            } else {
                                // Stale entry, remove it and allow processing
                                processing.remove(&file_path);
                                processing.insert(file_path.clone(), now);
                                true
                            }
                        } else {
                            // Not in set, mark as processing
                            processing.insert(file_path.clone(), now);
                            true
                        }
                    };
                    
                    if !should_process {
                        continue;
                    }
                    
                    // Wait for file to be fully written using size stability check
                    // This is faster than fixed 3-second wait - checks if file size is stable
                    let file_size = {
                        let start_time = SystemTime::now();
                        let max_wait = Duration::from_secs(10); // Maximum 10 seconds wait
                        let mut last_size = 0u64;
                        let mut stable_count = 0u8;
                        
                        loop {
                            // Timeout check
                            if start_time.elapsed().unwrap_or(Duration::ZERO) > max_wait {
                                // Use last known size after timeout
                                if last_size > 0 {
                                    break last_size;
                                }
                                // Timeout with no valid size, skip this file
                                processing_files.lock().unwrap().remove(&file_path);
                                break 0; // Will be caught by check below
                            }
                            
                            if !path.exists() {
                                processing_files.lock().unwrap().remove(&file_path);
                                break 0; // Will be caught by check below
                            }
                            
                            let current_size = match std::fs::metadata(&path) {
                                Ok(m) => m.len(),
                                Err(_) => {
                                    tokio::time::sleep(Duration::from_millis(500)).await;
                                    continue;
                                }
                            };
                            
                            // File size is stable (same size for 2 consecutive checks)
                            if current_size == last_size && current_size > 0 {
                                stable_count += 1;
                                if stable_count >= 2 {
                                    break current_size;
                                }
                            } else {
                                stable_count = 0;
                            }
                            
                            last_size = current_size;
                            tokio::time::sleep(Duration::from_millis(500)).await;
                        }
                    };
                    
                    // Verify we got a valid file size
                    if file_size == 0 {
                        continue;
                    }
                    
                    // Extract config values before any await points
                    let (selected_provider, copy_to_clipboard, enabled, auto_upload) = {
                        let cfg = config.lock().unwrap();
                        (
                            cfg.selected_provider.clone(),
                            cfg.copy_to_clipboard,
                            cfg.enabled,
                            cfg.auto_upload,
                        )
                    };
                    
                    if !enabled || !auto_upload {
                        processing_files.lock().unwrap().remove(&file_path);
                        continue;
                    }
                    
                    // Extract file name once for use in notifications and confirmations
                    let file_name = path.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("recording.mov")
                        .to_string();
                    
                    // Check if file is large (100MB threshold)
                    const LARGE_FILE_THRESHOLD: u64 = 100 * 1024 * 1024; // 100MB
                    if file_size > LARGE_FILE_THRESHOLD {
                        let file_size_mb = file_size as f64 / 1_000_000.0;
                        
                        // Generate a unique ID for this confirmation request
                        let confirmation_id = uuid::Uuid::new_v4().to_string();
                        
                        // Create a channel for receiving confirmation
                        let (tx, rx) = oneshot::channel::<bool>();
                        
                        // Store sender in the shared confirmation channels map
                        {
                            let mut map = confirmation_channels.lock().unwrap();
                            map.insert(confirmation_id.clone(), tx);
                        }
                        
                        // Clone Arc for cleanup after await
                        let confirmation_channels_for_cleanup = confirmation_channels.clone();
                        
                        // Emit event to frontend requesting confirmation
                        let _ = app.emit("large-file-confirmation", serde_json::json!({
                            "confirmation_id": confirmation_id.clone(),
                            "file_path": file_path.clone(),
                            "file_name": file_name,
                            "file_size_mb": file_size_mb,
                        }));
                        
                        // Wait for user confirmation (with timeout of 30 seconds)
                        let confirmed = tokio::time::timeout(
                            Duration::from_secs(30),
                            rx
                        ).await;
                        
                        // Clean up the map entry
                        {
                            let mut map = confirmation_channels_for_cleanup.lock().unwrap();
                            map.remove(&confirmation_id);
                        }
                        
                        let confirmed = match confirmed {
                            Ok(Ok(result)) => result,
                            Ok(Err(_)) | Err(_) => false,
                        };
                        
                        if !confirmed {
                            processing_files.lock().unwrap().remove(&file_path);
                            continue;
                        }
                    }
                        
                        // Create upload task (returns immediately, metadata extracted in background)
                        let task_id = uploader.create_task(file_path.clone());
                        
                        // Emit event to frontend immediately with basic info
                        // Metadata (file_size, duration) will be null initially, then populated by background thread
                        let _ = app.emit("upload-started", serde_json::json!({
                            "task_id": task_id.clone(),
                            "file_path": file_path.clone(),
                            "file_size": serde_json::Value::Null,
                            "duration_seconds": serde_json::Value::Null,
                        }));
                        
                        // Emit notification event for screen recording detected
                        let _ = app.emit("show-upload-started-notification", file_name.clone());
                        
                        // Start upload in background
                        let app_clone = app.clone();
                        let providers_clone = providers.clone();
                        let uploader_clone = uploader.clone();
                        let processing_files_clone = processing_files.clone();
                        
                        // Spawn upload task with cleanup guarantee
                        let file_path_for_cleanup = file_path.clone();
                        let processing_files_for_cleanup = processing_files_clone.clone();
                        
                        // We're already in an async context, so we can spawn directly
                        tokio::spawn(async move {
                            // Ensure cleanup happens even if task panics
                            let _guard = ProcessingGuard {
                                file_path: file_path_for_cleanup.clone(),
                                processing_files: processing_files_for_cleanup.clone(),
                            };
                            
                            uploader_clone.update_status(&task_id, UploadStatus::Uploading);
                            let _ = app_clone.emit("upload-progress", (task_id.clone(), 0.0));
                            
                            // Extract provider before await
                            let provider_clone = {
                                let providers = providers_clone.lock().unwrap();
                                match selected_provider.as_str() {
                                    "google_drive" => {
                                        let google = providers.google_drive.lock().unwrap();
                                        google.clone()
                                    }
                                    _ => None,
                                }
                            };
                            
                            let result = if let Some(provider) = provider_clone {
                                let app_for_progress = app_clone.clone();
                                let task_id_for_progress = task_id.clone();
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
                                    uploader_clone.complete_task(&task_id, url.clone());
                                    
                                    if copy_to_clipboard {
                                        let _ = app_clone.emit("copy-url-to-clipboard", url.clone());
                                    }
                                    
                                    let _ = app_clone.emit("upload-complete", (task_id.clone(), url.clone()));
                                    let _ = app_clone.emit("show-success-notification", url);
                                }
                                Err(e) => {
                                    let error_msg = e.to_string();
                                    eprintln!("[WATCHER] Upload failed: {}", error_msg);
                                    uploader_clone.fail_task(&task_id, error_msg.clone());
                                    let _ = app_clone.emit("upload-failed", (task_id.clone(), error_msg.clone()));
                                    let _ = app_clone.emit("show-error-notification", error_msg);
                                }
                            }
                            // ProcessingGuard drops here, cleaning up the entry
                        });
                    }
                }
            }
    }
}
