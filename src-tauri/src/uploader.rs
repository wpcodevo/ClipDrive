use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadTask {
    pub id: String,
    pub file_path: String,
    pub status: UploadStatus,
    pub progress: f32,
    pub url: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub file_size: Option<u64>,
    pub duration_seconds: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum UploadStatus {
    Pending,
    Uploading,
    Completed,
    Failed,
}

pub struct Uploader {
    tasks: Arc<Mutex<HashMap<String, UploadTask>>>,
}

impl Uploader {
    pub fn new() -> Self {
        Self {
            tasks: Arc::new(Mutex::new(HashMap::new())),
        }
    }
    
    pub fn create_task(&self, file_path: String) -> String {
        let id = Uuid::new_v4().to_string();
        
        // Create task immediately without metadata to avoid blocking
        let task = UploadTask {
            id: id.clone(),
            file_path: file_path.clone(),
            status: UploadStatus::Pending,
            progress: 0.0,
            url: None,
            error: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            file_size: None,
            duration_seconds: None,
        };
        
        let mut tasks = self.tasks.lock().unwrap();
        tasks.insert(id.clone(), task);
        drop(tasks); // Release lock immediately
        
        // Extract metadata asynchronously in background (non-blocking)
        let tasks_clone = self.tasks.clone();
        let id_clone = id.clone();
        std::thread::spawn(move || {
            // Get file size (fast, usually < 1ms)
            let file_size = std::fs::metadata(&file_path)
                .ok()
                .map(|m| m.len());
            
            // Get video duration (may be slower, but runs in background)
            let duration_seconds = Self::get_video_duration_quick(&file_path);
            
            // Update task with metadata
            if let Some(mut task_map) = tasks_clone.lock().ok() {
                if let Some(task) = task_map.get_mut(&id_clone) {
                    task.file_size = file_size;
                    task.duration_seconds = duration_seconds;
                }
            }
        });
        
        id
    }
    
    fn get_video_duration_quick(file_path: &str) -> Option<f64> {
        use std::process::Command;
        
        // Try using mdls on macOS (usually fast for QuickTime files)
        // Now runs in background thread, so it won't block file detection
        #[cfg(target_os = "macos")]
        {
            if let Ok(output) = Command::new("mdls")
                .arg("-name")
                .arg("kMDItemDurationSeconds")
                .arg(file_path)
                .output()
            {
                if output.status.success() {
                    if let Ok(duration_str) = String::from_utf8(output.stdout) {
                        // Parse: kMDItemDurationSeconds = 123.456
                        if let Some(start) = duration_str.find('=') {
                            let value = duration_str[start + 1..].trim();
                            if let Ok(duration) = value.parse::<f64>() {
                                if duration > 0.0 {
                                    return Some(duration);
                                }
                            }
                        }
                    }
                }
            }
        }
        
        // For non-macOS, could try ffprobe here since we're in a background thread
        #[cfg(not(target_os = "macos"))]
        {
            if let Ok(output) = Command::new("ffprobe")
                .args([
                    "-v", "error",
                    "-show_entries", "format=duration",
                    "-of", "default=noprint_wrappers=1:nokey=1",
                    file_path,
                ])
                .output()
            {
                if output.status.success() {
                    if let Ok(duration_str) = String::from_utf8(output.stdout) {
                        if let Ok(duration) = duration_str.trim().parse::<f64>() {
                            if duration > 0.0 {
                                return Some(duration);
                            }
                        }
                    }
                }
            }
        }
        
        None
    }
    
    pub fn update_status(&self, id: &str, status: UploadStatus) {
        let mut tasks = self.tasks.lock().unwrap();
        if let Some(task) = tasks.get_mut(id) {
            task.status = status;
        }
    }
    
    pub fn update_progress(&self, id: &str, progress: f32) {
        let mut tasks = self.tasks.lock().unwrap();
        if let Some(task) = tasks.get_mut(id) {
            task.progress = progress;
        }
    }
    
    pub fn complete_task(&self, id: &str, url: String) {
        let mut tasks = self.tasks.lock().unwrap();
        if let Some(task) = tasks.get_mut(id) {
            task.status = UploadStatus::Completed;
            task.progress = 100.0;
            task.url = Some(url);
        }
    }
    
    pub fn fail_task(&self, id: &str, error: String) {
        let mut tasks = self.tasks.lock().unwrap();
        if let Some(task) = tasks.get_mut(id) {
            task.status = UploadStatus::Failed;
            task.error = Some(error);
        }
    }
    
    pub fn get_task(&self, id: &str) -> Option<UploadTask> {
        let tasks = self.tasks.lock().unwrap();
        tasks.get(id).cloned()
    }
    
    pub fn get_all_tasks(&self) -> Vec<UploadTask> {
        let tasks = self.tasks.lock().unwrap();
        tasks.values().cloned().collect()
    }
    
    pub fn remove_task(&self, id: &str) {
        let mut tasks = self.tasks.lock().unwrap();
        tasks.remove(id);
    }
}

