---
status: accepted
---

# Hybrid AI transport without an external HTTP client crate stack

Thoughtbox implements AI provider HTTP and SSE transport without adding `reqwest`, `hyper`, `tokio` or TLS crates to `Cargo.toml`. HTTPS requests spawn `/usr/bin/curl` and pass both API key headers and JSON request bodies through standard input (never command-line arguments, never following redirects) with a 50 ms watcher thread for cancellation and deadlines. Plain HTTP requests use `std::net::TcpStream` restricted to loopback and local networks with 200 ms poll slices.

```mermaid
flowchart LR
    Req["AiClient + RequestWatch + CancelToken"] --> Check{"HTTPS or local HTTP"}
    Check -->|HTTPS| Curl["/usr/bin/curl via stdin (50ms kill watcher)"]
    Check -->|Local HTTP only| Tcp["std::net::TcpStream (200ms poll slices)"]
    Check -->|Non-local HTTP| Reject["OfflineReason::InTheClear"]
```

## Considered options

- Pulling in an async HTTP and TLS crate stack (`reqwest`, `tokio`, `rustls`) for Cloud and Local AI calls.
- Using macOS's built-in `/usr/bin/curl` for HTTPS and standard-library `TcpStream` for loopback and local-network servers.

## Consequences

- Keeps the dependency tree small and fast to compile, reusing macOS system TLS trust and proxy behavior through `/usr/bin/curl`.
- Passing keys only via stdin and redacting them in `Key::Debug` and `Refusal` ensures secrets never leak into `ps` output, logs or UI messages.
- Plain HTTP is rejected for public hosts (`OfflineReason::InTheClear`) and redirects are never followed, preventing accidental credential leakage.
- Dropping the `TcpStream` within 200 ms on `CancelToken::cancel()` sends an immediate TCP FIN so local servers such as Ollama abort llama.cpp inference promptly, and four layered watchdogs (`idle`, `total`, `first_content`, `reasoning_without_content`) prevent reasoning-only local hangs.
- All transport calls block and must run off the UI thread on GPUI's background executor.
