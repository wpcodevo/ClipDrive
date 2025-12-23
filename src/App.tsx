import { ThemeToggle } from "@/components/theme-toggle";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Label } from "@/components/ui/label";
import { Separator } from "@/components/ui/separator";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { Check, CheckCircle, Cloud, Copy, FolderOpen, Link2, Loader2, Plus, Settings, Sparkles, Upload, X, XCircle, Zap } from "lucide-react";
import { useEffect, useState } from "react";

interface AppConfig {
  enabled: boolean;
  selected_provider: string;
  watch_directories: string[];
  google_drive: {
    enabled: boolean;
    client_id: string;
    client_secret: string;
    refresh_token: string | null;
    folder_id: string | null;
  };
  auto_upload: boolean;
  copy_to_clipboard: boolean;
}

interface UploadTask {
  id: string;
  file_path: string;
  status: "Pending" | "Uploading" | "Completed" | "Failed";
  progress: number;
  url: string | null;
  error: string | null;
  created_at: string;
  file_size: number | null;
  duration_seconds: number | null;
}

function App() {
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [activeTab, setActiveTab] = useState("general");
  const [uploads, setUploads] = useState<UploadTask[]>([]);
  const [defaultDirs, setDefaultDirs] = useState<string[]>([]);
  const [copiedTaskId, setCopiedTaskId] = useState<string | null>(null);

  useEffect(() => {
    loadConfig();
    loadDefaultDirs();
    
    // Listen for upload events
    const unlistenStart = listen("upload-started", (event: any) => {
      // Payload is now an object with task_id, file_path, file_size, duration_seconds
      const payload = event.payload;
      const taskId = payload.task_id || (Array.isArray(payload) ? payload[0] : payload);
      const filePath = payload.file_path || (Array.isArray(payload) && payload.length > 1 ? payload[1] : "Unknown");
      const fileSize = payload.file_size || null;
      const durationSeconds = payload.duration_seconds || null;
      
      console.log("Upload started:", taskId, filePath, fileSize, durationSeconds);
      // Add upload task to state
      setUploads((prev) => {
        // Check if task already exists
        if (prev.some((task) => task.id === taskId)) {
          return prev;
        }
        return [
          ...prev,
          {
            id: taskId,
            file_path: filePath,
            status: "Pending" as const,
            progress: 0,
            url: null,
            error: null,
            created_at: new Date().toISOString(),
            file_size: fileSize,
            duration_seconds: durationSeconds,
          },
        ];
      });
    });
    
    // Listen for upload started notifications
    const unlistenUploadStarted = listen("show-upload-started-notification", async (event: any) => {
      const fileName = event.payload;
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Screen Recording Detected",
          body: `Uploading: ${fileName}`,
        });
      }
    });
    
    const unlistenProgress = listen("upload-progress", (event: any) => {
      const [taskId, progress] = event.payload;
      setUploads((prev) =>
        prev.map((task) =>
          task.id === taskId ? { ...task, progress, status: "Uploading" } : task
        )
      );
    });
    
    const unlistenComplete = listen("upload-complete", (event: any) => {
      const [taskId, url] = event.payload;
      setUploads((prev) =>
        prev.map((task) =>
          task.id === taskId ? { ...task, status: "Completed", url, progress: 100 } : task
        )
      );
    });
    
    const unlistenFailed = listen("upload-failed", (event: any) => {
      const [taskId, error] = event.payload;
      setUploads((prev) =>
        prev.map((task) =>
          task.id === taskId ? { ...task, status: "Failed" as const, error } : task
        )
      );
    });
    
    // Listen for clipboard copy requests
    const unlistenClipboard = listen("copy-url-to-clipboard", (event: any) => {
      const url = event.payload;
      copyToClipboard(url);
    });
    
    // Listen for large file confirmation requests
    const unlistenLargeFile = listen("large-file-confirmation", async (event: any) => {
      const { confirmation_id, file_name, file_size_mb } = event.payload;
      
      const confirmed = window.confirm(
        `Large file detected!\n\n` +
        `File: ${file_name}\n` +
        `Size: ${file_size_mb.toFixed(2)} MB\n\n` +
        `This upload may take a while. Do you want to proceed?`
      );
      
      // Send confirmation response back to backend via invoke
      try {
        await invoke("confirm_large_file_upload", {
          confirmationId: confirmation_id,
          confirmed: confirmed,
        });
        console.log("Large file confirmation sent:", confirmed);
      } catch (error) {
        console.error("Failed to send large file confirmation:", error);
      }
    });
    
    // Request notification permission on mount
    const setupNotifications = async () => {
      let permissionGranted = await isPermissionGranted();
      if (!permissionGranted) {
        const permission = await requestPermission();
        permissionGranted = permission === "granted";
      }
    };
    setupNotifications();
    
    // Listen for success notifications
    const unlistenSuccess = listen("show-success-notification", async () => {
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Upload Complete",
          body: "Screen recording uploaded successfully! Link copied to clipboard.",
        });
      }
    });
    
    // Listen for error notifications
    const unlistenError = listen("show-error-notification", async (event: any) => {
      const error = event.payload;
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Upload Failed",
          body: `Failed to upload: ${error}`,
          icon: undefined,
        });
      }
    });
    
    // Listen for config changes from tray menu
    const unlistenConfigChanged = listen("config-changed", async (event: any) => {
      console.log("Config changed from tray:", event.payload);
      // Reload config to get the latest state
      await loadConfig();
    });
    
    return () => {
      unlistenStart.then((fn) => fn());
      unlistenProgress.then((fn) => fn());
      unlistenComplete.then((fn) => fn());
      unlistenFailed.then((fn) => fn());
      unlistenClipboard.then((fn) => fn());
      unlistenLargeFile.then((fn) => fn());
      unlistenUploadStarted.then((fn) => fn());
      unlistenSuccess.then((fn) => fn());
      unlistenError.then((fn) => fn());
      unlistenConfigChanged.then((fn) => fn());
    };
  }, []);

  const loadConfig = async () => {
    try {
      const cfg = await invoke<AppConfig>("get_config");
      setConfig(cfg);
    } catch (error) {
      console.error("Failed to load config:", error);
    }
  };

  const loadDefaultDirs = async () => {
    try {
      const dirs = await invoke<string[]>("get_default_watch_directories");
      setDefaultDirs(dirs);
    } catch (error) {
      console.error("Failed to load default directories:", error);
    }
  };

  const formatFileSize = (bytes: number): string => {
    if (bytes === 0) return "0 B";
    const k = 1024;
    const sizes = ["B", "KB", "MB", "GB"];
    const i = Math.floor(Math.log(bytes) / Math.log(k));
    return `${(bytes / Math.pow(k, i)).toFixed(1)} ${sizes[i]}`;
  };

  const formatDuration = (seconds: number): string => {
    const hours = Math.floor(seconds / 3600);
    const minutes = Math.floor((seconds % 3600) / 60);
    const secs = Math.floor(seconds % 60);
    
    if (hours > 0) {
      return `${hours}:${minutes.toString().padStart(2, "0")}:${secs.toString().padStart(2, "0")}`;
    } else {
      return `${minutes}:${secs.toString().padStart(2, "0")}`;
    }
  };

  const addWatchDirectory = async () => {
    try {
      console.log("Opening directory dialog...");
      const selected = await openDialog({
        directory: true,
        multiple: false,
        title: "Select Directory to Watch",
      });
      
      console.log("Dialog result:", selected);
      
      if (selected === null || selected === undefined) {
        // User cancelled the dialog
        return;
      }
      
      // Handle both string and array responses
      const directory = Array.isArray(selected) ? selected[0] : selected;
      if (directory) {
        console.log("Adding directory:", directory);
        await invoke("add_watch_directory", { directory });
        const cfg = await invoke<AppConfig>("get_config");
        setConfig(cfg);
        
        // Show success notification
        const permissionGranted = await isPermissionGranted();
        if (permissionGranted) {
          await sendNotification({
            title: "Directory Added",
            body: `Now watching: ${directory}`,
          });
        }
      }
    } catch (error) {
      console.error("Failed to add directory:", error);
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Error",
          body: `Failed to add directory: ${error}`,
        });
      }
    }
  };

  const removeWatchDirectory = async (directory: string) => {
    // Don't allow removing default directories
    if (defaultDirs.includes(directory)) {
      return;
    }
    
    try {
      await invoke("remove_watch_directory", { directory });
      const cfg = await invoke<AppConfig>("get_config");
      setConfig(cfg);
      
      // Show success notification
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Directory Removed",
          body: `No longer watching: ${directory.split("/").pop()}`,
        });
      }
    } catch (error) {
      console.error("Failed to remove directory:", error);
      
      // Show error notification
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Error",
          body: `Failed to remove directory: ${error}`,
        });
      }
    }
  };

  const autoSaveConfig = async (newConfig: AppConfig, settingName?: string) => {
    try {
      await invoke("save_config", { config: newConfig });
      setConfig(newConfig);
      
      // Show success notification
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Settings Updated",
          body: settingName ? `${settingName} has been saved` : "Your settings have been saved",
        });
      }
    } catch (error) {
      console.error("Failed to auto-save settings:", error);
      
      // Show error notification
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Save Failed",
          body: "Failed to save settings. Please try again.",
        });
      }
    }
  };

  const authenticateGoogleDrive = async () => {
    try {
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Starting Authentication",
          body: "Opening browser for Google sign-in...",
        });
      }
      
      await invoke("authenticate_google_drive");
      await loadConfig();
      
      if (permissionGranted) {
        await sendNotification({
          title: "Google Drive Connected",
          body: "Your Google Drive account has been connected successfully!",
        });
      }
    } catch (error: any) {
      console.error("Failed to authenticate:", error);
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Authentication Failed",
          body: String(error),
        });
      }
    }
  };

  const copyToClipboard = async (text: string, taskId?: string) => {
    try {
      await navigator.clipboard.writeText(text);
      if (taskId) {
        setCopiedTaskId(taskId);
        setTimeout(() => {
          setCopiedTaskId(null);
        }, 2000);
      }
    } catch (error) {
      console.error("Failed to copy:", error);
    }
  };

  const uploadFiles = async (files: string[]) => {
    // Check if provider is configured
    if (!config?.google_drive.refresh_token) {
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Provider Not Configured",
          body: "Please connect Google Drive in the Cloud Providers tab before uploading.",
        });
      }
      return;
    }

    // Check if Clip Drive is enabled
    if (!config?.enabled) {
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Clip Drive Disabled",
          body: "Please enable Clip Drive in settings before uploading.",
        });
      }
      return;
    }

    // Upload each file
    for (const filePath of files) {
      try {
        await invoke("upload_file_manual", { filePath: filePath });
      } catch (error) {
        console.error(`Failed to start upload for ${filePath}:`, error);
        const permissionGranted = await isPermissionGranted();
        if (permissionGranted) {
          await sendNotification({
            title: "Upload Error",
            body: `Failed to upload ${filePath.split("/").pop()}`,
          });
        }
      }
    }
  };

  const handleManualUpload = async () => {
    // Check if provider is configured
    if (!config?.google_drive.refresh_token) {
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Provider Not Configured",
          body: "Please connect Google Drive in the Cloud Providers tab before uploading.",
        });
      }
      return;
    }

    // Check if Clip Drive is enabled
    if (!config?.enabled) {
      const permissionGranted = await isPermissionGranted();
      if (permissionGranted) {
        await sendNotification({
          title: "Clip Drive Disabled",
          body: "Please enable Clip Drive in settings before uploading.",
        });
      }
      return;
    }

    try {
      const selected = await openDialog({
        multiple: true,
        filters: [
          {
            name: "Video Files",
            extensions: ["mov", "mp4", "avi", "mkv", "webm"],
          },
        ],
        title: "Select Videos to Upload",
      });

      if (!selected || (Array.isArray(selected) && selected.length === 0)) {
        return;
      }

      const files = Array.isArray(selected) ? selected : [selected];
      await uploadFiles(files);
    } catch (error) {
      console.error("Failed to select files:", error);
    }
  };


  if (!config) {
    return (
      <div className="flex items-center justify-center min-h-screen bg-background">
        <div className="text-center space-y-4">
          <div className="relative">
            <Loader2 className="h-12 w-12 animate-spin mx-auto text-primary" />
            <div className="absolute inset-0 h-12 w-12 mx-auto rounded-full border-2 border-primary/20" />
          </div>
          <div className="space-y-1">
            <p className="font-medium">Loading settings...</p>
            <p className="text-sm text-muted-foreground">Please wait</p>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="flex flex-col h-screen bg-background">
      {/* Header */}
      <header className="border-b bg-card/50 backdrop-blur">
        <div className="flex items-center justify-between px-6 py-4">
          <div className="flex items-center gap-3">
            <div className="p-2 rounded-lg bg-primary/10">
              <Settings className="h-5 w-5 text-primary" />
            </div>
            <div>
              <h1 className="text-xl font-semibold tracking-tight">Clip Drive</h1>
              <p className="text-xs text-muted-foreground">Settings & Configuration</p>
            </div>
          </div>
          <div className="flex items-center gap-3">
            <ThemeToggle />
            <Badge 
              variant={config.enabled ? "success" : "secondary"}
              className="px-3 py-1 font-medium"
            >
              {config.enabled ? (
                <>
                  <div className="w-1.5 h-1.5 rounded-full bg-current mr-1.5 animate-pulse" />
                  Active
                </>
              ) : (
                "Inactive"
              )}
            </Badge>
          </div>
        </div>
      </header>

      {/* Tabs */}
      <Tabs value={activeTab} onValueChange={setActiveTab} className="flex-1 flex flex-col">
        <div className="border-b bg-muted/30">
          <div className="px-6">
            <TabsList className="h-11 bg-transparent">
              <TabsTrigger 
                value="general" 
                className="data-[state=active]:bg-background data-[state=active]:shadow-sm"
              >
                General
              </TabsTrigger>
              <TabsTrigger 
                value="providers"
                className="data-[state=active]:bg-background data-[state=active]:shadow-sm"
              >
                Cloud Providers
              </TabsTrigger>
              <TabsTrigger 
                value="activity"
                className="data-[state=active]:bg-background data-[state=active]:shadow-sm"
              >
                Activity
              </TabsTrigger>
            </TabsList>
          </div>
        </div>

        <div className="flex-1 overflow-y-auto">
          <div className="max-w-3xl mx-auto p-6 space-y-6">
            {/* General Tab */}
            <TabsContent value="general" className="mt-0 space-y-6">
              <Card>
                <CardHeader className="pb-4">
                  <CardTitle className="text-lg">General Settings</CardTitle>
                  <CardDescription>
                    Control how Clip Drive behaves and processes your recordings
                  </CardDescription>
                </CardHeader>
                <CardContent className="space-y-6">
                  <div className="flex items-start justify-between gap-6 p-4 rounded-lg hover:bg-accent/50 transition-colors">
                    <div className="flex items-start gap-3 flex-1">
                      <div className="p-2 rounded-md bg-primary/10 mt-0.5">
                        <Zap className="h-4 w-4 text-primary" />
                      </div>
                      <div className="space-y-1 flex-1">
                        <Label htmlFor="enabled" className="text-base font-medium cursor-pointer">
                          Enable Clip Drive
                        </Label>
                        <p className="text-sm text-muted-foreground leading-relaxed">
                          Automatically detect and upload screen recordings when they're saved
                        </p>
                      </div>
                    </div>
                    <Switch
                      id="enabled"
                      checked={config.enabled}
                      onCheckedChange={(checked) =>
                        autoSaveConfig({ ...config, enabled: checked }, checked ? "Clip Drive enabled" : "Clip Drive disabled")
                      }
                      className="mt-1"
                    />
                  </div>
                  
                  <Separator className="my-4" />
                  
                  <div className="flex items-start justify-between gap-6 p-4 rounded-lg hover:bg-accent/50 transition-colors">
                    <div className="flex items-start gap-3 flex-1">
                      <div className="p-2 rounded-md bg-blue-500/10 mt-0.5">
                        <Upload className="h-4 w-4 text-blue-600 dark:text-blue-400" />
                      </div>
                      <div className="space-y-1 flex-1">
                        <Label htmlFor="auto-upload" className="text-base font-medium cursor-pointer">
                          Auto-upload recordings
                        </Label>
                        <p className="text-sm text-muted-foreground leading-relaxed">
                          Upload recordings immediately after they're saved to disk
                        </p>
                      </div>
                    </div>
                    <Switch
                      id="auto-upload"
                      checked={config.auto_upload}
                      onCheckedChange={(checked) =>
                        autoSaveConfig({ ...config, auto_upload: checked }, checked ? "Auto-upload enabled" : "Auto-upload disabled")
                      }
                      className="mt-1"
                    />
                  </div>
                  
                  <Separator className="my-4" />
                  
                  <div className="flex items-start justify-between gap-6 p-4 rounded-lg hover:bg-accent/50 transition-colors">
                    <div className="flex items-start gap-3 flex-1">
                      <div className="p-2 rounded-md bg-green-500/10 mt-0.5">
                        <Link2 className="h-4 w-4 text-green-600 dark:text-green-400" />
                      </div>
                      <div className="space-y-1 flex-1">
                        <Label htmlFor="clipboard" className="text-base font-medium cursor-pointer">
                          Copy link to clipboard
                        </Label>
                        <p className="text-sm text-muted-foreground leading-relaxed">
                          Automatically copy the shareable link to your clipboard after upload completes
                        </p>
                      </div>
                    </div>
                    <Switch
                      id="clipboard"
                      checked={config.copy_to_clipboard}
                      onCheckedChange={(checked) =>
                        autoSaveConfig({ ...config, copy_to_clipboard: checked }, checked ? "Copy to clipboard enabled" : "Copy to clipboard disabled")
                      }
                      className="mt-1"
                    />
                  </div>
                </CardContent>
              </Card>

              <Card>
                <CardHeader className="pb-4">
                  <div className="flex items-start justify-between gap-4">
                    <div className="flex-1">
                      <CardTitle className="text-lg flex items-center gap-2">
                        <FolderOpen className="h-5 w-5" />
                        Watch Directories
                      </CardTitle>
                      <CardDescription className="mt-1.5">
                        Clip Drive automatically monitors common locations for screen recordings. You can add custom directories if needed.
                      </CardDescription>
                    </div>
                    <Button
                      onClick={addWatchDirectory}
                      size="sm"
                      variant="outline"
                      className="shrink-0"
                    >
                      <Plus className="h-4 w-4 mr-2" />
                      Add Directory
                    </Button>
                  </div>
                </CardHeader>
                <CardContent>
                  <div className="space-y-2">
                    {config.watch_directories.map((dir, index) => {
                      const isDefault = defaultDirs.includes(dir);
                      return (
                        <div 
                          key={index} 
                          className="flex items-center gap-3 p-3.5 rounded-lg border bg-muted/30 hover:bg-muted/50 transition-colors group"
                        >
                          <FolderOpen className="h-4 w-4 text-muted-foreground shrink-0" />
                          <span className="text-sm font-mono text-foreground/90 flex-1 truncate">
                            {dir}
                          </span>
                          <div className="flex items-center gap-2 shrink-0">
                            {isDefault && (
                              <Badge variant="secondary" className="text-xs">
                                <Sparkles className="h-3 w-3 mr-1" />
                                Auto
                              </Badge>
                            )}
                            {!isDefault && (
                              <Button
                                size="icon"
                                variant="ghost"
                                onClick={async () => {
                                  await removeWatchDirectory(dir);
                                }}
                                className="h-7 w-7 opacity-0 group-hover:opacity-100 transition-opacity"
                                title="Remove directory"
                              >
                                <X className="h-4 w-4" />
                              </Button>
                            )}
                          </div>
                        </div>
                      );
                    })}
                    {config.watch_directories.length === 0 && (
                      <div className="text-center py-8 text-muted-foreground">
                        <p className="text-sm">No directories configured</p>
                        <p className="text-xs mt-1">Add a directory to start monitoring</p>
                      </div>
                    )}
                  </div>
                </CardContent>
              </Card>
            </TabsContent>

            {/* Cloud Providers Tab */}
            <TabsContent value="providers" className="mt-0">
              <Card>
                <CardHeader className="pb-4">
                  <div className="flex items-start justify-between gap-4">
                    <div className="flex items-start gap-3 flex-1">
                      <div className="p-2.5 rounded-lg bg-blue-500/10">
                        <Cloud className="h-5 w-5 text-blue-600 dark:text-blue-400" />
                      </div>
                      <div className="flex-1">
                        <CardTitle className="text-lg mb-1">Google Drive</CardTitle>
                        <CardDescription className="leading-relaxed">
                          Upload your screen recordings to Google Drive and get instant shareable links for easy distribution
                        </CardDescription>
                      </div>
                    </div>
                    <Badge 
                      variant={config.google_drive.refresh_token ? "success" : "secondary"}
                      className="shrink-0 px-3 py-1"
                    >
                      {config.google_drive.refresh_token ? (
                        <>
                          <CheckCircle className="h-3 w-3 mr-1.5" />
                          Connected
                        </>
                      ) : (
                        "Not Connected"
                      )}
                    </Badge>
                  </div>
                </CardHeader>
                <CardContent className="space-y-5">
                  {!config.google_drive.refresh_token ? (
                    <div className="space-y-5">
                      <Button 
                        onClick={authenticateGoogleDrive} 
                        className="w-full h-10 font-medium"
                      >
                        <Cloud className="h-4 w-4 mr-2" />
                        Sign in with Google
                      </Button>
                      
                      <Card className="bg-muted/30 border-dashed">
                        <CardContent className="pt-5">
                          <p className="text-sm font-medium mb-3 text-foreground">How it works</p>
                          <p className="text-sm text-muted-foreground">
                            Click "Sign in with Google" to connect your Google Drive account. 
                            Your browser will open for authentication. Once completed, Clip Drive 
                            will automatically upload your screen recordings to Google Drive.
                          </p>
                        </CardContent>
                      </Card>
                    </div>
                  ) : (
                    <div className="text-center py-10 space-y-5">
                      <div className="inline-flex p-4 rounded-full bg-green-500/10">
                        <CheckCircle className="h-12 w-12 text-green-600 dark:text-green-400" />
                      </div>
                      <div className="space-y-2">
                        <p className="font-semibold text-lg">Successfully Connected</p>
                        <p className="text-sm text-muted-foreground max-w-sm mx-auto">
                          Your Google Drive account is connected and ready. Screen recordings will be automatically uploaded.
                        </p>
                      </div>
                      <Button
                        variant="outline"
                        onClick={() => {
                          setConfig({
                            ...config,
                            google_drive: {
                              ...config.google_drive,
                              refresh_token: null,
                            },
                          });
                        }}
                        className="mt-2"
                      >
                        Disconnect Account
                      </Button>
                    </div>
                  )}
                </CardContent>
              </Card>
            </TabsContent>

            {/* Activity Tab */}
            <TabsContent value="activity" className="mt-0">
              <Card>
                <CardHeader className="pb-4">
                  <div className="flex items-start justify-between gap-4">
                    <div>
                      <CardTitle className="text-lg">Recent Uploads</CardTitle>
                      <CardDescription>
                        View upload history and access shareable links
                      </CardDescription>
                    </div>
                    <Button
                      onClick={handleManualUpload}
                      className="shrink-0"
                      disabled={!config?.google_drive.refresh_token || !config?.enabled}
                    >
                      <Upload className="h-4 w-4 mr-2" />
                      Upload Videos
                    </Button>
                  </div>
                </CardHeader>
                <CardContent className="min-h-[400px]">
                  {uploads.length === 0 ? (
                    <div 
                      onClick={handleManualUpload}
                      className={`text-center py-16 space-y-4 cursor-pointer transition-all ${
                        config?.google_drive.refresh_token && config?.enabled
                          ? "border-2 border-dashed border-muted-foreground/25 rounded-lg hover:border-primary/50 hover:bg-accent/30"
                          : ""
                      }`}
                    >
                      <div className="inline-flex p-4 rounded-full bg-muted/50">
                        <Upload className="h-10 w-10 text-muted-foreground/50" />
                      </div>
                      <div className="space-y-1.5">
                        <p className="font-semibold text-base">No uploads yet</p>
                        <p className="text-sm text-muted-foreground max-w-sm mx-auto">
                          {!config?.google_drive.refresh_token
                            ? "Please connect Google Drive in the Cloud Providers tab to start uploading."
                            : config?.enabled
                            ? "Click here or use 'Upload Videos' button to select video files"
                            : "Please enable Clip Drive in settings to start uploading."}
                        </p>
                      </div>
                    </div>
                  ) : (
                    <div className="space-y-2.5">
                      {uploads.map((upload) => (
                        <div 
                          key={upload.id} 
                          className="group flex items-center gap-4 p-4 rounded-lg border bg-card hover:bg-accent/50 transition-all duration-200 hover:shadow-sm"
                        >
                          <div className="shrink-0">
                            {upload.status === "Completed" && (
                              <div className="p-2 rounded-full bg-green-500/10">
                                <CheckCircle className="h-5 w-5 text-green-600 dark:text-green-400" />
                              </div>
                            )}
                            {upload.status === "Failed" && (
                              <div className="p-2 rounded-full bg-destructive/10">
                                <XCircle className="h-5 w-5 text-destructive" />
                              </div>
                            )}
                            {upload.status === "Uploading" && (
                              <div className="p-2 rounded-full bg-primary/10">
                                <Loader2 className="h-5 w-5 animate-spin text-primary" />
                              </div>
                            )}
                            {upload.status === "Pending" && (
                              <div className="p-2 rounded-full bg-muted">
                                <Upload className="h-5 w-5 text-muted-foreground" />
                              </div>
                            )}
                          </div>
                          
                          <div className="flex-1 min-w-0 space-y-1.5">
                            <p className="font-medium text-sm truncate">
                              {upload.file_path.split("/").pop()}
                            </p>
                            <div className="flex items-center gap-2 flex-wrap">
                              <Badge 
                                variant={
                                  upload.status === "Completed" ? "success" :
                                  upload.status === "Failed" ? "destructive" :
                                  upload.status === "Uploading" ? "default" : "secondary"
                                }
                                className="text-xs font-medium"
                              >
                                {upload.status}
                                {upload.status === "Uploading" && ` • ${Math.round(upload.progress)}%`}
                              </Badge>
                              {upload.error && (
                                <p className="text-xs text-destructive font-medium truncate max-w-xs">
                                  {upload.error}
                                </p>
                              )}
                            </div>
                            {(upload.file_size || upload.duration_seconds) && (
                              <div className="flex items-center gap-3 text-xs text-muted-foreground">
                                {upload.file_size && (
                                  <span>{formatFileSize(upload.file_size)}</span>
                                )}
                                {upload.duration_seconds && (
                                  <span>{formatDuration(upload.duration_seconds)}</span>
                                )}
                              </div>
                            )}
                          </div>
                          
                          {upload.url && (
                            <Button
                              size="icon"
                              variant="ghost"
                              onClick={() => copyToClipboard(upload.url!, upload.id)}
                              title={copiedTaskId === upload.id ? "Copied!" : "Copy shareable link"}
                              className="shrink-0 opacity-0 group-hover:opacity-100 transition-opacity"
                            >
                              {copiedTaskId === upload.id ? (
                                <Check className="h-4 w-4 text-green-600 dark:text-green-400" />
                              ) : (
                                <Copy className="h-4 w-4" />
                              )}
                            </Button>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                </CardContent>
              </Card>
            </TabsContent>
          </div>
        </div>
      </Tabs>

      {/* Footer */}
      <footer className="border-t bg-card/50 backdrop-blur">
        <div className="px-6 py-4">
          <div className="max-w-3xl mx-auto flex justify-end gap-3">
            <Button
              variant="outline"
              onClick={() => invoke("hide_main_window")}
              className="h-9"
            >
              Close
            </Button>
          </div>
        </div>
      </footer>
    </div>
  );
}

export default App;
