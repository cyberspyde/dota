use crate::team::{Notifier, SharedTeam};
use futures_util::{SinkExt, StreamExt};
use protocol::{ClientMsg, PlayerState, Role, ServerMsg, PROTOCOL_VERSION};
use std::{
    fmt, io,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{net::TcpStream, sync::{mpsc, watch}};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{error::UrlError, Error, Message},
    MaybeTlsStream, WebSocketStream,
};
use tracing::{info, warn};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const AUTH_TIMEOUT: Duration = Duration::from_secs(5);
const SEND_TIMEOUT: Duration = Duration::from_secs(3);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone, PartialEq, Debug)]
pub struct NetConfig {
    pub url: String,
    pub key: String,
    pub name: String,
}

#[derive(Debug)]
pub(crate) struct ConnectionIssue {
    message: String,
    correction: bool,
}

impl ConnectionIssue {
    fn network(message: impl Into<String>) -> Self {
        Self { message: message.into(), correction: false }
    }

    fn configuration(message: impl Into<String>) -> Self {
        Self { message: message.into(), correction: true }
    }

    pub(crate) fn requires_correction(&self) -> bool {
        self.correction
    }
}

impl fmt::Display for ConnectionIssue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

/// Team keys belong in the key field. Reject URL components that could leak
/// credentials through logs, address displays or requests to the team website.
pub(crate) fn relay_address(input: &str) -> Result<reqwest::Url, ConnectionIssue> {
    let url = reqwest::Url::parse(input)
        .map_err(|_| ConnectionIssue::configuration("Invalid server address. Check Settings > General."))?;
    if !matches!(url.scheme(), "ws" | "wss") || url.host().is_none() {
        return Err(ConnectionIssue::configuration("Invalid server address. Enter the team server domain or a ws:// or wss:// address."));
    }
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err(ConnectionIssue::configuration("Use the server address alone and paste the team key into the separate key field."));
    }
    Ok(url)
}

fn text(msg: &ClientMsg) -> Message {
    Message::Text(serde_json::to_string(msg).expect("serialize").into())
}

fn rejected(message: &str) -> ConnectionIssue {
    let message = message.to_ascii_lowercase();
    if message.contains("key") {
        ConnectionIssue::configuration("The team server rejected the key. Check Settings > General and paste the key from your host.")
    } else if message.contains("version") {
        ConnectionIssue::configuration("The team server rejected this app version. Check for a Team Link update.")
    } else {
        ConnectionIssue::configuration("The team server rejected the sign-in. Ask your host to check the relay log.")
    }
}

fn connect_issue(error: &Error, server: &str) -> ConnectionIssue {
    let message = match error {
        Error::Url(UrlError::TlsFeatureNotEnabled) => {
            return ConnectionIssue::configuration("This app build cannot use secure WebSockets. Update Team Link from your team's download page.");
        }
        Error::Url(UrlError::UnableToConnect(_)) => {
            format!("Can't connect to {server}. Check the address and try another network.")
        }
        Error::Url(_) | Error::HttpFormat(_) => {
            return ConnectionIssue::configuration("Invalid server address. Check Settings > General.");
        }
        Error::Http(response) => {
            let code = response.status().as_u16();
            match code {
                301 | 302 | 307 | 308 | 404 => format!("{server} returned HTTP {code}. Check that the relay endpoint uses /ws."),
                401 | 403 => format!("{server} blocked the WebSocket upgrade (HTTP {code}). Ask your host to check the reverse proxy."),
                502..=504 => format!("{server} is reachable but its relay is unavailable (HTTP {code}). Ask your host to check the relay service."),
                _ => format!("{server} returned HTTP {code} instead of opening a WebSocket."),
            }
        }
        Error::Tls(_) => format!("Secure connection to {server} failed. Check Windows date and time or try another network."),
        Error::Io(error) => {
            let detail = error.to_string().to_ascii_lowercase();
            // DNS and TLS handshake errors may be propagated as I/O errors.
            if matches!(error.raw_os_error(), Some(11001 | 11002 | 11003 | 11004))
                || ["dns", "no such host", "failed to lookup", "nodename"].iter().any(|term| detail.contains(term)) {
                format!("Can't find {server} in DNS. Check the server address or try another network.")
            } else if ["certificate", "tls", "unknownissuer"].iter().any(|term| detail.contains(term)) {
                format!("Secure connection to {server} failed. Check Windows date and time or try another network.")
            } else {
                match error.kind() {
                    io::ErrorKind::ConnectionRefused => format!("{server} refused the connection. Check the server address and port."),
                    io::ErrorKind::TimedOut => format!("Connection to {server} timed out. Check your internet or try another network."),
                    _ => match error.raw_os_error() {
                        Some(code) => format!("Windows could not connect to {server} (network error {code}). Try another network."),
                        None => format!("Could not connect to {server} ({}). Check the address or try another network.", error.kind()),
                    },
                }
            }
        }
        _ => format!("{server} did not open a valid WebSocket. Check the relay address and proxy."),
    };
    ConnectionIssue::network(message)
}

