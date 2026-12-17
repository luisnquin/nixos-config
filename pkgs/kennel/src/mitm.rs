use crate::{
    Res,
    proxy::{Body, Ctx, dial, full, status, strip_hop},
};
use bytes::Bytes;
use http_body_util::{BodyExt, Limited};
use hyper::{
    Request, Response, StatusCode,
    body::Incoming,
    client::conn::{http1 as c1, http2 as c2},
    header::{
        ACCEPT_ENCODING, CONNECTION, CONTENT_ENCODING, CONTENT_LENGTH, HOST, HeaderValue, UPGRADE,
    },
    server::conn::http1,
    service::service_fn,
    upgrade::Upgraded,
};
use hyper_util::rt::{TokioExecutor, TokioIo};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose, PKCS_ECDSA_P256_SHA256,
};
use rustls::{
    ClientConfig, RootCertStore, ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName},
};
use serde_json::Value;
use std::{
    collections::HashMap,
    convert::Infallible,
    net::SocketAddr,
    sync::{Arc, Mutex},
};
use tokio::net::TcpStream;
use tokio_rustls::{TlsAcceptor, TlsConnector, client::TlsStream};

pub struct Mitm {
    issuer: Issuer<'static, KeyPair>,
    ca_der: CertificateDer<'static>,
    pub ca_pem: String,
    leaves: Mutex<HashMap<String, Arc<ServerConfig>>>,
    client: Arc<ClientConfig>,
    client_h1: Arc<ClientConfig>,
    crypto: Arc<rustls::crypto::CryptoProvider>,
}

impl Mitm {
    pub fn new() -> Res<Self> {
        let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?;
        let mut p = CertificateParams::default();
        p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        p.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::CrlSign,
            KeyUsagePurpose::DigitalSignature,
        ];
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, "kennel ephemeral CA");
        p.distinguished_name = dn;
        let cert = p.self_signed(&key)?;
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        if roots.is_empty() {
            return Err("no system CA certificates found".into());
        }
        let crypto = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let client = |alpn: &[&[u8]]| -> Res<Arc<ClientConfig>> {
            let mut c = ClientConfig::builder_with_provider(crypto.clone())
                .with_safe_default_protocol_versions()?
                .with_root_certificates(roots.clone())
                .with_no_client_auth();
            c.alpn_protocols = alpn.iter().map(|a| a.to_vec()).collect();
            Ok(Arc::new(c))
        };
        Ok(Self {
            ca_pem: cert.pem(),
            ca_der: cert.der().clone(),
            issuer: Issuer::new(p, key),
            leaves: Mutex::new(HashMap::new()),
            client: client(&[b"h2", b"http/1.1"])?,
            client_h1: client(&[b"http/1.1"])?,
            crypto,
        })
    }

    fn server_config(&self, host: &str) -> Res<Arc<ServerConfig>> {
        if let Some(c) = self
            .leaves
            .lock()
            .expect("lock holders never panic")
            .get(host)
        {
            return Ok(c.clone());
        }
        let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?;
        let mut p = CertificateParams::new(vec![host.to_string()])?;
        p.use_authority_key_identifier_extension = true;
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, host);
        p.distinguished_name = dn;
        let cert = p.signed_by(&key, &self.issuer)?;
        let mut cfg = ServerConfig::builder_with_provider(self.crypto.clone())
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.der().clone(), self.ca_der.clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
            )?;
        cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
        let cfg = Arc::new(cfg);
        self.leaves
            .lock()
            .expect("lock holders never panic")
            .insert(host.to_string(), cfg.clone());
        Ok(cfg)
    }
}

enum Sender {
    H1(c1::SendRequest<Body>),
    H2(c2::SendRequest<Body>),
}

struct Upstream {
    host: String,
    port: u16,
    addrs: Vec<SocketAddr>,
    first: Mutex<Option<TcpStream>>,
    sender: tokio::sync::Mutex<Option<Sender>>,
}

