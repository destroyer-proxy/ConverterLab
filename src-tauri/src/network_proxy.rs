use std::{
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

fn public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(a == 0
                || a == 10
                || a == 127
                || a >= 224
                || (a == 169 && b == 254)
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && b == 168)
                || (a == 100 && (64..=127).contains(&b))
                || (a == 198 && (b == 18 || b == 19))
                || (a == 192 && b == 0 && c == 0)
                || ip == Ipv4Addr::BROADCAST)
        }
        IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return public(IpAddr::V4(mapped));
            }
            !(ip == Ipv6Addr::UNSPECIFIED
                || ip == Ipv6Addr::LOCALHOST
                || ip.is_multicast()
                || ip.is_unique_local()
                || ip.is_unicast_link_local())
        }
    }
}

pub(crate) fn validate_url(input: &str) -> Result<url::Url, String> {
    let url = url::Url::parse(input).map_err(|_| "Invalid media URL.")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.host_str().is_none()
    {
        return Err("Only public HTTP or HTTPS URLs without credentials are supported.".into());
    }
    let host = url.host_str().ok_or("URL host is missing.")?;
    let port = url.port_or_known_default().ok_or("URL port is missing.")?;
    resolve(host, port)?;
    Ok(url)
}

fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
    let addresses: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(|_| "Could not resolve the media host.")?
        .collect();
    if addresses.is_empty() || addresses.iter().any(|address| !public(address.ip())) {
        return Err("The media host resolves to a restricted network address.".into());
    }
    Ok(addresses)
}

pub(crate) struct Proxy {
    url: String,
    stopped: Arc<AtomicBool>,
}

impl Proxy {
    pub(crate) fn new() -> Result<Self, String> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let url = format!(
            "http://{}",
            listener.local_addr().map_err(|e| e.to_string())?
        );
        let stopped = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stopped);
        std::thread::spawn(move || {
            let connections = Arc::new(AtomicUsize::new(0));
            while !worker_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if connections.fetch_add(1, Ordering::AcqRel) >= 32 {
                            connections.fetch_sub(1, Ordering::AcqRel);
                            continue;
                        }
                        let active = Arc::clone(&connections);
                        std::thread::spawn(move || {
                            let _ = proxy_request(stream);
                            active.fetch_sub(1, Ordering::AcqRel);
                        });
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(25))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self { url, stopped })
    }
    pub(crate) fn url(&self) -> &str {
        &self.url
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}

fn proxy_request(mut client: TcpStream) -> Result<(), String> {
    client.set_nonblocking(false).map_err(|e| e.to_string())?;
    client
        .set_read_timeout(Some(Duration::from_secs(20)))
        .map_err(|e| e.to_string())?;
    let mut request = Vec::new();
    let mut byte = [0_u8; 1];
    while !request.ends_with(b"\r\n\r\n") && request.len() < 16384 {
        client.read_exact(&mut byte).map_err(|e| e.to_string())?;
        request.push(byte[0]);
    }
    let text = std::str::from_utf8(&request).map_err(|_| "Invalid proxy request.")?;
    let mut parts = text
        .lines()
        .next()
        .ok_or("Missing request.")?
        .split_whitespace();
    let method = parts.next().ok_or("Missing method.")?;
    let target = parts.next().ok_or("Missing target.")?;
    let (host, port) = if method == "CONNECT" {
        let parsed =
            url::Url::parse(&format!("https://{target}")).map_err(|_| "Invalid destination.")?;
        (
            parsed.host_str().ok_or("Missing host.")?.to_owned(),
            parsed.port_or_known_default().ok_or("Missing port.")?,
        )
    } else {
        let parsed = validate_url(target)?;
        (
            parsed.host_str().ok_or("Missing host.")?.to_owned(),
            parsed.port_or_known_default().ok_or("Missing port.")?,
        )
    };
    let addresses = resolve(&host, port)?;
    let mut server = addresses
        .iter()
        .find_map(|address| TcpStream::connect_timeout(address, Duration::from_secs(10)).ok())
        .ok_or("Connection failed.")?;
    if method == "CONNECT" {
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .map_err(|e| e.to_string())?;
    } else {
        server.write_all(&request).map_err(|e| e.to_string())?;
    }
    client
        .set_read_timeout(Some(Duration::from_secs(60)))
        .map_err(|e| e.to_string())?;
    server
        .set_read_timeout(Some(Duration::from_secs(60)))
        .map_err(|e| e.to_string())?;
    let mut read_client = client.try_clone().map_err(|e| e.to_string())?;
    let mut write_server = server.try_clone().map_err(|e| e.to_string())?;
    let forward = std::thread::spawn(move || {
        let _ = std::io::copy(&mut read_client, &mut write_server);
    });
    let _ = std::io::copy(&mut server, &mut client);
    let _ = client.shutdown(std::net::Shutdown::Both);
    let _ = forward.join();
    Ok(())
}
