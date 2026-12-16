//! Cross-process event notification over a shared kevy-server.
//!
//! In the receiver-split topology, a process that delivers mail
//! publishes the user-facing events to a kevy pub/sub channel; other
//! processes (e.g. the core serving web / IMAP-IDLE clients) subscribe
//! and re-inject them into their in-process [`EventBus`]. This
//! *supplements* the in-process broadcast — it never replaces it.
//!
//! Reliability is intentionally best-effort: pub/sub is not durable, so
//! a subscriber that's offline drops messages. The low-frequency
//! reconcile pass (P2) is the durability backstop; notifications only
//! make the live UI feel instant.
//!
//! **Loop guard:** every process stamps published envelopes with its
//! own `origin` id and the subscriber skips its own — so a single
//! process can both publish and subscribe (the monolith, or any fleet
//! member) without echoing its events back to itself.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use kevy_client::Subscriber;

use crate::kevy_net::KevyNetClient;
use mailrs_core::event_bus::{EventBus, SmtpEvent};

pub use mailrs_core::event_bus::NOTIFY_CHANNEL;

/// The SMTP live monitor's two channels. Defined in `core-sidestate`
/// because the reader is a different process in a different crate — see
/// the module docs there for why they are not spelled here.
pub use mailrs_core_sidestate::smtp_monitor::{STATS_CHANNEL, TRACE_CHANNEL};

/// Publishes one SMTP session's protocol trace to [`TRACE_CHANNEL`].
///
/// Unlike [`KevyEventPublisher`] this sends the **bare** `SmtpEvent`,
/// with no origin envelope. The loop guard exists for a process that both
/// publishes and subscribes; nothing subscribes to the trace channel except
/// the monitor in another process, so an envelope here would only mean the
/// reader has to know the envelope's shape — a second place for the wire
/// format to be spelled, and the one that goes wrong silently.
pub struct KevyTracePublisher {
    queue: std::sync::mpsc::SyncSender<Vec<u8>>,
}

impl KevyTracePublisher {
    pub fn new(url: &str) -> Self {
        let url = url.to_owned();
        // One writer preserves the receiver's command/reply order. A slow monitor
        // may miss frames when the queue fills, without blocking SMTP delivery.
        let (queue, frames) = std::sync::mpsc::sync_channel::<Vec<u8>>(1024);
        if let Err(error) = std::thread::Builder::new()
            .name("smtp-trace".into())
            .spawn(move || {
                // Keep a single RESP stream for the lifetime of the monitor writer.
                let mut connection = None;
                for frame in frames {
                    if connection.is_none() {
                        connection = kevy_client::Connection::connect(&url).ok();
                    }
                    if let Some(active) = &mut connection {
                        if active.publish(TRACE_CHANNEL, &frame).is_err() {
                            connection = None;
                        } else {
                            mailrs_ops_report::kevy_contact();
                        }
                    }
                }
            })
        {
            tracing::warn!(%error, "SMTP monitor publisher unavailable");
        }
        Self { queue }
    }
}

impl mailrs_core::event_bus::EventPublisher for KevyTracePublisher {
    fn publish(&self, event: &SmtpEvent) {
        if let Ok(frame) = serde_json::to_vec(event) {
            let _ = self.queue.try_send(frame);
        }
    }
}

/// Publish one counter snapshot. Fire-and-forget, like the event
/// publisher: a monitor nobody is watching must not be able to slow the
/// receiver down, and a missed frame costs one tick of staleness.
pub fn publish_stats(client: &Arc<KevyNetClient>, stats: &crate::stats::ReceiverStats) {
    let Ok(json) = serde_json::to_vec(stats) else {
        return;
    };
    let client = client.clone();
    tokio::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || {
            client.with_conn(|c| {
                c.publish(STATS_CHANNEL, &json)
                    .map(|_| ())
                    .map_err(std::io::Error::from)
            })
        })
        .await;
    });
}

/// Wire envelope: an [`SmtpEvent`] plus the publishing process's
/// `origin` id (for the subscriber's self-skip loop guard).
#[derive(Serialize, Deserialize)]
struct NotifyEnvelope {
    origin: String,
    event: SmtpEvent,
}

/// A unique-per-process origin id: `<pid>-<start-nanos>`. Two processes
/// can't share a pid at the same start instant, so this is collision-
/// free in practice without pulling in a uuid dependency.
pub fn process_origin() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{}", std::process::id(), nanos)
}

/// Publishes cross-process-worthy events to a shared kevy-server.
/// Held by the [`EventBus`]; `publish` is fire-and-forget so a slow or
/// unreachable server never blocks the emitting session.
pub struct KevyEventPublisher {
    client: Arc<KevyNetClient>,
    channel: Vec<u8>,
    origin: String,
}