/// The desktop client and the one-shot checks use the same connection and
/// handshake. Game state and callouts wait until the relay accepts the key.
async fn open_session(url: &str, key: &str, name: &str, role: Role) -> Result<(Socket, ServerMsg), ConnectionIssue> {
    if key.trim().is_empty() {
        return Err(ConnectionIssue::configuration("No team key configured. Enter the key from your host in Settings > General."));
    }
    let normalized = crate::setup::relay_url(url);
    let endpoint = relay_address(&normalized)?;
    let server = endpoint.authority();
    let (mut ws, _) = tokio::time::timeout(CONNECT_TIMEOUT, connect_async_with_config(endpoint.as_str(), None, true))
        .await
        .map_err(|_| ConnectionIssue::network(format!("Connection to {server} timed out after 5 seconds. Check your internet or try another network.")))?
        .map_err(|error| connect_issue(&error, server))?;
    let welcome = tokio::time::timeout(AUTH_TIMEOUT, async {
        ws.send(text(&ClientMsg::Hello {
            key: key.trim().to_owned(),
            name: name.to_owned(),
            role,
            version: PROTOCOL_VERSION,
        }))
        .await
        .map_err(|_| ConnectionIssue::network(format!("Lost connection to {server} while sending the team sign-in.")))?;
        while let Some(frame) = ws.next().await {
            match frame {
                Ok(Message::Text(frame)) => match serde_json::from_str::<ServerMsg>(frame.as_str()) {
                    Ok(welcome @ ServerMsg::Welcome { .. }) => return Ok(welcome),
                    Ok(ServerMsg::Error { message }) => return Err(rejected(&message)),
                    Err(_) => {
                        return Err(ConnectionIssue::configuration(format!("{server} sent an unrecognized sign-in response. Check the server address and app version.")));
                    }
                    Ok(_) => {}
                },
                Ok(Message::Close(_)) | Err(_) => break,
                Ok(_) => {}
            }
        }
        Err(ConnectionIssue::network(format!("{server} closed the WebSocket before confirming sign-in.")))
    })
    .await
    .map_err(|_| ConnectionIssue::network(format!("{server} opened a WebSocket but did not confirm sign-in within 5 seconds.")))??;
    Ok((ws, welcome))
}

/// A viewer does not appear in the in-game teammate list.
pub(crate) async fn probe(url: &str, key: &str) -> Result<(), ConnectionIssue> {
    let (mut ws, _) = open_session(url, key, "connection check", Role::Viewer).await?;
    let _ = tokio::time::timeout(SEND_TIMEOUT, ws.close(None)).await;
    Ok(())
}

pub async fn check_connection(url: &str, key: &str) -> Result<(), String> {
    probe(url, key).await.map_err(|issue| issue.to_string())
}

