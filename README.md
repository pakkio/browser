# 🗂️ Modern File Browser

A sleek, modern web-based file browser with support for multiple file types including PDFs and comic book archives. Built with Node.js and Express, featuring a stunning glassmorphism UI.

There are three ways to run it:

| | What it is | Needs Node.js |
|---|---|---|
| **[Native desktop app](#-native-desktop-app-fbexe)** (`fb.exe`, `gui-rs/`) | Windows program drawn natively (egui); no browser or server port | no |
| **[Rust server](#rust-server)** (`server-rs/`, [MSI installer](#msi-installer)) | the web app in its own window or in any browser | only for mega.nz |
| **[Node server](#-quick-start)** (`server.js`) | the web app, for development and other platforms | yes |

![File Browser Screenshot](https://via.placeholder.com/800x400/667eea/ffffff?text=Modern+File+Browser)

## ✨ Features

### 🔐 Authentication Control
- **Conditional Authentication**: Enable/disable OAuth2 authentication via environment variable
- **Google OAuth2 Integration**: Secure login when authentication is enabled
- **Session Management**: Persistent user sessions with configurable timeouts

### 📁 File Management
- **Directory Navigation** - Browse folders with intuitive breadcrumb navigation
- **File Type Icons** - Visual indicators for different file types
- **Smooth Animations** - Fluid hover effects and transitions
- **Security**: Path traversal protection and access control

### 📄 Document Support
- **PDF Viewer** - Enhanced navigation with **double-page and cover modes enabled by default**, text selection overlay, keyboard shortcuts
- **EPUB Reader** - E-book support with **double-chapter and cover modes enabled by default**, enhanced typography and styling
- **Office Documents** - DOCX, XLSX, PPTX preview and rendering
- **Comic Book Archives** - Support for CBZ (ZIP) and CBR (RAR) formats with page navigation. Automatically handles misnamed `.cbr` files that are actually ZIP archives.
- **Code Highlighting** - Syntax highlighting with **double-page mode enabled by default** for better code review
- **Text Files** - Enhanced text viewing with **double-page and cover modes enabled by default**, pagination support
- **Subtitles** - SRT subtitle file support with enhanced formatting

### 🎨 Media Support
- **Images** - JPG, JPEG, PNG, GIF, WebP, BMP, SVG preview
- **Video** - MP4, AVI, MOV, MKV, WebM playback with controls (AVI with real-time transcoding)
  - **Subtitle Support** - Automatic detection and loading of SRT/VTT subtitle files
  - **Manual Subtitle Selection** - Choose custom subtitle files for any video
  - **Multi-language Support** - Detect and display subtitles in multiple languages
- **Audio** - MP3, WAV, FLAC, OGG, AAC playback with controls

### 🎯 Modern UI
- **Glassmorphism Design** - Translucent panels with backdrop blur
- **Purple Gradient Theme** - Stunning color scheme
- **Responsive Layout** - Works on desktop and mobile
- **Custom Scrollbars** - Themed scrolling experience

## 🖥️ Native desktop app (fb.exe)

For Windows 10/11, 64-bit.

### Install

1. **Install the prerequisites first.** `fb.exe` is a single file and does **not** include or download any of them. Open PowerShell and run:
   ```powershell
   # REQUIRED - fb.exe does not start without it
   winget install Microsoft.VCRedist.2015+.x64
   # FFmpeg (ffmpeg, ffprobe) - needed to play video and audio
   winget install Gyan.FFmpeg
   # Poppler (pdftoppm, pdfinfo, pdftotext) - needed to read PDF
   winget install oschwartz10612.Poppler
   ```
   **Ghostscript** (optional, for PDFs Poppler cannot render) is not on winget: download `gs*w64.exe` from [ghostpdl-downloads](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases), install it, and add its `bin` folder (for example `C:\Program Files\gs\gs10.08.0\bin`) to `PATH`.

   **Check** in a *new* terminal. Each command must print a version; "not recognized" means that program is missing or not on `PATH`:
   ```powershell
   ffmpeg -version
   ffprobe -version
   pdftoppm -v
   pdfinfo -v
   gswin64c -version    # only if you installed Ghostscript
   ```
2. **Download `fb.exe`** from the [latest release](https://github.com/pakkio/browser/releases/latest).
3. **Put it in a folder you can write to**, for example `D:\Tools\FileBrowser` (not `C:\Program Files`), so it can update itself.
4. **Open a new terminal** (so the new `PATH` is seen) and run it:
   ```powershell
   D:\Tools\FileBrowser\fb.exe "D:\My Files"
   ```
   Or double-click it: it opens `Z:\` if present, else the current folder. `Ctrl+O` switches folder, `?` lists the keys.

Windows may warn that the program is from an unknown publisher (it is not code-signed): choose **More info → Run anyway**.

### Prerequisites at a glance

| Software | Required? | Needed for | Without it |
|---|---|---|---|
| Microsoft Visual C++ Redistributable 2015-2022 (x64) | **yes** | running `fb.exe` | it does not start (`VCRUNTIME140.dll` not found) |
| FFmpeg (`ffmpeg`, `ffprobe` on `PATH`) | for media | video and audio playback, video thumbnails | no playback or video thumbnails |
| Poppler (`pdftoppm`, `pdfinfo`, `pdftotext` on `PATH`) | for PDF | PDF pages, text for AI summaries | PDF pages only if Ghostscript is installed |
| Ghostscript (`gs` or `gswin64c` on `PATH`) | optional | fallback when Poppler cannot render a PDF | those PDFs do not render |

Comics, ZIP and RAR archives, EPUB, Office files, images and 3D models need nothing extra. Node.js, a web browser, WebView2, Blender and `unrar` are **not** needed by `fb.exe`.

### Updates

At startup `fb.exe` looks for a newer release on GitHub. If there is one, it downloads it, checks its SHA-256 and replaces itself; click **Restart to use vX.Y.Z** in the status bar (or just start it again later). No newer release, or no network: nothing happens.

- Versions before 3.4.0 cannot update themselves: download the new `fb.exe` once by hand.
- To turn updates off, set the environment variable `FB_NO_UPDATE=1`.

### Build from source

1. Install the [Rust](https://rustup.rs) toolchain (stable) and the Visual Studio **C++ Build Tools** (the RAR library is C++).
2. Build and test:
   ```powershell
   cd gui-rs
   cargo build --release    # result: gui-rs\target\release\fb.exe
   cargo test --release
   ```

## 🚀 Quick Start

### Prerequisites
- Node.js 18+ (Node server only)
- The external programs below. The server starts without them, but each one a feature needs must be on the `PATH` of the machine running it.

| Program | Needed for | Package (Debian/Ubuntu) |
|---|---|---|
| **FFmpeg** (`ffmpeg`, `ffprobe`) | video thumbnails, AVI/WMV/etc. transcoding, codec checks | `ffmpeg` |
| **Poppler** (`pdfinfo`, `pdftoppm`) | PDF page count and PDF page images | `poppler-utils` |
| **Ghostscript** (`gs`) | PDF validation; also needed by the GraphicsMagick fallback | `ghostscript` |
| **GraphicsMagick** (`gm`) | optional fallback for PDF page images when `pdftoppm` is missing (used by `pdf2pic`) | `graphicsmagick` |
| **unrar** (optional, recommended) | fast `.cbr` listing and extraction, and videos inside `.cbr`; used whenever it is found (on `PATH`, or WinRAR's `UnRAR.exe`), otherwise comic pages fall back to the built-in `node-unrar-js` | `unrar` (non-free) |
| **just** (optional) | `just run` / `just test` shortcuts | see [just](https://github.com/casey/just) |

Plain images, text, Markdown, JSON, audio and video that browsers can play need nothing extra.

### Installation

#### System Dependencies (Linux/Ubuntu/Debian)
```bash
sudo apt update
sudo apt install ffmpeg poppler-utils ghostscript graphicsmagick
# optional: sudo apt install unrar
```

#### System Dependencies (macOS)
```bash
brew install ffmpeg poppler ghostscript graphicsmagick
# optional: brew install rar
```

#### Application Setup
```bash
# Clone the repository
git clone <repository-url>
cd browser

# Install Node.js dependencies
npm install

# Set up environment (optional - auth disabled by default)
cp .env.example .env
# Edit .env to configure authentication

# Start the server
npm start
```

### Windows

The server runs on Windows Node. Install the programs from the table above and make sure their folders are on `PATH`. Open a new terminal afterwards so the updated `PATH` is picked up.

#### MSI installer

`installer\build.ps1` builds a small (about 4 MB) per-user MSI around the Rust server
(`filebrowser.exe`, see [Rust server](#rust-server)); it needs Rust (`cargo`) and Node/npm on the
build machine. Right after installing, it fetches every tool that is not already on the machine
(FFmpeg, the PDF tools Poppler and Ghostscript, and Node.js for mega.nz; internet needed once) into
`%LOCALAPPDATA%\FileBrowser\tools`, checking each against the pinned SHA-256 in
`installer\tools-manifest.json`. Tools already on `PATH` (your own ffmpeg, Poppler, Ghostscript or
Node.js) are used instead and not downloaded. If a download fails, the next launch tries again; the
server still starts, without video or PDF previews. RAR and CBR archives need nothing extra: the
UnRAR library is built into `filebrowser.exe`. Uninstalling removes the downloaded tools.

When the PDF tools change, run `installer\pack-pdf-tools.ps1` and upload `installer\out\pdf-tools-win64.zip`
as the `tools-1` release asset named in the manifest.

Installed, File Browser opens in its own window (no browser needed): from the Start menu, from
Explorer's right-click menu on any folder or drive, or with `filebrowser [FOLDER]` in a terminal.
Closing the window stops it. `filebrowser --serve [FOLDER]` runs only the server, for any browser
at http://localhost:3000. The window uses Microsoft Edge WebView2, which Windows 10 and 11 include;
its log is `%LOCALAPPDATA%\FileBrowser\app.log`.

#### Rust server

`server-rs/` is a port of the Node server to Rust: the same routes and answers, serving the same
`public/` web app, with no runtime to install. It builds two programs: `filebrowser` (the server,
for a terminal) and `filebrowser-app` (the same server inside its own window, Windows). They are
what the MSI ships; `server.js` remains for development and for platforms without a build.

Building it needs the [Rust](https://rustup.rs) toolchain (stable) and a C++ compiler for the RAR
library (Visual Studio C++ Build Tools on Windows, `build-essential` on Debian/Ubuntu). Node.js is
needed only for the `npm run` shortcuts, the parity tests and mega.nz.

```bash
npm run build:rust            # cargo build --release in server-rs
npm run start:rust -- /mnt/z  # serve a folder (default: the current one)
server-rs/target/release/filebrowser --help
```

It reads the same `.env` settings and uses the same external tools when they are on `PATH`
(`ffmpeg`/`ffprobe`, `pdftoppm`/`pdfinfo`/`pdftotext`, `gs`); RAR archives are read in-process.
mega.nz is reached through `mega-sidecar/`, a small Node.js helper the server starts on demand.

#### Quick install (PowerShell)

Run these once. `D:\Tools` is only an example install folder; drop `--location` to use winget's default.

```powershell
New-Item -ItemType Directory -Force D:\Tools | Out-Null

winget install Rustlang.Rustup                                        # only to build the Rust programs
winget install Gyan.FFmpeg                                            # ffmpeg, ffprobe
winget install oschwartz10612.Poppler --location D:\Tools\Poppler    # pdfinfo, pdftoppm
winget install Casey.Just                                             # optional: just run
```

Not available through winget, install them by hand:

| Program | Where to get it | Notes |
|---|---|---|
| **Ghostscript** | `gs*w64.exe` from [ArtifexSoftware/ghostpdl-downloads](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases) | Silent install: `gs10080w64.exe /S /D=D:\Tools\Ghostscript` (needs admin). It only ships `gswin64c.exe`; copy it to `gs.exe` in the same `bin` folder, because the server calls `gs`. |
| **UnRAR** | `unrarw64.exe` from [rarlab.com/rar_add.htm](https://www.rarlab.com/rar_add.htm) | Self-extracting: `unrarw64.exe -s -d"D:\Tools\UnRAR"`. WinRAR's own `UnRAR.exe` also works and is found without being on `PATH`. |
| **GraphicsMagick** (optional) | `GraphicsMagick-*-Q16-win64-dll.exe` from [SourceForge](https://sourceforge.net/projects/graphicsmagick/files/graphicsmagick-binaries/) | Silent install: `/VERYSILENT /DIR=D:\Tools\GraphicsMagick`. In PowerShell `gm` is an alias of `Get-Member`; the server is not affected. |

Then add the install folders to your user `PATH`, for example:

```powershell
$p = [Environment]::GetEnvironmentVariable('Path','User')
foreach ($d in $dirs) { if ($p -notlike "*$d*") { $p = $p.TrimEnd(';') + ';' + $d } }
[Environment]::SetEnvironmentVariable('Path', $p, 'User')
```

Notes:
*   Install a native `unrar` (or WinRAR) for fast `.cbr` handling. When one is found, the server lists and extracts `.cbr` files with it; without it, `.cbr` comic pages still work through the slower in-process `node-unrar-js`.
*   Over a slow network drive (for example a cloud mount such as RaiDrive) `unrar` can still need a long time for the first page, because it reads the archive in many small pieces.
*   PDF page images and the page count only need Poppler (`pdftoppm`, `pdfinfo`). Ghostscript and GraphicsMagick are only a fallback; Ghostscript is still used for PDF validation.

#### Shortcut: `just run`

`just run` starts the server on port 3000. When it launches Windows Node from WSL it reloads the Windows `PATH` first, so programs installed after WSL started are found without restarting WSL. With no argument it serves Z:\ when it can (mounted at `/mnt/z` in WSL, or through Windows Node when WSL cannot see the drive) and otherwise falls back to `test-files`. `just run PATH` serves any folder and `PORT=4000 just run` changes the port.

The application will be available at `http://localhost:3000`

#### Authentication Setup (Optional)

For secure environments, enable authentication:

1. **Create `.env` file**:
```env
AUTH=TRUE
GOOGLE_CLIENT_ID=your_google_client_id
GOOGLE_CLIENT_SECRET=your_google_client_secret
BASE_URL=http://localhost:3000
```

2. **Google OAuth Setup**:
   - Go to [Google Cloud Console](https://console.cloud.google.com/)
   - Create/select project → APIs & Services → Credentials
   - Create OAuth 2.0 Client ID
   - Add authorized redirect URI: `http://localhost:3000/auth/google/callback`

For local/trusted environments, set `AUTH=FALSE` or omit the `.env` file entirely.

### Custom Directory

Browse a specific directory:
```bash
node server.js /path/to/your/directory
```

### Updating an existing clone

The repository history was rewritten, so every commit hash changed. If you cloned before the rewrite, resync with:
```bash
git fetch && git reset --hard origin/master
```
This discards local commits and uncommitted changes, so save any local work first.

### Android

An Android app (Android 8.0+) wraps the web UI. It is a thin shell around **your own** File Browser server, so it asks for the server address on first launch (for example `192.168.1.10:3000`) and remembers it.

<img src="docs/android-apk-qr.svg" alt="QR code to download the Android APK" width="220" align="right">

Scan the QR code or [download the APK](https://github.com/pakkio/browser/releases/download/android-v1.0.0/FileBrowser-1.0.0.apk), open it on the phone and allow installing from this source when asked. All releases are on the [releases page](https://github.com/pakkio/browser/releases).

- The server must be reachable from the phone (same network or a VPN). Plain `http` is allowed.
- Google sign-in does not work inside the app (Google blocks embedded browsers), so leave `AUTH` off or protect the server another way.
- The mega.nz login can be saved from the phone's Settings. Devices on a private network may do this; set `CREDENTIALS_REMOTE=off` in `.env` to allow only the server machine.
- To build it yourself you need JDK 17+ and the Android SDK (platform 34): run `./gradlew assembleRelease` in `android/`. Signing uses a git-ignored `android/keystore.properties`.

## 🧪 Testing

The application includes a comprehensive test suite with unit tests, integration tests, and security validation.

### Running Tests

```bash
# Run all tests
npm test

# Run tests with coverage report
npm run test:coverage

# Run tests in watch mode during development
npm run test:watch

# Compare the Rust server with the Node server, request by request (build it first)
npm run build:rust && npm run test:parity
```

The parity tests start both servers on identical copies of a generated folder (archives, comics,
EPUB, DOCX, subtitles, and video clips when `ffmpeg` is installed) and require the same status,
headers and body from each. Set `PARITY_TOOLS_PATH` to folders holding Poppler and Ghostscript to
include PDF rendering.

### Test Coverage

The test suite covers:
- **API Endpoints**: All server routes and error conditions
- **File Processing**: PDF, comic, and EPUB handling pipelines
- **Security**: Path traversal and input validation
- **Client Logic**: File filtering, search, and navigation
- **Integration**: Complete workflows and error handling

Current coverage: **69% server coverage** with 22+ comprehensive tests

## 📋 Supported File Types

| Type | Extensions | Features |
|------|------------|----------|
| **Documents** | PDF | **Double-page & cover modes by default**, text selection overlay, keyboard navigation (d/c/t keys) |
| **E-books** | EPUB | **Double-chapter & cover modes by default**, enhanced typography, improved image handling |
| **Office** | DOCX, XLSX, PPTX | Document rendering, spreadsheet viewing |
| **Comics** | CBZ, CBR | Page navigation, archive extraction |
| **Images** | JPG, JPEG, PNG, GIF, WebP, BMP, SVG | Full-size preview, hover effects |
| **Videos** | MP4, AVI, MOV, MKV, WebM | HTML5 video player with controls, AVI transcoding, automatic subtitle detection |
| **Audio** | MP3, WAV, FLAC, OGG, AAC | HTML5 audio player with controls |
| **Subtitles** | SRT | Enhanced formatting with styled time codes |
| **Code/Text** | JS, TS, HTML, CSS, JSON, PY, JAVA, C, CPP, GO, RS, MD, TXT, XML, YAML, SQL | **Double-page & cover modes by default**, syntax highlighting |

## 🎨 UI Features

### File Browser
- **Icon-based navigation** with emoji indicators
- **Hover animations** with 3D transforms
- **Color-coded file types** for quick identification
- **Glassmorphism effects** with translucent backgrounds

### Document Viewer
- **Enhanced PDF Controls** - **Double-page & cover modes enabled by default**, text selection overlay, keyboard shortcuts
- **EPUB Double-Chapter Mode** - **Side-by-side chapter viewing enabled by default** with cover mode and improved styling
- **Text File Double-Page** - **Code and text viewing enabled by default** with syntax highlighting in dual panes and cover mode
- **Keyboard Navigation** - Arrow keys for page navigation, 'd' for double-page toggle, 'c' for cover mode, 't' for text overlay
- **Focus mode (no side panels)** - press **H** (or click the small button in the bottom-left corner) to hide the file list and details panel so the content fills the window; press it again to bring them back. The choice is remembered. If a PDF viewer inside the page has keyboard focus, click outside it first or use the button.
- **Cover Mode** - Proper book-like layout treating first/last pages as covers in double-page view
- **Responsive images** with hover zoom effects
- **Professional typography** with modern fonts

### Technical Details
- **Backdrop filters** for glassmorphism effects
- **CSS Grid/Flexbox** for responsive layouts
- **Custom scrollbars** matching the theme
- **Smooth transitions** using cubic-bezier curves

## 🛠️ Dependencies

### Backend
- **express** - Web server framework
- **pdf2pic** - PDF to image conversion
- **yauzl** - ZIP/CBZ archive extraction
- **node-unrar-js** - RAR/CBR archive extraction

### Development & Testing
- **jest** - Testing framework
- **supertest** - HTTP testing utilities
- **jest-environment-jsdom** - DOM testing environment

### Frontend
- **pdf.js** - PDF rendering with text layer support for text selection
- **highlight.js** - Code syntax highlighting
- **mammoth.js** - DOCX document processing
- **xlsx.js** - Excel spreadsheet processing
- **jszip.js** - ZIP file handling
- **Modern CSS** - Glassmorphism and animations with double-page layouts

## 📁 Project Structure

```
browser/
├── gui-rs/                         # Native desktop app (fb.exe)
├── server-rs/                      # Rust server, also the library behind fb.exe
├── mega-sidecar/                   # Node helper for mega.nz
├── installer/                      # Windows MSI
├── lib/, routes/                   # Node server modules
├── public/                         # Frontend assets
│   ├── index.html                 # Main HTML file
│   ├── script.js                  # Client-side JavaScript
│   ├── style.css                  # Modern glassmorphism styles
│   ├── file-renderer.js           # File type rendering logic
│   ├── auth.js                    # Authentication management
│   ├── annotations.js             # File annotation system
│   └── renderers/                 # Specialized document renderers
│       ├── document-renderers.js  # PDF and EPUB rendering with double-page/cover modes
│       ├── text-renderer.js       # Text and code rendering with double-page/cover modes
│       ├── image-renderer.js      # Image viewing and preview
│       ├── media-renderers.js     # Audio and video playback
│       └── other-renderers.js     # Comics, Office docs, Archives, HTML
├── tests/                          # Test suite
│   ├── server.test.js             # Server-side unit tests
│   ├── client.test.js             # Client-side unit tests
│   └── integration.test.js        # Integration tests
├── server.js                      # Express server with file handling
├── package.json                   # Dependencies and scripts
└── README.md                      # This file
```

## 🔧 API Endpoints

| Endpoint | Method | Description |
|----------|--------|-------------|
| `/api/browse` | GET | List directory contents |
| `/files` | GET | Serve file content |
| `/pdf-preview` | GET | Convert PDF page to image |
| `/comic-preview` | GET | Extract comic page from archive |
| `/epub-preview` | GET | Extract EPUB page content |
| `/video-transcode` | GET | Real-time AVI to WebM transcoding |
| `/subtitle` | GET | Serve SRT/VTT subtitle files (auto-converts SRT to WebVTT) |

## 🎯 Usage Examples

### Browse Files
Navigate through directories by clicking on folders. Files display with appropriate icons based on their type.

### View PDFs
Click on any PDF file to open the enhanced document viewer with:
- **Double-page and cover modes enabled by default** for optimal reading experience
- Page-by-page navigation with Previous/Next buttons
- Text selection overlay for copying PDF text
- Cover mode treats first/last pages as covers in double-page view
- Keyboard shortcuts: Arrow keys (navigation), 'd' (toggle double-page), 'c' (toggle cover mode), 't' (text overlay)

### Read EPUBs  
E-book files open with enhanced reader featuring:
- **Double-chapter and cover modes enabled by default** for optimal reading experience
- Chapter navigation and selection dropdown
- Cover mode treats first/last chapters as covers in double-chapter view
- Improved typography and image handling
- Keyboard shortcuts: Arrow keys (navigation), 'd' (toggle double-chapter), 'c' (toggle cover mode)

### Read Comics
Click on CBZ or CBR files to open the comic reader with page-by-page navigation.

### Preview Code/Text
Text and code files open with enhanced features:
- **Double-page and cover modes enabled by default** for optimal reading/reviewing experience
- Syntax highlighting for programming languages
- Cover mode treats first/last pages as covers in double-page view
- Pagination for large files
- Keyboard shortcuts: Arrow keys (navigation), 'd' (toggle double-page), 'c' (toggle cover mode)

### Play AVI Videos
AVI files are automatically transcoded to WebM format for browser compatibility. The transcoding happens in real-time using FFmpeg, providing seamless playback without requiring pre-conversion.

### Video Subtitles
Videos automatically detect and load matching subtitle files:
- **Automatic Detection** - Looks for `.srt` or `.vtt` files with the same name as the video
- **Multi-language Support** - Detects language codes like `.en.srt`, `.it.srt`, etc.
- **Keyboard Shortcut** - Press `s` or `S` to open subtitle selection dialog with prefix search
- **Prefix Search** - Type to filter available subtitles in the current directory
- **Manual Selection** - Use the "Select Subtitle File" button to choose any subtitle file from your computer
- **Format Support** - Both SRT and WebVTT formats supported (SRT auto-converted to WebVTT)
- **Naming Patterns** - Auto-detects: `video.srt`, `video.en.srt`, `video.eng.srt`, `video.english.srt`

## ⌨️ Keyboard Shortcuts

### PDF Viewer
- `←` / `→` Arrow keys - Navigate between pages
- `d` or `D` - Toggle double-page viewing mode (enabled by default)
- `c` or `C` - Toggle cover mode (enabled by default)
- `t` or `T` - Toggle text selection overlay

### EPUB Reader
- `←` / `→` Arrow keys - Navigate between chapters
- `d` or `D` - Toggle double-chapter viewing mode (enabled by default)
- `c` or `C` - Toggle cover mode (enabled by default)

### Text/Code Viewer
- `←` / `→` Arrow keys - Navigate between pages
- `d` or `D` - Toggle double-page viewing mode (enabled by default)
- `c` or `C` - Toggle cover mode (enabled by default)

### Video Player
- `Space` - Play/pause and toggle fullscreen
- `↑` / `↓` Arrow keys - Navigate to previous/next video in directory
- `Page Up` / `Page Down` - Navigate to previous/next video in directory
- `Mouse Wheel` - Fast forward/rewind by 10 seconds
- `s` or `S` - Open subtitle selection dialog with search
- `r` - Mark video with red color
- `g` - Mark video with green color
- `y` - Mark video with yellow color
- `b` - Mark video with blue color
- `c` - Add comment to video
- `1-5` - Rate video with 1-5 stars

### General Navigation
- Click on page numbers or use jump inputs for direct navigation
- All viewers support mouse wheel scrolling within content areas

## 📖 Enhanced Reading Modes

### Double-Page Mode (Default)
All document viewers (PDF, EPUB, Text/Code) start with double-page mode enabled by default for:
- **Better Reading Experience** - Side-by-side pages mimic real book reading
- **Efficient Screen Usage** - Utilizes wider screens effectively
- **Faster Navigation** - See more content at once
- **Code Review** - Compare code sections side-by-side

### Cover Mode (Default)
Cover mode is enabled by default and provides:
- **Proper Book Layout** - First page/chapter displayed alone as front cover
- **Natural Pagination** - Subsequent pages paired correctly (2-3, 4-5, etc.)
- **Rear Cover Handling** - Last page/chapter displayed alone as back cover
- **Professional Presentation** - Mimics real book/magazine reading experience

Both modes can be toggled individually using keyboard shortcuts ('d' for double-page, 'c' for cover mode) if you prefer single-page viewing.

## 🔒 Security Features

- **Path validation** prevents directory traversal attacks
- **File type restrictions** for safe browsing
- **Base directory enforcement** keeps browsing within bounds

## 📱 Responsive Design

The interface adapts to different screen sizes:
- **Desktop**: Side-by-side layout with 350px browser panel
- **Mobile**: Stacked layout with 40/60 height split

## 🎨 Customization

### Colors
The theme uses a purple gradient scheme with glassmorphism effects. Main colors:
- Primary: `#667eea` to `#764ba2`
- Accent: `#ff6b6b` to `#4ecdc4`
- Background: Translucent white overlays

### Animations
- **Hover effects**: 3D transforms with shadows
- **Transitions**: Smooth cubic-bezier curves
- **Loading states**: Spinning indicators

## 🤝 Contributing

1. Fork the repository
2. Create a feature branch
3. Make your changes
4. Test thoroughly
5. Submit a pull request

## 📄 License

This project is licensed under the ISC License.

## 💡 WSL Drive Mounting

For WSL users working with network drives (like RaiDrive):

```bash
# Create mount point
sudo mkdir /mnt/z

# Mount Windows drive in WSL
sudo mount -t drvfs Z: /mnt/z

# For permanent mounting (add to /etc/fstab)
echo 'Z: /mnt/z drvfs defaults 0 0' | sudo tee -a /etc/fstab

# Unmount when done
sudo umount /mnt/z
```

This allows seamless access to Windows network drives from your WSL environment.

## 🙏 Acknowledgments

- **highlight.js** for code syntax highlighting
- **pdf2pic** for PDF processing
- **yauzl** and **node-unrar-js** for archive handling
- Modern CSS techniques for glassmorphism effects