// The same answers with hyper on tokio: `hyper PORT THREADS [CERT KEY]`. `bench.py` builds it.
use std::{convert::Infallible, net::SocketAddr, sync::Arc};
use http_body_util::Full;
use hyper::{body::Bytes, header::{HeaderValue, CONTENT_TYPE}, server::conn::http1, service::service_fn, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio_rustls::{rustls, TlsAcceptor};

async fn answer(r: Request<hyper::body::Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    let (kind, body) = match r.uri().path() {
        "/plaintext" => ("text/plain; charset=utf-8", Bytes::from_static(b"Hello, World!")),
        "/json" => ("application/json", Bytes::from(format!("{{\"message\":\"{}\",\"id\":{}}}", "Hello, World!", 42))),
        _ => { let mut n = Response::new(Full::new(Bytes::from_static(b"not found"))); *n.status_mut() = StatusCode::NOT_FOUND; return Ok(n); }
    };
    let mut res = Response::new(Full::new(body));
    res.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static(kind));
    Ok(res)
}

async fn serve(port: u16, tls: Option<TlsAcceptor>) {
    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await.unwrap();
    loop {
        let Ok((stream, _)) = listener.accept().await else { continue };
        let _ = stream.set_nodelay(true);
        let tls = tls.clone();
        tokio::spawn(async move {
            match tls {
                None => { let _ = http1::Builder::new().pipeline_flush(true).serve_connection(TokioIo::new(stream), service_fn(answer)).await; }
                Some(t) => if let Ok(s) = t.accept(stream).await { let _ = http1::Builder::new().serve_connection(TokioIo::new(s), service_fn(answer)).await; }
            }
        });
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let port: u16 = a[1].parse().unwrap();
    let threads: usize = a[2].parse().unwrap();
    let tls = (a.len() > 4).then(|| {
        let certs = rustls_pemfile::certs(&mut &std::fs::read(&a[3]).unwrap()[..]).collect::<Result<Vec<_>, _>>().unwrap();
        let key = rustls_pemfile::private_key(&mut &std::fs::read(&a[4]).unwrap()[..]).unwrap().unwrap();
        TlsAcceptor::from(Arc::new(rustls::ServerConfig::builder().with_no_client_auth().with_single_cert(certs, key).unwrap()))
    });
    let rt = if threads == 1 { tokio::runtime::Builder::new_current_thread().enable_all().build() } else { tokio::runtime::Builder::new_multi_thread().worker_threads(threads).enable_all().build() }.unwrap();
    rt.block_on(serve(port, tls));
}