/// Runs forever. Editing the name, key or server drops the current connection
/// and retries immediately.
pub async fn run(
    mut cfg_rx: watch::Receiver<NetConfig>,
    team: SharedTeam,
    notify: Arc<Notifier>,
    mut state_rx: watch::Receiver<Option<PlayerState>>,
    mut out_rx: mpsc::Receiver<ClientMsg>,
) {
    let minimum_backoff = Duration::from_millis(250);
    let mut backoff = minimum_backoff;
    loop {
        let cfg = cfg_rx.borrow_and_update().clone();
        team.lock().unwrap().my_name = cfg.name.clone();
        let session = tokio::select! {
            result = open_session(&cfg.url, &cfg.key, &cfg.name, Role::Player) => result,
            changed = cfg_rx.changed() => {
                if changed.is_err() { return; }
                backoff = minimum_backoff;
                continue;
            }
        };
        let (ws, welcome) = match session {
            Ok(session) => session,
            Err(issue) => {
                fail(&team, &notify, issue.to_string());
                if issue.requires_correction() {
                    if cfg_rx.changed().await.is_err() { return; }
                } else if wait_or_change(&mut cfg_rx, backoff).await {
                    backoff = minimum_backoff;
                } else {
                    backoff = (backoff * 2).min(Duration::from_secs(3));
                }
                continue;
            }
        };
        backoff = minimum_backoff;
        // A callout queued on a previous connection describes an old game moment.
        while out_rx.try_recv().is_ok() {}
        info!("team relay accepted sign-in");
        team.lock().unwrap().apply(welcome);
        notify.poke();
        let (mut tx, mut rx) = ws.split();
        let current = state_rx.borrow_and_update().clone();
        if let Some(state) = current {
            if send(&mut tx, ClientMsg::State { state, enemy: None }).await.is_err() {
                fail(&team, &notify, "Connection dropped while sending player state. Reconnecting.".into());
                wait_or_change(&mut cfg_rx, backoff).await;
                continue;
            }
        }

        let mut ping = tokio::time::interval(Duration::from_secs(2));
        let mut last_pong = Instant::now();
        let mut pending_ping = None;
        let mut ping_id = 0u64;
        let disconnected = loop {
            tokio::select! {
                changed = cfg_rx.changed() => {
                    if changed.is_err() { return; }
                    info!("team relay settings changed");
                    let _ = tokio::time::timeout(SEND_TIMEOUT, tx.close()).await;
                    break "Relay settings changed. Reconnecting.";
                }
                frame = rx.next() => {
                    let t = match frame {
                        Some(Ok(Message::Text(t))) => t,
                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break "Team server connection closed. Reconnecting.",
                        Some(Ok(_)) => continue,
                    };
                    let msg = match serde_json::from_str::<ServerMsg>(t.as_str()) {
                        Ok(m) => m,
                        Err(e) => { warn!("bad frame from relay: {e}"); continue; }
                    };
                    if let ServerMsg::Pong { id, .. } = &msg {
                        if let Some((sent, time)) = pending_ping {
                            if sent == *id {
                                pending_ping = None;
                                last_pong = Instant::now();
                                let rtt = last_pong.duration_since(time).as_secs_f32() * 1000.0;
                                let mut g = team.lock().unwrap();
                                g.rtt_ms = Some(match g.rtt_ms { Some(prev) => prev * 0.7 + rtt * 0.3, None => rtt });
                            }
                        }
                        continue;
                    }
                    if let ServerMsg::Error { .. } = &msg {
                        warn!("the relay returned an application error");
                    }
                    let telemetry = matches!(&msg, ServerMsg::State { .. });
                    team.lock().unwrap().apply(msg);
                    if telemetry { notify.poke_data(); } else { notify.poke(); }
                }
                changed = state_rx.changed() => {
                    if changed.is_err() { return; }
                    let latest = state_rx.borrow_and_update().clone();
                    if let Some(state) = latest {
                        if send(&mut tx, ClientMsg::State { state, enemy: None }).await.is_err() {
                            break "Connection dropped while sending player state. Reconnecting.";
                        }
                    }
                }
                out = out_rx.recv() => {
                    let Some(m) = out else { return };
                    if send(&mut tx, m).await.is_err() {
                        break "Could not send the team callout. Reconnecting.";
                    }
                }
                _ = ping.tick() => {
                    if last_pong.elapsed() >= HEARTBEAT_TIMEOUT {
                        break "The team server stopped answering. Reconnecting.";
                    }
                    if pending_ping.is_none() {
                        ping_id += 1;
                        pending_ping = Some((ping_id, Instant::now()));
                        if send(&mut tx, ClientMsg::Ping { id: ping_id }).await.is_err() {
                            break "Could not check whether the team server is still reachable. Reconnecting.";
                        }
                    }
                }
            }
        };
        fail(&team, &notify, disconnected.into());
        // If settings already changed, start with the new values now.
        if !cfg_rx.has_changed().unwrap_or_default() {
            wait_or_change(&mut cfg_rx, backoff).await;
        }
    }
}