impl KevyEventPublisher {
    pub fn new(client: Arc<KevyNetClient>, channel: Vec<u8>, origin: String) -> Self {
        Self {
            client,
            channel,
            origin,
        }
    }

    /// Publish `event` to the channel, stamped with this process's
    /// origin. Spawns the blocking RESP publish onto a background task
    /// and returns immediately; publish failures are dropped (the
    /// reconcile pass backstops durability).
    pub fn publish(&self, event: &SmtpEvent) {
        let envelope = NotifyEnvelope {
            origin: self.origin.clone(),
            event: event.clone(),
        };
        let json = match serde_json::to_vec(&envelope) {
            Ok(j) => j,
            Err(_) => return,
        };
        let client = self.client.clone();
        let channel = self.channel.clone();
        tokio::spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                client.with_conn(|c| {
                    c.publish(&channel, &json)
                        .map(|_| ())
                        .map_err(std::io::Error::from)
                })
            })
            .await;
        });
    }
}

impl mailrs_core::event_bus::EventPublisher for KevyEventPublisher {
    fn publish(&self, event: &SmtpEvent) {
        KevyEventPublisher::publish(self, event);
    }
}

/// Spawn the subscriber bridge: a dedicated OS thread that subscribes
/// to `channel` on the kevy-server, blocking-reads published events,
/// and re-emits them into the local `bus` (skipping this process's own
/// publications). Reconnects with a fixed backoff if the connection
/// drops. The thread runs for the life of the process.
pub fn spawn_kevy_notify_bridge(url: String, channel: Vec<u8>, origin: String, bus: EventBus) {
    std::thread::Builder::new()
        .name("kevy-notify-bridge".into())
        .spawn(move || notify_bridge_loop(&url, &channel, &origin, &bus))
        .expect("spawn kevy-notify-bridge thread");
}

