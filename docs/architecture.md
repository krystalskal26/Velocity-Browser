# Velocity architecture

## Engine boundary

`browser-ui` embeds Microsoft Edge WebView2 through `wry`. WebView2 supplies the maintained Chromium engine, JavaScript, WebAssembly, WebGL, site isolation, and the platform security boundary. The UI process does not replace Chromium networking or the renderer.

The engine boundary is isolated from `browser-core`. A future CEF backend can implement the same navigation and page-event contract without moving session, cache, ad-block, or memory policy into the renderer process.

## Rust modules

- `browser-core` contains serializable tab, session, history, and bookmark state.
- `browser-ui` owns the native window, WebView2 host, navigation policy, and toolbar IPC.
- `browser-network` provides a bounded, thread-safe DNS cache for browser-owned services.
- `browser-cache` provides an in-memory LRU response cache with HTTP freshness expiry.
- `browser-adblock` evaluates host and substring rules and is designed to load EasyList-compatible lines.
- `browser-memory` tracks activity and identifies safe freeze candidates while protecting audible and unsaved tabs.
- `browser-security` validates browser-controlled navigation schemes.

## Performance constraints

The project avoids artificial delays and does not disable Chromium security features. Network reuse, HTTP/2, HTTP/3, TLS session resumption, decompression, and renderer scheduling remain WebView2 responsibilities until a measured bottleneck justifies a Rust-owned path.

## Current milestone

The current executable milestone uses one WebView2 child per tab, a separate local WebView2 toolbar, persistent session storage, downloads, tab groups, library panels, an EasyList-compatible network filter, and a WiX packaging recipe. Hidden tab views share the same WebView2 environment and profile. Their renderer memory can be reduced further with `WebViewExtWindows::set_memory_usage_level` when measured tab pressure warrants it.
