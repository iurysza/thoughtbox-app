#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::ai_client::{AiClient, AiConfig, Asked, Message, NoKeychain, Provider, Wire};
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::net::TcpListener;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
    use std::sync::mpsc;

    fn read_http_request(stream: &TcpStream) -> (String, Value) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut head = String::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
            head.push_str(&line);
        }
        let len = head
            .lines()
            .find_map(|l| {
                let (n, v) = l.split_once(':')?;
                n.eq_ignore_ascii_case("content-length")
                    .then(|| v.trim().parse::<usize>().ok())?
            })
            .unwrap_or(0);
        let mut body = vec![0u8; len];
        if len > 0 {
            reader.read_exact(&mut body).unwrap();
        }
        (head, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    fn local_client(provider: Provider, base: &str) -> AiClient {
        let mut cfg = AiConfig::for_provider(provider);
        cfg.endpoint = Some(base.to_string());
        cfg.model = Some("qwen3.5:27b".into());
        AiClient::new(&cfg, &HashMap::new(), &NoKeychain)
    }

    fn sse_chunk(data_line: &str) -> String {
        let payload = format!("{data_line}\n\n");
        format!("{:x}\r\n{payload}\r\n", payload.len())
    }

    #[test]
    fn local_endpoint_emits_reasoning_none_low_temp_compact_tokens_and_no_cut_short_retry() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let seen_count = Arc::new(AtomicUsize::new(0));
        let seen_count_bg = Arc::clone(&seen_count);
        let (tx, rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let responses = [
                // 1. Provider::Local structured JSON pass -> 200 OK
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n{}{}0\r\n\r\n",
                    sse_chunk(&format!(
                        "data: {}",
                        json!({"choices":[{"index":0,"delta":{"content":"{\"fixes\":[]}"},"finish_reason":null}]})
                    )),
                    sse_chunk(&format!(
                        "data: {}",
                        json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]})
                    )),
                ),
                // 2. Provider::Custom on 127.0.0.1 -> CutShort (must NOT retry 2x/4x!)
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n{}0\r\n\r\n",
                    sse_chunk(&format!(
                        "data: {}",
                        json!({"choices":[{"index":0,"delta":{},"finish_reason":"length"}]})
                    )),
                ),
                // 3. Older local server refusing reasoning_effort -> 400 then 200 without reasoning_effort
                {
                    let err =
                        json!({"error":{"message":"unknown field: reasoning_effort"}}).to_string();
                    format!(
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{err}",
                        err.len()
                    )
                },
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n{}{}0\r\n\r\n",
                    sse_chunk(&format!(
                        "data: {}",
                        json!({"choices":[{"index":0,"delta":{"content":"ok"},"finish_reason":null}]})
                    )),
                    sse_chunk(&format!(
                        "data: {}",
                        json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]})
                    )),
                ),
            ];
            for resp in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                seen_count_bg.fetch_add(1, AtomicOrdering::SeqCst);
                let (_head, body) = read_http_request(&stream);
                let _ = tx.send(body);
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let schema = json!({"type":"object","properties":{"fixes":{"type":"array"}}});
        let asked = Asked {
            messages: vec![Message::user("Check typos.")],
            max_tokens: Some(12_000),
            effort: Some("low".into()),
            schema: Some(schema),
            temperature: None,
        };

        // 1. Provider::Local enforces reasoning_effort="none", temperature=0.2, max_tokens<=4096.
        let local = local_client(Provider::Local, &base);
        assert!(local.is_local());
        assert_eq!(local.complete(&asked).unwrap(), "{\"fixes\":[]}");
        let req1 = rx.recv().unwrap();
        assert_eq!(req1["reasoning_effort"], "none");
        assert_eq!(req1["temperature"], 0.2);
        assert_eq!(req1["max_tokens"], 4096);

        // 2. Provider::Custom on localhost is local and NEVER triggers 2x/4x CutShort retries.
        let custom_local = local_client(Provider::Custom, &base);
        assert!(custom_local.is_local());
        assert_eq!(custom_local.complete(&asked), Err(AiError::CutShort));
        let req2 = rx.recv().unwrap();
        assert_eq!(req2["reasoning_effort"], "none");
        assert_eq!(req2["temperature"], 0.2);
        assert_eq!(seen_count.load(AtomicOrdering::SeqCst), 2);

        // 3. Local server refusing reasoning_effort falls back cleanly by stripping it.
        let fallback_client = local_client(Provider::Local, &base);
        assert_eq!(fallback_client.complete(&asked).unwrap(), "ok");
        let req3 = rx.recv().unwrap();
        let req4 = rx.recv().unwrap();
        assert_eq!(req3["reasoning_effort"], "none");
        assert!(req4.get("reasoning_effort").is_none());
        server.join().unwrap();
    }

    #[test]
    fn reasoning_only_sse_stream_hits_deadlines_instead_of_hanging_forever() {
        let run_case = |timeouts: RequestTimeouts, field: &'static str| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}/v1", listener.local_addr().unwrap());
            let (done_tx, done_rx) = mpsc::channel();
            let server = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = read_http_request(&stream);
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
                if stream.write_all(head.as_bytes()).is_err() {
                    let _ = done_tx.send(true);
                    return;
                }
                let chunk = sse_chunk(&format!(
                    "data: {}",
                    json!({"choices":[{"index":0,"delta":{field:"still thinking..."},"finish_reason":null}]})
                ));
                let mut disconnected = false;
                for _ in 0..80 {
                    if stream.write_all(chunk.as_bytes()).is_err() {
                        disconnected = true;
                        break;
                    }
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "test SSE server paces chunks to exceed client total timeout"
                    )]
                    thread::sleep(Duration::from_millis(35));
                }
                let _ = done_tx.send(disconnected);
            });

            let client = local_client(Provider::Local, &base).with_timeouts(timeouts);
            let asked = Asked {
                messages: vec![Message::user("Hi")],
                max_tokens: Some(512),
                effort: Some("none".into()),
                schema: None,
                temperature: None,
            };
            let started = Instant::now();
            let result = client.complete(&asked);
            let elapsed = started.elapsed();
            assert_eq!(result, Err(AiError::Timeout));
            assert!(
                elapsed < Duration::from_secs(2),
                "reasoning-only SSE should abort promptly, took {elapsed:?}"
            );
            let disconnected = done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(disconnected, "server should observe client disconnect");
            server.join().unwrap();
        };

        // 1. reasoning_without_content deadline fires even though chunks arrive every 35 ms.
        run_case(
            RequestTimeouts {
                idle: Duration::from_secs(5),
                total: Duration::from_secs(5),
                first_content: Duration::from_secs(5),
                reasoning_without_content: Duration::from_millis(220),
            },
            "reasoning",
        );

        // 2. first_content deadline fires even with reasoning_content chunks every 35 ms.
        run_case(
            RequestTimeouts {
                idle: Duration::from_secs(5),
                total: Duration::from_secs(5),
                first_content: Duration::from_millis(220),
                reasoning_without_content: Duration::from_secs(5),
            },
            "reasoning_content",
        );
    }

    #[test]
    fn wall_clock_total_deadline_stops_endless_content_stream() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = read_http_request(&stream);
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
            if stream.write_all(head.as_bytes()).is_err() {
                return;
            }
            let chunk = sse_chunk(&format!(
                "data: {}",
                json!({"choices":[{"index":0,"delta":{"content":"word "},"finish_reason":null}]})
            ));
            for _ in 0..80 {
                if stream.write_all(chunk.as_bytes()).is_err() {
                    break;
                }
                #[expect(
                    clippy::disallowed_methods,
                    reason = "test SSE server paces chunks past max_bytes/total timeout"
                )]
                thread::sleep(Duration::from_millis(40));
            }
        });

        let client = local_client(Provider::Local, &base).with_timeouts(RequestTimeouts {
            idle: Duration::from_secs(5),
            total: Duration::from_millis(260),
            first_content: Duration::from_secs(5),
            reasoning_without_content: Duration::from_secs(5),
        });
        let asked = Asked {
            messages: vec![Message::user("Stream forever")],
            max_tokens: Some(512),
            effort: Some("none".into()),
            schema: None,
            temperature: None,
        };
        let started = Instant::now();
        assert_eq!(client.complete(&asked), Err(AiError::Timeout));
        assert!(started.elapsed() < Duration::from_secs(2));
        server.join().unwrap();
    }

    #[test]
    fn cancelling_stalled_tcp_stream_aborts_quickly_and_drops_server_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let (eof_tx, eof_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = read_http_request(&stream);
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
            let _ = stream.write_all(head.as_bytes());
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut probe = [0u8; 16];
            let observed_close = match stream.read(&mut probe) {
                Ok(0) => true,
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe
                    ) =>
                {
                    true
                }
                _ => false,
            };
            let _ = eof_tx.send((observed_close, Instant::now()));
        });

        let cancel = CancelToken::new();
        let cancel_bg = cancel.clone();
        let (cancelled_at_tx, cancelled_at_rx) = mpsc::channel();
        let trigger = thread::spawn(move || {
            #[expect(
                clippy::disallowed_methods,
                reason = "test waits for streaming request to establish before cancelling"
            )]
            thread::sleep(Duration::from_millis(80));
            let at = Instant::now();
            cancel_bg.cancel();
            let _ = cancelled_at_tx.send(at);
        });

        let client = local_client(Provider::Local, &base);
        let asked = Asked {
            messages: vec![Message::user("Stall")],
            max_tokens: Some(512),
            effort: Some("none".into()),
            schema: None,
            temperature: None,
        };
        let res = client.complete_with_cancel(&asked, &cancel);
        let finished_at = Instant::now();
        let cancelled_at = cancelled_at_rx.recv().unwrap();
        assert_eq!(res, Err(AiError::Cancelled));
        let abort_latency = finished_at.saturating_duration_since(cancelled_at);
        assert!(
            abort_latency < Duration::from_millis(600),
            "cancel should abort within ~250ms, took {abort_latency:?}"
        );

        let (observed_close, server_eof_at) = eof_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(
            observed_close,
            "mock server must observe clean EOF when client drops TcpStream"
        );
        let eof_latency = server_eof_at.saturating_duration_since(cancelled_at);
        assert!(
            eof_latency < Duration::from_millis(600),
            "server should observe EOF promptly, took {eof_latency:?}"
        );
        trigger.join().unwrap();
        server.join().unwrap();
    }

    #[test]
    fn cancelling_stalled_curl_request_kills_child_and_closes_socket() {
        if !Path::new("/usr/bin/curl").exists() {
            return;
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/v1/chat/completions",
            listener.local_addr().unwrap()
        );
        let (eof_tx, eof_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = read_http_request(&stream);
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut probe = [0u8; 16];
            let observed_close = matches!(stream.read(&mut probe), Ok(0) | Err(_));
            let _ = eof_tx.send(observed_close);
        });

        let cancel = CancelToken::new();
        let cancel_bg = cancel.clone();
        let trigger = thread::spawn(move || {
            #[expect(
                clippy::disallowed_methods,
                reason = "test waits for non-streaming request to park on socket before cancelling"
            )]
            thread::sleep(Duration::from_millis(100));
            cancel_bg.cancel();
        });

        let headers = Wire::OpenAi.headers(None);
        let started = Instant::now();
        let watch = RequestWatch::new(RequestTimeouts::default(), cancel);
        let res = exchange_curl("POST", &url, &headers, Some(b"{}"), watch, true);
        let elapsed = started.elapsed();
        assert!(
            matches!(res, Err(AiError::Cancelled)),
            "expected Cancelled from curl, got {:?}",
            res.err()
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "curl cancel took too long: {elapsed:?}"
        );
        assert!(eof_rx.recv_timeout(Duration::from_secs(2)).unwrap());
        trigger.join().unwrap();
        server.join().unwrap();
    }
}