impl Upstream {
    fn authority(&self) -> String {
        match self.port {
            443 => self.host.clone(),
            p => format!("{}:{p}", self.host),
        }
    }

    async fn dial(&self, mitm: &Mitm, h1_only: bool) -> Res<(TlsStream<TcpStream>, bool)> {
        let first = self.first.lock().expect("lock holders never panic").take();
        let tcp = match first {
            Some(t) => t,
            None => dial(&self.addrs).await?,
        };
        let cfg = if h1_only {
            &mitm.client_h1
        } else {
            &mitm.client
        };
        let tls = TlsConnector::from(cfg.clone())
            .connect(ServerName::try_from(self.host.clone())?, tcp)
            .await?;
        let h2 = tls.get_ref().1.alpn_protocol() == Some(&b"h2"[..]);
        Ok((tls, h2))
    }

    async fn connect(&self, mitm: &Mitm) -> Res<Sender> {
        let (tls, h2) = self.dial(mitm, false).await?;
        Ok(if h2 {
            let (s, c) = c2::handshake(TokioExecutor::new(), TokioIo::new(tls)).await?;
            tokio::spawn(c);
            Sender::H2(s)
        } else {
            let (s, c) = c1::handshake(TokioIo::new(tls)).await?;
            tokio::spawn(c);
            Sender::H1(s)
        })
    }

    async fn send(&self, mitm: &Mitm, mut req: Request<Body>) -> Res<Response<Incoming>> {
        let mut guard = self.sender.lock().await;
        let ready = match guard.as_mut() {
            Some(Sender::H1(s)) => s.ready().await.is_ok(),
            Some(Sender::H2(s)) => s.ready().await.is_ok(),
            None => false,
        };
        if !ready {
            *guard = Some(self.connect(mitm).await?);
        }
        let pq = req
            .uri()
            .path_and_query()
            .map_or("/", |p| p.as_str())
            .to_string();
        match guard.as_mut().ok_or("no upstream")? {
            Sender::H2(s) => {
                let mut s = s.clone();
                drop(guard);
                *req.uri_mut() = format!("https://{}{pq}", self.authority()).parse()?;
                req.headers_mut().remove(HOST);
                Ok(s.send_request(req).await?)
            }
            Sender::H1(s) => {
                *req.uri_mut() = pq.parse()?;
                if !req.headers().contains_key(HOST) {
                    req.headers_mut()
                        .insert(HOST, HeaderValue::from_str(&self.authority())?);
                }
                Ok(s.send_request(req).await?)
            }
        }
    }
}

pub async fn serve(
    up: Upgraded,
    tcp: TcpStream,
    host: String,
    port: u16,
    addrs: Vec<SocketAddr>,
    ctx: Arc<Ctx>,
) {
    let cfg = match ctx.mitm.server_config(&host) {
        Ok(c) => c,
        Err(e) => return ctx.log(&format!("mitm {host}: {e}")),
    };
    let tls = match TlsAcceptor::from(cfg).accept(TokioIo::new(up)).await {
        Ok(t) => t,
        Err(e) => return ctx.log(&format!("mitm {host}: client handshake: {e}")),
    };
    let upstream = Arc::new(Upstream {
        host,
        port,
        addrs,
        first: Mutex::new(Some(tcp)),
        sender: tokio::sync::Mutex::new(None),
    });
    let svc = service_fn(move |req| {
        let (ctx, upstream) = (ctx.clone(), upstream.clone());
        async move { Ok::<_, Infallible>(intercept(req, &ctx, &upstream).await) }
    });
    let _ = http1::Builder::new()
        .serve_connection(TokioIo::new(tls), svc)
        .with_upgrades()
        .await;
}

