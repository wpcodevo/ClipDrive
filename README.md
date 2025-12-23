# Clip Drive 🎥☁️

A cross-platform desktop application built with Tauri that automatically uploads screen recordings to cloud storage and copies shareable links to your clipboard. Works on macOS, Windows, and Linux.

## Features

✨ **Automatic Upload** - Watches for new screen recordings and uploads them automatically  
📋 **Clipboard Integration** - Instantly copies shareable links to your clipboard  
🔔 **Native Notifications** - Get notified when uploads complete  
🎯 **System Tray** - Runs in the background with easy access from the menu bar  
☁️ **Google Drive Support** - Upload to Google Drive  
⚙️ **Configurable** - Customize watch directories, auto-upload settings, and more  
🎨 **Modern UI** - Beautiful, intuitive settings interface

## Development Build

```bash
# Install dependencies
bun install

# Create .env file from example
cp src-tauri/example.env .env

# Edit .env and add your Google OAuth credentials
# GOOGLE_CLIENT_ID=your-client-id
# GOOGLE_CLIENT_SECRET=your-client-secret

# Run in development mode
bun run tauri dev
```

## Production Build

```bash
# Set environment variables BEFORE building (they will be embedded in the binary)
# macOS/Linux:
export GOOGLE_CLIENT_ID="your-client-id"
export GOOGLE_CLIENT_SECRET="your-client-secret"

# Windows (PowerShell):
$env:GOOGLE_CLIENT_ID="your-client-id"
$env:GOOGLE_CLIENT_SECRET="your-client-secret"

# Windows (CMD):
set GOOGLE_CLIENT_ID=your-client-id
set GOOGLE_CLIENT_SECRET=your-client-secret

# Build the app
bun run tauri build  
```

**Note:** Environment variables MUST be set before running `bun run tauri build`. They will be embedded into the binary at compile time.
