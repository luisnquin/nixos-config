use crate::{Res, creds::Creds, mitm::Mitm, policy::Policy};
use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Full, combinators::BoxBody};
use hyper::{
    Method, Request, Response, StatusCode, Uri,
    body::Incoming,
    header::{HOST, HeaderMap, HeaderValue},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use std::{
    convert::Infallible,
    fs::{File, OpenOptions},
    io::Write,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::net::{TcpStream, UnixListener, lookup_host};

pub type Body = BoxBody<Bytes, hyper::Error>;

pub fn full(b: impl Into<Bytes>) -> Body {
    Full::new(b.into()).map_err(|n| match n {}).boxed()
}

pub fn status(code: u16, msg: impl Into<String>) -> Response<Body> {
    let mut r = Response::new(full(msg.into() + "\n"));
    *r.status_mut() = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_GATEWAY);
    r
}

const HOP: [&str; 8] = [
    "connection",
    "proxy-connection",
    "keep-alive",
    "transfer-encoding",
    "te",
    "upgrade",
    "proxy-authorization",
    "proxy-authenticate",
];

pub fn strip_hop(h: &mut HeaderMap) {
    for k in HOP {
        h.remove(k);
    }
}

pub async fn dial(addrs: &[SocketAddr]) -> std::io::Result<TcpStream> {
    tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(addrs))
        .await
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))?
}

struct Rule {
    host: String,
    port: Option<u16>,
}

impl Rule {
    fn parse(s: &str) -> Self {
        let s = s.to_ascii_lowercase();
        match s.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') && p.parse::<u16>().is_ok() => Rule {
                host: h.to_string(),
                port: p.parse().ok(),
            },
            _ => Rule {
                host: s,
                port: None,
            },
        }
    }

    fn matches(&self, host: &str, port: u16) -> bool {
        self.port.is_none_or(|p| p == port)
            && (self.host == "*"
                || self.host == host
                || self
                    .host
                    .strip_prefix('*')
                    .is_some_and(|sfx| sfx.starts_with('.') && host.ends_with(sfx)))
    }
}

pub fn public(ip: IpAddr, local: &[IpAddr]) -> bool {
    if local.contains(&ip) {
        return false;
    }
    match ip {
        IpAddr::V4(a) => public_v4(a),
        IpAddr::V6(a) => match a.to_ipv4_mapped() {
            Some(v4) => public(IpAddr::V4(v4), local),
            None => public_v6(a),
        },
    }
}

const RESERVED_V4: [(u32, u32); 14] = [
    (0x0000_0000, 8),
    (0x0a00_0000, 8),
    (0x6440_0000, 10),
    (0x7f00_0000, 8),
    (0xa9fe_0000, 16),
    (0xac10_0000, 12),
    (0xc000_0000, 24),
    (0xc000_0200, 24),
    (0xc0a8_0000, 16),
    (0xc612_0000, 15),
    (0xc633_6400, 24),
    (0xcb00_7100, 24),
    (0xe000_0000, 4),
    (0xf000_0000, 4),
];

fn public_v4(a: Ipv4Addr) -> bool {
    let ip = u32::from(a);
    !RESERVED_V4
        .iter()
        .any(|(net, len)| ip >> (32 - len) == net >> (32 - len))
}

fn public_v6(a: Ipv6Addr) -> bool {
    let s = a.segments();
    !(s[..6].iter().all(|x| *x == 0)
        || a.is_multicast()
        || s[0] & 0xfe00 == 0xfc00
        || s[0] & 0xffc0 == 0xfe80
        || (s[0] == 0x2001 && s[1] == 0x0db8)
        || (s[0] == 0x64 && s[1] == 0xff9b)
        || s[0] == 0x2002)
}

pub struct Ctx {
    allow: Vec<Rule>,
    deny: Vec<Rule>,
    cred: Vec<Rule>,
    token_paths: Vec<String>,
    local: Vec<IpAddr>,
    log: Option<Mutex<File>>,
    pub creds: Arc<Creds>,
    pub mitm: Arc<Mitm>,
}

impl Ctx {
    pub fn new(p: &Policy, creds: Arc<Creds>, mitm: Arc<Mitm>) -> Res<Self> {
        let rules = |v: &[String]| v.iter().map(|s| Rule::parse(s)).collect();
        let local = nix::ifaddrs::getifaddrs()?
            .filter_map(|i| i.address)
            .filter_map(|a| {
                a.as_sockaddr_in()
                    .map(|s| IpAddr::V4(s.ip()))
                    .or_else(|| a.as_sockaddr_in6().map(|s| IpAddr::V6(s.ip())))
            })
            .collect();
        let log = match &p.log {
            Some(path) => {
                let path = crate::policy::clean(path);
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                Some(Mutex::new(
                    OpenOptions::new().create(true).append(true).open(path)?,
                ))
            }
            None => None,
        };
        Ok(Self {
            allow: rules(&p.allow),
            deny: rules(&p.deny),
            cred: rules(&p.credential_hosts),
            token_paths: p.token_paths.clone(),
            local,
            log,
            creds,
            mitm,
        })
    }

    pub fn log(&self, msg: &str) {
        if let Some(f) = &self.log {
            let t = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let _ = writeln!(f.lock().expect("lock holders never panic"), "{t} {msg}");
        }
    }

    pub fn is_token_path(&self, path: &str) -> bool {
        self.token_paths.iter().any(|p| p == path)
    }