fn notify_bridge_loop(url: &str, channel: &[u8], origin: &str, bus: &EventBus) {
    loop {
        if let Ok(mut sub) = Subscriber::connect_channels(url, &[channel]) {
            // drain until the connection errors, then fall through to
            // reconnect.
            while let Ok((_chan, payload)) = sub.recv_message() {
                if let Ok(env) = serde_json::from_slice::<NotifyEnvelope>(&payload)
                    && env.origin != origin
                {
                    bus.emit_local(env.event);
                }
            }
        }
        // connection failed or dropped — back off before reconnecting.
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Publish from one EventBus, receive on another, both over a shared
    // named `mem://` bus (kevy's in-process pub/sub). Proves the
    // publish → subscribe → re-emit path and the origin self-skip guard
    // without a TCP server.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn publish_crosses_to_a_separate_subscriber_bus() {
        let url = "mem://notify-bridge-test";
        // open the bus before either side does: two first connections to
        // a mem:// name at the same moment can each get a store of their own
        let _bus = kevy_client::Connection::connect(url).unwrap();
        let channel = NOTIFY_CHANNEL.to_vec();

        // subscriber side: its own bus + origin, bridge running.
        let sub_bus = EventBus::new(64);
        let mut rx = sub_bus.subscribe();
        spawn_kevy_notify_bridge(
            url.to_string(),
            channel.clone(),
            "subscriber-origin".into(),
            sub_bus.clone(),
        );
        // publisher side: a different origin.
        let client = Arc::new(KevyNetClient::new(url));
        let publisher = KevyEventPublisher::new(client, channel, "publisher-origin".into());
        let event = SmtpEvent::NewMessage {
            user: "u".into(),
            thread_id: "t".into(),
            sender: "s".into(),
            subject: "hi".into(),
            snippet: "sn".into(),
        };

        // pub/sub drops what is published before the bridge has subscribed,
        // and when that happens is up to the scheduler, so publish until the
        // subscriber bus re-emits it locally
        let got = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                publisher.publish(&event);
                if let Ok(got) = tokio::time::timeout(Duration::from_millis(100), rx.recv()).await {
                    break got;
                }
            }
        })
        .await
        .expect("bridge should deliver within timeout")
        .expect("recv ok");
        assert!(matches!(got.event, SmtpEvent::NewMessage { .. }));
    }

    /// The monitor's contract, end to end over kevy's in-process bus:
    /// what lands on the trace channel must parse as a **bare**
    /// `SmtpEvent`, because `webapi` forwards the payload verbatim to
    /// the browser and the browser parses it as one. An envelope here
    /// would reach the page as `{"origin":…}` with no `type`, and the
    /// page's `switch` would silently drop every frame — connected, and
    /// still empty.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn trace_frames_reach_the_wire_in_session_order_as_bare_events() {
        use mailrs_core::event_bus::EventPublisher;

        let url = "mem://trace-shape-test";
        let (tx, rx) = std::sync::mpsc::channel();
        let mut sub = Subscriber::connect_channels(url, &[TRACE_CHANNEL]).unwrap();
        std::thread::spawn(move || {
            for _ in 0..64 {
                tx.send(sub.recv_message().unwrap()).unwrap();
            }
        });

        let publisher = KevyTracePublisher::new(url);
        for n in 0..32 {
            publisher.publish(&SmtpEvent::CommandReceived {
                id: 7,
                command: format!("EHLO mx{n}.example.test"),
                state_before: "Connected".into(),
            });
            publisher.publish(&SmtpEvent::ResponseSent {
                id: 7,
                response: format!("250 mx{n}.example.test"),
                state_after: "Ready".into(),
            });
        }
        for n in 0..32 {
            for expected in [
                format!("EHLO mx{n}.example.test"),
                format!("250 mx{n}.example.test"),
            ] {
                let (chan, payload) = rx.recv_timeout(Duration::from_secs(3)).unwrap();
                assert_eq!(chan, TRACE_CHANNEL);
                let frame = serde_json::from_slice::<SmtpEvent>(&payload).unwrap();
                let text = match frame {
                    SmtpEvent::CommandReceived { id: 7, command, .. } => command,
                    SmtpEvent::ResponseSent {
                        id: 7, response, ..
                    } => response,
                    _ => panic!("unexpected SMTP trace frame"),
                };
                assert_eq!(text, expected);
            }
        }
    }

    /// And the counters, on their own channel, in the shape the reader
    /// deserialises. Same failure mode, different half.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stats_land_on_their_own_channel() {
        let url = "mem://trace-stats-test";
        // open the bus before either side does: two first connections to
        // a mem:// name at the same moment can each get a store of their own
        let _bus = kevy_client::Connection::connect(url).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if let Ok(mut sub) = Subscriber::connect_channels(url, &[STATS_CHANNEL])
                && let Ok((chan, payload)) = sub.recv_message()
            {
                let _ = tx.send((chan, payload));
            }
        });
        let counters = crate::stats::ReceiverCounters::default();
        counters.on_connect();
        counters.on_message();
        let client = Arc::new(KevyNetClient::new(url));

        // published before the subscriber thread has subscribed is dropped,
        // so publish until it arrives
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let (chan, payload) = loop {
            publish_stats(&client, &counters.snapshot());
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(got) => break got,
                Err(_) if std::time::Instant::now() < deadline => continue,
                Err(e) => panic!("stats should reach the channel: {e:?}"),
            }
        };
        assert_eq!(chan, STATS_CHANNEL);
        let stats: crate::stats::ReceiverStats = serde_json::from_slice(&payload).unwrap();
        assert_eq!(stats.total_connections, 1);
        assert_eq!(stats.total_messages, 1);
        assert_eq!(stats.active_connections, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn subscriber_skips_its_own_origin() {
        let url = "mem://notify-skip-test";
        // open the bus before either side does: two first connections to
        // a mem:// name at the same moment can each get a store of their own
        let _bus = kevy_client::Connection::connect(url).unwrap();
        let channel = NOTIFY_CHANNEL.to_vec();
        let origin = "same-origin".to_string();

        let bus = EventBus::new(64);
        let mut rx = bus.subscribe();
        spawn_kevy_notify_bridge(
            url.to_string(),
            channel.clone(),
            origin.clone(),
            bus.clone(),
        );
        let client = Arc::new(KevyNetClient::new(url));
        let own = KevyEventPublisher::new(client.clone(), channel.clone(), origin);
        let other = KevyEventPublisher::new(client, channel, "other-origin".into());
        let marker = |n: i64| SmtpEvent::InviteReceived {
            user: "u".into(),
            message_id: n,
            method: "REQUEST".into(),
            uid: "other".into(),
        };

        // an event from another origin arriving shows the bridge has
        // subscribed; before that, a skipped event and a dropped one look alike
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                other.publish(&marker(0));
                if tokio::time::timeout(Duration::from_millis(100), rx.recv())
                    .await
                    .is_ok()
                {
                    break;
                }
            }
        })
        .await
        .expect("bridge never subscribed");
        while rx.try_recv().is_ok() {}

        // the SAME origin the bridge runs under is skipped, so the next
        // thing re-emitted is the marker published after it
        own.publish(&SmtpEvent::InviteReceived {
            user: "u".into(),
            message_id: 1,
            method: "REQUEST".into(),
            uid: "own".into(),
        });
        other.publish(&marker(2));
        let got = tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .expect("marker should arrive")
            .expect("recv ok");
        assert!(
            matches!(got.event, SmtpEvent::InviteReceived { message_id: 2, .. }),
            "own-origin event must not be re-emitted, got {:?}",
            got.event
        );
    }
}