async fn send(sink: &mut futures_util::stream::SplitSink<Socket, Message>, msg: ClientMsg) -> Result<(), ()> {
    tokio::time::timeout(SEND_TIMEOUT, sink.send(text(&msg))).await
        .map_err(|_| ())?
        .map_err(|_| ())
}

async fn wait_or_change(cfg_rx: &mut watch::Receiver<NetConfig>, delay: Duration) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(delay) => false,
        _ = cfg_rx.changed() => true,
    }
}

fn fail(team: &SharedTeam, notify: &Notifier, why: String) {
    let mut g = team.lock().unwrap();
    if !g.connected && g.last_error.as_deref() == Some(why.as_str()) {
        return;
    }
    warn!("{why}");
    g.connected = false;
    g.last_error = Some(why);
    g.rtt_ms = None;
    drop(g);
    notify.poke();
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;

    #[tokio::test]
    async fn probe_waits_for_authenticated_welcome_and_reports_key_rejection() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = format!("ws://{}/ws", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for expected_key in ["local-test-key", "incorrect-test-key"] {
                let (stream, _) = listener.accept().await.unwrap();
                let mut ws = accept_async(stream).await.unwrap();
                let frame = ws.next().await.unwrap().unwrap();
                let hello: ClientMsg = serde_json::from_str(frame.to_text().unwrap()).unwrap();
                assert!(matches!(hello, ClientMsg::Hello { key, role: Role::Viewer, version: PROTOCOL_VERSION, .. } if key == expected_key));
                let reply = if expected_key == "local-test-key" {
                    r#"{"t":"welcome","you":1,"server_ms":0,"members":[]}"#
                } else {
                    r#"{"t":"error","message":"wrong team key"}"#
                };
                ws.send(Message::Text(reply.into())).await.unwrap();
                let _ = tokio::time::timeout(Duration::from_secs(1), ws.next()).await;
            }
        });

        let accepted = probe(&address, "local-test-key").await;
        assert!(accepted.is_ok(), "{accepted:?}");
        let rejected = probe(&address, "incorrect-test-key").await.unwrap_err();
        assert!(rejected.requires_correction());
        assert!(rejected.to_string().contains("rejected the key"));
        assert!(!rejected.to_string().contains("incorrect-test-key"));
        server.await.unwrap();
    }

    #[test]
    fn endpoint_validation_and_connect_diagnostics_do_not_echo_credentials() {
        for url in [
            "wss://player:secret@example.test/ws",
            "wss://example.test/ws?key=secret",
            "wss://example.test/ws#key=secret",
        ] {
            let error = relay_address(url).unwrap_err();
            assert!(error.requires_correction());
            assert!(!error.to_string().contains("secret"));
        }
        let tls = connect_issue(&Error::Url(UrlError::TlsFeatureNotEnabled), "example.test");
        assert!(tls.requires_correction());
        assert!(tls.to_string().contains("secure WebSockets"));
        let dns = connect_issue(&Error::Io(io::Error::from_raw_os_error(11001)), "example.test");
        assert!(dns.to_string().contains("DNS"));
    }
}