    async fn admit(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, Response<Body>> {
        let allowed = !self.deny.iter().any(|r| r.matches(host, port))
            && self.allow.iter().any(|r| r.matches(host, port));
        if !allowed {
            self.log(&format!("deny {host}:{port} not allowed"));
            return Err(status(
                403,
                format!("kennel: {host}:{port} is not in the allowlist"),
            ));
        }
        let addrs = match lookup_host((host, port)).await {
            Ok(a) => a
                .filter(|a| public(a.ip(), &self.local))
                .collect::<Vec<_>>(),
            Err(e) => return Err(status(502, format!("kennel: resolve {host}: {e}"))),
        };
        if addrs.is_empty() {
            self.log(&format!("deny {host}:{port} non-public address"));
            return Err(status(
                403,
                format!("kennel: {host} resolves to a non-public address"),
            ));
        }
        Ok(addrs)
    }
}

fn target(uri: &Uri, default_port: u16) -> Option<(String, u16)> {
    let a = uri.authority()?;
    Some((
        a.host().trim_end_matches('.').to_ascii_lowercase(),
        a.port_u16().unwrap_or(default_port),
    ))
}

pub async fn serve(listener: UnixListener, ctx: Arc<Ctx>) {
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        let ctx = ctx.clone();
        tokio::spawn(async move {
            let svc = service_fn(move |req| {
                let ctx = ctx.clone();
                async move { Ok::<_, Infallible>(handle(req, ctx).await) }
            });
            let _ = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), svc)
                .with_upgrades()
                .await;
        });
    }
}

async fn handle(req: Request<Incoming>, ctx: Arc<Ctx>) -> Response<Body> {
    if req.method() == Method::CONNECT {
        connect(req, ctx).await
    } else {
        forward(req, ctx).await
    }
}

async fn connect(req: Request<Incoming>, ctx: Arc<Ctx>) -> Response<Body> {
    let Some((host, port)) = target(req.uri(), 443) else {
        return status(400, "kennel: CONNECT needs host:port");
    };
    let addrs = match ctx.admit(&host, port).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let mut tcp = match dial(&addrs).await {
        Ok(t) => t,
        Err(e) => return status(502, format!("kennel: connect {host}:{port}: {e}")),
    };
    let cred = ctx.cred.iter().any(|r| r.matches(&host, port));
    tokio::spawn(async move {
        let Ok(up) = hyper::upgrade::on(req).await else {
            return;
        };
        if cred {
            crate::mitm::serve(up, tcp, host, port, addrs, ctx).await;
        } else {
            let _ = tokio::io::copy_bidirectional(&mut TokioIo::new(up), &mut tcp).await;
        }
    });
    Response::new(Empty::new().map_err(|n| match n {}).boxed())
}

async fn forward(mut req: Request<Incoming>, ctx: Arc<Ctx>) -> Response<Body> {
    if req.uri().scheme_str() != Some("http") {
        return status(
            400,
            "kennel: expected CONNECT or an absolute http:// request",
        );
    }
    let Some((host, port)) = target(req.uri(), 80) else {
        return status(400, "kennel: request has no host");
    };
    let addrs = match ctx.admit(&host, port).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let tcp = match dial(&addrs).await {
        Ok(t) => t,
        Err(e) => return status(502, format!("kennel: connect {host}:{port}: {e}")),
    };
    let Ok((mut send, conn)) = hyper::client::conn::http1::handshake(TokioIo::new(tcp)).await
    else {
        return status(502, "kennel: upstream handshake failed");
    };
    tokio::spawn(conn);
    let authority = req
        .uri()
        .authority()
        .map(|a| a.to_string())
        .unwrap_or_default();
    let pq = req
        .uri()
        .path_and_query()
        .map_or("/", |p| p.as_str())
        .to_string();
    *req.uri_mut() = pq.parse().unwrap_or_default();
    strip_hop(req.headers_mut());
    if let Ok(v) = HeaderValue::from_str(&authority) {
        req.headers_mut().entry(HOST).or_insert(v);
    }
    match send.send_request(req.map(|b| b.boxed())).await {
        Ok(resp) => {
            let mut resp = resp.map(|b| b.boxed());
            strip_hop(resp.headers_mut());
            resp
        }
        Err(e) => status(502, format!("kennel: upstream: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_filter() {
        for ip in [
            "10.0.0.1",
            "100.100.1.1",
            "127.0.0.1",
            "169.254.169.254",
            "::ffff:192.168.1.1",
            "fd7a:115c:a1e0::1",
            "::1",
            "fe80::1",
            "0.1.2.3",
            "172.31.255.255",
            "192.0.0.8",
            "192.0.2.1",
            "198.19.0.1",
            "203.0.113.9",
            "224.0.0.1",
            "255.255.255.255",
        ] {
            assert!(!public(ip.parse().unwrap(), &[]), "{ip}");
        }
        for ip in [
            "1.1.1.1",
            "2606:4700::1111",
            "100.63.255.255",
            "100.128.0.0",
            "172.32.0.1",
            "198.20.0.1",
            "223.255.255.255",
        ] {
            assert!(public(ip.parse().unwrap(), &[]), "{ip}");
        }
        assert!(!public(
            "1.1.1.1".parse().unwrap(),
            &["1.1.1.1".parse().unwrap()]
        ));
    }

    #[test]
    fn rules() {
        let r = Rule::parse("*.GitHub.com");
        assert!(
            r.matches("api.github.com", 443)
                && !r.matches("github.com", 443)
                && !r.matches("evilgithub.com", 443)
        );
        let p = Rule::parse("example.com:8443");
        assert!(p.matches("example.com", 8443) && !p.matches("example.com", 443));
        assert!(Rule::parse("*").matches("anything.io", 22));
    }
}
