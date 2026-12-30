# Tapline

**Fast, native Windows HTTP/HTTPS debugging proxy built with pure Rust and GPUI.**

Designed as a lightweight, zero-Electron, zero-JVM alternative to Charles, Proxyman, and Fiddler — styled with Windows 11 Fluent Design (inspired by Arke & Argus) and built for both classic web/backend debugging and modern AI/Agent workflows.

## Features

- **Crash-Proof Windows Integration**
  - One-click System Proxy toggle with automatic snapshot backup and a zero-CPU **Watchdog child process** (`--watchdog`) that immediately restores Windows proxy settings even if the app crashes or is force-killed.
  - **Upstream Proxy Chaining & Clash/Mihomo TUN Compatibility**: Auto-detects existing system proxies (`127.0.0.1:7890`, etc.), supports manual HTTP/SOCKS5 upstream proxies with authentication, and provides a configurable Bypass list.
  - **DPAPI-Protected Per-Machine Root CA**: Generates a unique ECDSA P-256 Root CA per machine, encrypts the private key with Windows DPAPI, and installs into `CurrentUser\ROOT` without UAC.
  - **Process Attribution**: Resolves client PID & process name via `GetExtendedTcpTable`, grouping traffic by application (`Apps` view) and detecting port conflicts with owning process name.
  - **Proxy Terminal Launcher**: Opens a Windows Terminal / PowerShell session pre-configured with `HTTP_PROXY`, `HTTPS_PROXY`, `SSL_CERT_FILE`, `REQUESTS_CA_BUNDLE`, `NODE_EXTRA_CA_CERTS`, and `GIT_SSL_CAINFO`.
  - **Mobile Capture (iOS / Android QR & Cert Portal)**: Dedicated Mobile Capture view with real physical LAN adapter selection (filtering Clash/Mihomo TUN `198.18.*` and virtual NICs), GPU-rendered QR code, built-in cert portal (`http://tapline.cert` & direct `http://<LAN-IP>:<port>/cert`), one-click reversible Windows Firewall rule, LAN device approval/revoke queue, and step-by-step iOS/Android guides.

- **Modern Protocol & AI-Era Debugging**
  - **HTTP/1.1 & HTTP/2 MITM** with automatic `Alt-Svc` header stripping (guides browsers to fall back from HTTP/3 QUIC so requests are never silently missed).
  - **First-Class Failure Visibility**: TLS client rejections (SSL Pinning), upstream cert errors, DNS/timeout failures appear directly in the traffic list with root cause, hint, and one-click **Bypass SSL** button.
  - **Real-Time SSE & LLM Stream Assembler**: Streams SSE chunks without buffering delay and auto-assembles **OpenAI Chat / Responses**, **Anthropic Messages**, and **Google Gemini** responses (including thinking/reasoning blocks, tool calls, TTFT, and token counts).
  - **Lossless WebSocket Relay + RFC6455 Frame Inspector**.
  - Automatic `gzip`, `deflate`, `brotli`, and `zstd` decompression, JWT auto-decoding, and Hex dump view.

- **Debugging & Interception Suite**
  - **Map Local**, **Map Remote**, **Rewrite** (Headers, Query, Status, Regex, and **JSONPath** field mutation), **Non-Blocking Inline Breakpoints**, **Block Requests**, **Per-Host Throttling**, and **SSL Bypass** — with method include/exclude (`GET,POST`, `!OPTIONS`), URL exclude patterns, scenario templates, and 1-click rule creation from any captured request.
  - **Repeat**, **Edit & Replay** (with External Editor support), **Two-Request Diff** (`Ctrl+Click` a second row), **Code Export** (`cURL`, `fetch`, `Go net/http`, `Python requests`), **Quick Codec** (Base64 / URL / `\uXXXX` / Timestamp / JWT), **URL Decode & Query Params Table**, and **HAR 1.2** import/export with secret redaction.
  - **Optional Local MCP Server** (disabled by default, `127.0.0.1:19090/mcp`, read-only and auto-redacted by default) so Claude Code / Antigravity can directly inspect recent errors, decode bodies, or read assembled LLM streams.

- **Windows 11 Fluent Craft & Personalization**
  - Full-window Activity Rail navigation (`Traffic`, `Rules`, `Search`, `Codec`, `Settings`), collapsible Inspector for 100% full-width traffic browsing, and full-height right-side drawers.
  - Live **Simplified Chinese / English** switching, **6 curated themes** (`Fluent Dark`, `Fluent Light`, `Obsidian`, `Nord Frost`, `Tokyo Dusk`, `Warm Paper`), Windows System Accent + custom swatches, row density, corner radius, and font size controls.
  - Visual filter builder (no syntax memorization required) alongside structured query filtering.

- **Performance & Memory Discipline**
  - 120fps virtualized GPUI list (`uniform_list`) with Auto-scroll Lock and live Argus-style throughput sparkline.
  - Configurable **Ring Buffer** cap (default 5,000 records) + automatic **Spill-to-Disk** for bodies larger than 256 KB.
  - Multi-session tabs, custom header columns (e.g. `X-Trace-Id`), row color markers, notes, and auto-saved crash recovery snapshots.

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `/` or `Ctrl+F` | Focus filter bar |
| `Ctrl+K` / `Ctrl+Shift+F` | Open Global Full-Text Search |
| `Ctrl+L` | Clear active session |
| `Ctrl+R` | Repeat selected request |
| `Ctrl+B` | Toggle sidebar |
| `Ctrl+Click` (row) | Select second request for Diff |
| `Esc` | Close active drawer |

## Filter Syntax

Combine terms freely in the top filter bar:

```text
status:4xx,5xx method:POST app:chrome host:api duration:>500ms body:"error" !ext:png,css,woff2
```

## Build & Run

```powershell
cargo test --workspace
cargo run -p tapline-app --release
```

## License

MIT License — see [LICENSE](LICENSE) for details.
