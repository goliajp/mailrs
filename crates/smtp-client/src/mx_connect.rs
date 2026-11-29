//! Address selection for delivery to an MX, before any SMTP data is sent.
use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::net::{TcpStream, lookup_host};

const MEMORY: Duration = Duration::from_secs(600);
static PREFERENCES: LazyLock<Mutex<HashMap<String, (Instant, bool)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

async fn connect_family(addrs: &[SocketAddr]) -> io::Result<TcpStream> {
    TcpStream::connect(addrs).await
}

pub(super) async fn connect(domain: &str, host: &str, port: u16) -> io::Result<TcpStream> {
    let ipv6 = match std::env::var("MAILRS_SMTP_OUTBOUND_IPV6").as_deref() {
        Ok("off") => false,
        Ok("on") | Err(std::env::VarError::NotPresent) => true,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "MAILRS_SMTP_OUTBOUND_IPV6 must be on or off",
            ));
        }
    };
    let addresses = lookup_host((host, port)).await?;
    connect_addresses(domain, addresses, ipv6).await
}

async fn connect_addresses(
    domain: &str,
    addresses: impl Iterator<Item = SocketAddr>,
    ipv6: bool,
) -> io::Result<TcpStream> {
    let (v4, v6): (Vec<_>, Vec<_>) = addresses
        .map(|addr| match addr {
            SocketAddr::V6(v6) if v6.ip().to_ipv4_mapped().is_some() => {
                SocketAddr::new(v6.ip().to_canonical(), v6.port())
            }
            other => other,
        })
        .partition(SocketAddr::is_ipv4);
    if !ipv6 || v6.is_empty() {
        return connect_family(&v4).await;
    }
    if v4.is_empty() {
        return connect_family(&v6).await;
    }
    let key = domain.trim_end_matches('.').to_ascii_lowercase();
    let prefer_v6 = PREFERENCES
        .lock()
        .unwrap()
        .get(&key)
        .filter(|(at, _)| at.elapsed() < MEMORY)
        .is_none_or(|(_, v6)| *v6);
    let (first, second) = if prefer_v6 { (&v6, &v4) } else { (&v4, &v6) };
    let primary = connect_family(first);
    tokio::pin!(primary);
    let stream = tokio::select! {
        result = &mut primary => match result {
            Ok(stream) => stream,
            Err(_) => connect_family(second).await?,
        },
        () = tokio::time::sleep(Duration::from_millis(250)) => {
            let alternate = connect_family(second);
            tokio::pin!(alternate);
            tokio::select! {
                r = &mut primary => match r { Ok(s) => s, Err(_) => alternate.await? },
                r = &mut alternate => match r { Ok(s) => s, Err(_) => primary.await? },
            }
        }
    };
    let family = stream.peer_addr()?.is_ipv6();
    let mut cache = PREFERENCES.lock().unwrap();
    if cache.len() >= 4096 {
        cache.retain(|_, (at, _)| at.elapsed() < MEMORY);
    }
    if cache.len() < 4096 || cache.contains_key(&key) {
        cache.insert(key, (Instant::now(), family));
    }
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn prefers_ipv6_and_remembers_ipv4_fallback_for_one_domain() {
        let v4 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let v6 = TcpListener::bind("[::1]:0").await.unwrap();
        let addresses = [v4.local_addr().unwrap(), v6.local_addr().unwrap()];
        let connect = |domain| connect_addresses(domain, addresses.into_iter(), true);
        assert!(
            connect("initial.test")
                .await
                .unwrap()
                .peer_addr()
                .unwrap()
                .is_ipv6()
        );
        drop(v6);
        assert!(
            connect("fallback.test")
                .await
                .unwrap()
                .peer_addr()
                .unwrap()
                .is_ipv4()
        );
        let _v6 = TcpListener::bind(addresses[1]).await.unwrap();
        assert!(
            connect("FALLBACK.TEST.")
                .await
                .unwrap()
                .peer_addr()
                .unwrap()
                .is_ipv4()
        );
        assert!(
            connect("another.test")
                .await
                .unwrap()
                .peer_addr()
                .unwrap()
                .is_ipv6()
        );
        assert!(
            connect_addresses("disabled.test", [addresses[1]].into_iter(), false)
                .await
                .is_err()
        );
        assert!(
            connect_addresses("disabled.test", addresses.into_iter(), false)
                .await
                .unwrap()
                .peer_addr()
                .unwrap()
                .is_ipv4()
        );
    }
}