async fn intercept(mut req: Request<Incoming>, ctx: &Ctx, up: &Upstream) -> Response<Body> {
    for v in req.headers_mut().values_mut() {
        if let Some(h) = v
            .to_str()
            .ok()
            .and_then(|s| ctx.creds.substitute(s))
            .and_then(|s| HeaderValue::from_str(&s).ok())
        {
            *v = h;
        }
    }
    if let Some(proto) = req.headers().get(UPGRADE).cloned() {
        return upgrade(req, proto, ctx, up).await;
    }
    strip_hop(req.headers_mut());
    let token = ctx.is_token_path(req.uri().path());
    let (mut parts, body) = req.into_parts();
    let body = if token {
        let Ok(c) = Limited::new(body, 1 << 20).collect().await else {
            return status(413, "kennel: token request too large");
        };
        let b = c.to_bytes();
        let b = match std::str::from_utf8(&b)
            .ok()
            .and_then(|s| ctx.creds.substitute(s))
        {
            Some(s) => Bytes::from(s),
            None => b,
        };
        parts
            .headers
            .insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
        parts.headers.insert(CONTENT_LENGTH, b.len().into());
        full(b)
    } else {
        body.boxed()
    };
    let resp = match up.send(&ctx.mitm, Request::from_parts(parts, body)).await {
        Ok(r) => r,
        Err(e) => {
            ctx.log(&format!("mitm {}: upstream: {e}", up.host));
            return status(502, format!("kennel: upstream: {e}"));
        }
    };
    if token {
        return mask_response(resp, ctx).await;
    }
    let mut resp = resp.map(|b| b.boxed());
    strip_hop(resp.headers_mut());
    resp
}

async fn mask_response(resp: Response<Incoming>, ctx: &Ctx) -> Response<Body> {
    let (mut parts, body) = resp.into_parts();
    let encoded = parts
        .headers
        .get(CONTENT_ENCODING)
        .is_some_and(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"));
    let Ok(c) = Limited::new(body, 16 << 20).collect().await else {
        return status(502, "kennel: token response unreadable");
    };
    if encoded {
        ctx.log("deny token response: compressed");
        return status(502, "kennel: compressed token response");
    }
    let bytes = c.to_bytes();
    let out = match serde_json::from_slice::<Value>(&bytes) {
        Ok(mut v) => {
            ctx.creds.mask_json(&mut v);
            Bytes::from(v.to_string())
        }
        Err(_) if !parts.status.is_success() => bytes,
        Err(_) => {
            ctx.log("deny token response: not JSON");
            return status(502, "kennel: non-JSON token response");
        }
    };
    strip_hop(&mut parts.headers);
    parts.headers.insert(CONTENT_LENGTH, out.len().into());
    Response::from_parts(parts, full(out))
}

async fn upgrade(
    mut req: Request<Incoming>,
    proto: HeaderValue,
    ctx: &Ctx,
    up: &Upstream,
) -> Response<Body> {
    let client_side = hyper::upgrade::on(&mut req);
    let (mut parts, body) = req.into_parts();
    strip_hop(&mut parts.headers);
    parts
        .headers
        .insert(CONNECTION, HeaderValue::from_static("upgrade"));
    parts.headers.insert(UPGRADE, proto);
    let pq = parts
        .uri
        .path_and_query()
        .map_or("/", |p| p.as_str())
        .to_string();
    parts.uri = pq.parse().unwrap_or_default();
    let result = async {
        let (tls, _) = up.dial(&ctx.mitm, true).await?;
        let (mut s, c) = c1::handshake(TokioIo::new(tls)).await?;
        tokio::spawn(c.with_upgrades());
        Res::Ok(
            s.send_request(Request::from_parts(parts, body.boxed()))
                .await?,
        )
    }
    .await;
    let mut resp = match result {
        Ok(r) => r,
        Err(e) => return status(502, format!("kennel: upstream upgrade: {e}")),
    };
    if resp.status() == StatusCode::SWITCHING_PROTOCOLS {
        let server_side = hyper::upgrade::on(&mut resp);
        tokio::spawn(async move {
            if let (Ok(a), Ok(b)) = tokio::join!(client_side, server_side) {
                let _ =
                    tokio::io::copy_bidirectional(&mut TokioIo::new(a), &mut TokioIo::new(b)).await;
            }
        });
    }
    resp.map(|b| b.boxed())
}
