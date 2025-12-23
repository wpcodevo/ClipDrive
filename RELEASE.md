# How to Release Clip Drive

## Prerequisites

1. Build the production app:
```bash
export CLIPDRIVE_CLIENT_ID="your-client-id"
export CLIPDRIVE_CLIENT_SECRET="your-client-secret"
bun run tauri build
```

2. The DMG will be created at:
   `src-tauri/target/release/bundle/dmg/Clip Drive_0.1.0_aarch64.dmg`

## Method 1: GitHub Web UI (Recommended)

1. **Go to your GitHub repository**
   - Navigate to: `https://github.com/yourusername/clipdrive`

2. **Create a new release**
   - Click "Releases" in the right sidebar
   - Click "Create a new release" or "Draft a new release"

3. **Fill in release details**
   - **Tag version**: `v0.1.0` (or `v0.1.0` format)
   - **Release title**: `Clip Drive v0.1.0` (or similar)
   - **Description**: Add release notes, features, bug fixes, etc.

4. **Upload the DMG file**
   - Scroll down to "Attach binaries"
   - Drag and drop `Clip Drive_0.1.0_aarch64.dmg` OR click "Choose your files"
   - Select the DMG file from: `src-tauri/target/release/bundle/dmg/`

5. **Publish the release**
   - Click "Publish release"

## Method 2: GitHub CLI (gh)

```bash
# Install GitHub CLI if you haven't: brew install gh

# Authenticate (if not already)
gh auth login

# Create a release with the DMG
gh release create v0.1.0 \
  --title "Clip Drive v0.1.0" \
  --notes "Initial release of Clip Drive" \
  src-tauri/target/release/bundle/dmg/Clip\ Drive_0.1.0_aarch64.dmg
```

## Method 3: Manual Upload via Git

```bash
# Create a releases directory (optional, for organization)
mkdir -p releases

# Copy DMG to releases with a clean name
cp "src-tauri/target/release/bundle/dmg/Clip Drive_0.1.0_aarch64.dmg" \
   "releases/ClipDrive-v0.1.0-macos.dmg"

# Commit and push (if you want to track releases in repo)
git add releases/ClipDrive-v0.1.0-macos.dmg
git commit -m "Add release v0.1.0"
git push

# Then create release on GitHub and attach the file
```

## Best Practices

1. **Version Tagging**: Use semantic versioning (v0.1.0, v0.1.1, v1.0.0)
2. **Release Notes**: Include:
   - What's new
   - Bug fixes
   - Known issues
   - System requirements (macOS 10.13+)
3. **File Naming**: Use clear names like `ClipDrive-v0.1.0-macos.dmg`
4. **Multiple Architectures**: If building for Intel Macs too, upload both:
   - `Clip Drive_0.1.0_aarch64.dmg` (Apple Silicon)
   - `Clip Drive_0.1.0_x64.dmg` (Intel)

## Example Release Notes Template

```markdown
## Clip Drive v0.1.0

### Features
- ✨ Automatic screen recording uploads
- 📋 Clipboard integration for shareable links
- 🔔 Native notifications
- 🎯 System tray integration
- ☁️ Google Drive support

### Installation
1. Download the DMG file
2. Open the DMG
3. Drag "Clip Drive" to Applications
4. Open Clip Drive and connect your Google Drive account

### Requirements
- macOS 10.13 or later
- Google Drive account

### Notes
- First release
- Requires Google OAuth setup (see README)
```

## Download Link Format

Once published, users can download from:
```
https://github.com/yourusername/clipdrive/releases/download/v0.1.0/Clip-Drive_0.1.0_aarch64.dmg
```

