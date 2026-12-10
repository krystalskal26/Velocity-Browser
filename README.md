# Velocity Browser On Rust

Velocity is a Windows-first browser shell written in Rust. It uses Microsoft Edge WebView2 as the browser engine, which provides a maintained Chromium implementation with JavaScript, WebAssembly, WebGL, site isolation, and the WebView2 security boundary. Rust owns the application shell, tab/session state, navigation policy, cache policy, ad blocking, and lifecycle management.

## Workspace

- `browser-core` owns tabs, history, bookmarks, and session serialization.
- `browser-ui` owns the native window and WebView2 tab host.
- `browser-network` provides bounded DNS caching and asynchronous network helpers for browser services.
- `browser-cache` implements HTTP freshness and an in-memory LRU response cache.
- `browser-memory` tracks tab activity and eviction candidates.
- `browser-adblock` evaluates host and URL filter rules.
- `browser-security` enforces navigation and permission policy for app-controlled requests.

## Run

Install the stable Rust toolchain and the WebView2 runtime, then run:

```powershell
cargo run -p browser-ui
```

The current release opens a real WebView2 browser window with tabs, address navigation and search fallback, session restore, history, bookmarks, downloads, tab groups, a library panel, EasyList-compatible network blocking, and a WebView2 profile. WebView2 uses its normal Chromium sandbox and security policies.

The browser stores its profile in `%LOCALAPPDATA%\Velocity`. Set `VELOCITY_PROFILE` to use a separate profile for tests or portable packaging. A `portable.flag` beside the executable selects a `VelocityData` folder beside the executable.

The app supports `F11`, `Ctrl+T`, `Ctrl+W`, `Ctrl+Shift+T`, `Ctrl+L`, `Ctrl+D`, `Ctrl+H`, `Ctrl+J`, `Alt+Left`, `Alt+Right`, and `F5`. The title bar is native, and the window supports normal Windows moving, minimizing, maximizing, and resizing.

## Architecture decision

CEF was considered for a fully bundled Chromium runtime. WebView2 is the initial Windows implementation because the runtime is maintained by Microsoft, ships with Windows 11 and most Windows 10 installations, and has a stable Rust integration through `wry`. The engine boundary is isolated in `browser-ui`, so a later CEF backend can implement the same `BrowserEngine` contract without changing browser state, cache, or security modules.
